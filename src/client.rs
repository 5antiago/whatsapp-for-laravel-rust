use std::fmt;
use std::sync::{Arc, OnceLock};

use laravel::axum::body::Bytes;
use laravel::context::Context;
use laravel::http::client::{self, Client, reqwest};
use laravel::time::ExactDuration;
use serde::{Serialize, de::DeserializeOwned};

use crate::connection::Connection;
use crate::messages::{Address, ReadRequest, ReplyContext, SendRequest};
use crate::types::{recipient_number, scoped_user_id};
use crate::{
    BusinessAccountId, ConnectionConfig, CorrelationId, Error, Message, MessageId, PhoneNumberId,
    ReadResponse, SendResponse, WhatsAppConnections, WhatsAppId,
};

/// A cloneable client for one authenticated WhatsApp Cloud API connection.
#[derive(Clone)]
pub struct WhatsAppClient {
    pub(crate) connection: Arc<Connection>,
    pub(crate) transport: Arc<Transport>,
    member: Option<Membership>,
}

#[derive(Clone)]
struct Membership {
    name: Arc<str>,
    connections: WhatsAppConnections,
}

pub(crate) struct ConfiguredClient {
    connection: Arc<Connection>,
    transport: Arc<Transport>,
}

impl ConfiguredClient {
    pub(crate) fn phone_number_id(&self) -> &PhoneNumberId {
        &self.connection.phone_number_id
    }

    #[cfg(feature = "webhooks")]
    pub(crate) fn business_account_id(&self) -> Option<&BusinessAccountId> {
        self.connection.business_account_id.as_ref()
    }

    pub(crate) fn member(
        &self,
        name: Arc<str>,
        connections: WhatsAppConnections,
    ) -> WhatsAppClient {
        WhatsAppClient {
            connection: Arc::clone(&self.connection),
            transport: Arc::clone(&self.transport),
            member: Some(Membership { name, connections }),
        }
    }
}

impl WhatsAppClient {
    /// Validates settings and prepares a shared transport without making a request.
    ///
    /// A client constructed inside Laravel requires a Laravel application scope to send.
    /// Outside Laravel, construct the client in an unscoped context to allow standalone sends.
    pub fn new(config: ConnectionConfig) -> Result<Self, Error> {
        Self::build(config, Context::current().is_none())
    }

    pub(crate) fn configured(config: ConnectionConfig) -> Result<ConfiguredClient, Error> {
        let client = Self::build(config, false)?;
        Ok(ConfiguredClient {
            connection: client.connection,
            transport: client.transport,
        })
    }

    /// Returns the selected connection's name when resolved from Laravel configuration.
    pub fn connection_name(&self) -> Option<&str> {
        self.member.as_ref().map(|member| member.name.as_ref())
    }

    /// Selects another connection from the same Laravel application's configuration.
    pub fn connection(&self, name: &str) -> Result<Self, Error> {
        self.member
            .as_ref()
            .ok_or(Error::UnknownConnection)?
            .connections
            .connection(name)
    }

    /// Selects the connection for a receiving business phone number ID.
    ///
    /// An independently constructed client can select its own phone number.
    pub fn for_phone_number(&self, id: &PhoneNumberId) -> Result<Self, Error> {
        match &self.member {
            Some(member) => member.connections.for_phone_number(id),
            None if self.phone_number_id() == id => Ok(self.clone()),
            None => Err(Error::UnknownPhoneNumber),
        }
    }

    fn build(config: ConnectionConfig, standalone_allowed: bool) -> Result<Self, Error> {
        let connection = config.validate()?;
        let transport = Transport {
            laravel: Client::new()
                .timeout(ExactDuration::from(connection.timeout))
                .configure_transport(no_replay),
            standalone: standalone_allowed.then(OnceLock::new),
        };
        Ok(Self {
            connection: Arc::new(connection),
            transport: Arc::new(transport),
            member: None,
        })
    }

    /// The Meta phone number ID for requests made through this client.
    pub fn phone_number_id(&self) -> &PhoneNumberId {
        &self.connection.phone_number_id
    }

    /// The optional business account ID associated with the client.
    pub fn business_account_id(&self) -> Option<&BusinessAccountId> {
        self.connection.business_account_id.as_ref()
    }

    /// Begins a send to a single international phone number or business-scoped user ID.
    pub fn to(&self, recipient: impl AsRef<str>) -> Recipient {
        Recipient {
            client: self.clone(),
            recipient: recipient.as_ref().to_owned(),
            reply_to: None,
            correlation: None,
        }
    }

    /// Marks the given incoming message as read on this client's business phone number.
    pub async fn mark_as_read(&self, message_id: impl AsRef<str>) -> Result<ReadResponse, Error> {
        let message_id = MessageId::new(message_id.as_ref())?;
        let response: ReadResponse = self
            .post(&ReadRequest {
                messaging_product: "whatsapp",
                status: "read",
                message_id: &message_id,
            })
            .await?;
        if !response.success {
            return Err(Error::Deserialization);
        }
        Ok(response)
    }

    /// Opens the media interface for this connection.
    #[cfg(feature = "media")]
    pub fn media(&self) -> crate::media::Media<'_> {
        crate::media::Media::new(&self.connection, &self.transport)
    }

    /// Opens persistent delivery information scoped to this named business phone.
    #[cfg(feature = "delivery-tracking")]
    pub fn deliveries(&self) -> Result<crate::deliveries::DeliveryTracker, Error> {
        crate::deliveries::DeliveryTracker::new(self)
    }

    async fn check_rate_limit(&self) -> Result<(), Error> {
        let scoped = Context::current().is_some();
        let settings = scoped
            .then(crate::reliability::settings)
            .unwrap_or_default();
        let budget = self
            .connection
            .rate_limit_per_minute
            .unwrap_or(settings.rate_limit_per_minute);
        if budget == 0 {
            return Ok(());
        }
        if !scoped {
            return Err(Error::ApplicationScope);
        }
        use laravel::rate_limit::{Limit, attempt};
        let scope = settings.application_scope.as_deref().unwrap_or_default();
        let phone = self.phone_number_id().as_str();
        let key = format!("whatsapp:send:{scope}:{phone}");
        let result = attempt(&key, Limit::per_minute(budget))
            .await
            .map_err(|_| Error::RateLimiterUnavailable)?;
        result.map(|_| ()).map_err(|error| {
            // Laravel's Retry-After is whole seconds, rounded up, and never zero.
            let retry_after_seconds =
                u64::try_from(error.retry_after().as_millis().div_ceil(1_000))
                    .unwrap_or(u64::MAX)
                    .max(1);
            metrics::counter!("whatsapp.outbound.local_throttled").increment(1);
            Error::LocalRateLimited {
                retry_after_seconds,
            }
        })
    }

    async fn post<T: DeserializeOwned>(&self, body: &impl Serialize) -> Result<T, Error> {
        let body = serde_json::to_vec(body).map_err(|_| Error::Serialization)?;
        let response = self.transport.post(&self.connection, body).await?;
        if !(200..300).contains(&response.status) {
            return Err(Error::api(
                response.status,
                &response.body,
                response.retry_after,
                &self.connection.secrets(),
            ));
        }

        serde_json::from_slice(&response.body).map_err(|_| Error::Deserialization)
    }
}

pub(crate) struct Transport {
    pub(crate) laravel: Client,
    standalone: Option<OnceLock<Result<reqwest::Client, ()>>>,
}

struct HttpResponse {
    status: u16,
    retry_after: Option<String>,
    body: Bytes,
}

impl Transport {
    async fn post(&self, connection: &Connection, body: Vec<u8>) -> Result<HttpResponse, Error> {
        let url = connection.endpoint(&[connection.phone_number_id.as_str(), "messages"]);
        if Context::current().is_some() {
            let response = self
                .laravel
                .post(url.as_str())
                .token(&connection.access_token)
                .accept_json()
                .body(body, "application/json")
                .await
                .map_err(laravel_error)?;
            return Ok(HttpResponse {
                status: response.status().as_u16(),
                retry_after: response.header("retry-after").map(str::to_owned),
                body: response.bytes().clone(),
            });
        }

        let response = self
            .standalone(connection)?
            .post(url)
            .bearer_auth(&connection.access_token)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(standalone_error)?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.bytes().await.map_err(standalone_error)?;
        Ok(HttpResponse {
            status,
            retry_after,
            body,
        })
    }

    pub(crate) fn standalone(&self, connection: &Connection) -> Result<&reqwest::Client, Error> {
        self.standalone
            .as_ref()
            .ok_or(Error::ApplicationScope)?
            .get_or_init(|| {
                install_tls_provider();
                no_replay(reqwest::Client::builder())
                    .timeout(connection.timeout)
                    .build()
                    .map_err(|_| ())
            })
            .as_ref()
            .map_err(|_| Error::Request)
    }
}

pub(crate) fn laravel_error(error: client::Error) -> Error {
    match error {
        client::Error::Connection(error) if error.is_timeout() => Error::Timeout,
        client::Error::Connection(_) => Error::Network,
        _ => Error::Request,
    }
}

pub(crate) fn standalone_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else if error.is_builder() {
        Error::Request
    } else {
        Error::Network
    }
}

fn install_tls_provider() {
    // Laravel Rust builds Reqwest without a process crypto provider and installs one when
    // the application starts. A standalone client can send first, and that panics otherwise.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
    }
}

fn no_replay(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
}

impl fmt::Debug for WhatsAppClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WhatsAppClient")
            .finish_non_exhaustive()
    }
}

/// An outbound request builder scoped to a client and an individual recipient.
pub struct Recipient {
    client: WhatsAppClient,
    recipient: String,
    reply_to: Option<String>,
    correlation: Option<CorrelationId>,
}

impl Recipient {
    /// Adds the ID of a message to reference as the reply context.
    pub fn reply_to(mut self, message_id: impl AsRef<str>) -> Self {
        self.reply_to = Some(message_id.as_ref().to_owned());
        self
    }

    /// Attaches non-sensitive application data that Meta can return in status webhooks.
    ///
    /// This is a correlation value. Meta does not use it to deduplicate sends.
    pub fn correlation_id(mut self, id: CorrelationId) -> Self {
        self.correlation = Some(id);
        self
    }

    /// Sends the message and returns Meta's acceptance response.
    ///
    /// Network and timeout failures can leave an uncertain outcome. The request is never
    /// automatically retried. With delivery tracking enabled, a local write failure is logged
    /// and the accepted response is still returned.
    pub async fn send(self, message: impl Into<Message>) -> Result<SendResponse, Error> {
        Ok(self.send_message(message.into()).await?.response)
    }

    /// Sends the message and returns both Meta's acceptance and the local tracking outcome.
    #[cfg(feature = "delivery-tracking")]
    pub async fn send_tracked(self, message: impl Into<Message>) -> Result<TrackedSend, Error> {
        self.send_message(message.into()).await
    }

    async fn send_message(self, message: Message) -> Result<SendOutcome, Error> {
        message.validate(
            self.client.phone_number_id(),
            self.client.business_account_id(),
        )?;
        self.send_prepared(&message).await
    }

    pub(crate) async fn send_prepared(
        self,
        message: &impl Serialize,
    ) -> Result<SendOutcome, Error> {
        let recipient = valid_recipient(self.recipient)?;
        let address = if recipient_number(recipient.as_str()) {
            Address::To(&recipient)
        } else {
            Address::Recipient(&recipient)
        };
        let reply = self.reply_to.map(MessageId::new).transpose()?;
        self.client.check_rate_limit().await?;
        let started = std::time::Instant::now();
        let response = self
            .client
            .post::<SendResponse>(&SendRequest {
                messaging_product: "whatsapp",
                recipient_type: "individual",
                address,
                context: reply.as_ref().map(|message_id| ReplyContext { message_id }),
                message,
                biz_opaque_callback_data: self.correlation.as_ref(),
            })
            .await
            .and_then(|response| {
                if response.messages.is_empty() {
                    Err(Error::Deserialization)
                } else {
                    Ok(response)
                }
            });
        metrics::counter!("whatsapp.outbound.requests").increment(1);
        metrics::histogram!("whatsapp.outbound.duration_seconds")
            .record(started.elapsed().as_secs_f64());
        if response.as_ref().is_err_and(Error::is_outcome_unknown) {
            metrics::counter!("whatsapp.outbound.ambiguous").increment(1);
        }
        tracing::info!(
            target: "whatsapp",
            event = "outbound.send",
            accepted = response.is_ok(),
            ambiguous = response.as_ref().is_err_and(Error::is_outcome_unknown),
            provider_throttled = response.as_ref().is_err_and(Error::is_rate_limited),
            duration_ms = started.elapsed().as_secs_f64() * 1000.0,
        );
        let response = response?;
        #[cfg(feature = "delivery-tracking")]
        let tracking = self
            .client
            .record_acceptance(&response, self.correlation.as_ref())
            .await;
        Ok(SendOutcome {
            response,
            #[cfg(feature = "delivery-tracking")]
            tracking,
        })
    }

    #[cfg(feature = "queue")]
    pub(crate) fn into_queued(
        self,
        message: Message,
    ) -> Result<
        (
            crate::prepared_message::PreparedMessage,
            WhatsAppId,
            Option<MessageId>,
            Option<CorrelationId>,
        ),
        Error,
    > {
        let recipient = valid_recipient(self.recipient)?;
        let reply = self.reply_to.map(MessageId::new).transpose()?;
        let message = crate::prepared_message::PreparedMessage::new(&self.client, message)?;
        Ok((message, recipient, reply, self.correlation))
    }
}

pub(crate) fn valid_recipient(value: String) -> Result<WhatsAppId, Error> {
    let recipient = WhatsAppId::new(value)?;
    if recipient_number(recipient.as_str()) || scoped_user_id(recipient.as_str()) {
        return Ok(recipient);
    }
    Err(Error::InvalidMessage(
        "recipient must be an international phone number or business-scoped user ID",
    ))
}

#[cfg(not(feature = "delivery-tracking"))]
pub(crate) struct SendOutcome {
    pub(crate) response: SendResponse,
}

#[cfg(feature = "delivery-tracking")]
type SendOutcome = TrackedSend;

/// Local recording status for a message that Meta has already accepted.
#[cfg(feature = "delivery-tracking")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackingOutcome {
    /// Delivery tracking was disabled or the client was built without a Laravel connection.
    Disabled,
    /// The provider acceptance was recorded locally.
    Recorded,
    /// Meta accepted the send and the local acceptance record could not be written.
    Unavailable,
}

/// Meta's successful response and the outcome of recording that acceptance.
#[cfg(feature = "delivery-tracking")]
pub struct TrackedSend {
    /// Successful API acceptance.
    pub response: SendResponse,
    /// Local recording outcome. A failed write must never trigger a resend.
    pub tracking: TrackingOutcome,
}

#[cfg(feature = "delivery-tracking")]
impl WhatsAppClient {
    async fn record_acceptance(
        &self,
        response: &SendResponse,
        correlation: Option<&CorrelationId>,
    ) -> TrackingOutcome {
        if self.connection_name().is_none()
            || Context::current().is_none()
            || !crate::reliability::settings().delivery_tracking
        {
            return TrackingOutcome::Disabled;
        }
        if let Ok(tracker) = self.deliveries()
            && tracker
                .accepted(response, correlation.map(CorrelationId::as_str))
                .await
                .is_ok()
        {
            return TrackingOutcome::Recorded;
        }
        tracing::warn!(target: "whatsapp", event = "delivery.acceptance_record_failed");
        TrackingOutcome::Unavailable
    }
}
