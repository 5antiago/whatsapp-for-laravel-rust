//! Persistent, connection-scoped observations of WhatsApp message delivery.

mod commands;
mod persistence;

#[cfg(feature = "webhooks")]
mod webhook;
#[cfg(feature = "webhooks")]
pub(crate) use webhook::observe;

use std::time::{SystemTime, UNIX_EPOCH};

use laravel::container::Registrar;
use laravel::context::Context;
use laravel::db::AnyConnection;

use crate::{
    Error, MessageId, PhoneNumberId, SendResponse, WhatsAppClient, WhatsAppReliabilityConfig,
};
use persistence::{Observation, Scope};

laravel::db::migrations!(fn migrations = "database/deliveries");

pub(crate) fn register(app: &mut Registrar, config: &WhatsAppReliabilityConfig) {
    if config.delivery_tracking {
        app.migrations().add(migrations());
    }
}

/// The strongest observed status for one Meta message ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DeliveryStatus {
    /// A send response confirmed API acceptance.
    Accepted,
    /// A webhook reported that Meta sent the message to its delivery system.
    Sent,
    /// A webhook confirmed delivery.
    Delivered,
    /// A webhook confirmed reading.
    Read,
    /// A webhook reported a failure without conflicting evidence of delivery or reading.
    Failed,
    /// An unrecognized provider status was observed and stronger evidence is absent.
    Unknown,
}

impl DeliveryStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Read => "read",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }

    fn from_stored(value: &str) -> Self {
        match value {
            "accepted" => Self::Accepted,
            "sent" => Self::Sent,
            "delivered" => Self::Delivered,
            "read" => Self::Read,
            "failed" => Self::Failed,
            _ => Self::Unknown,
        }
    }
}

/// Delivery evidence for a single provider message on a configured connection.
pub struct DeliveryRecord {
    /// Identifier returned by Meta or reported in a status webhook.
    pub message_id: MessageId,
    /// Name of the configured connection that owns the record.
    pub connection_name: String,
    /// Status projected from the observed evidence.
    pub status: DeliveryStatus,
    /// Earliest locally recorded API acceptance, in Unix seconds.
    pub accepted_at: Option<i64>,
    /// Earliest provider-reported sent timestamp, in Unix seconds.
    pub sent_at: Option<i64>,
    /// Earliest provider-reported delivery timestamp, in Unix seconds.
    pub delivered_at: Option<i64>,
    /// Earliest provider-reported read timestamp, in Unix seconds.
    pub read_at: Option<i64>,
    /// Earliest provider-reported failure timestamp, in Unix seconds.
    pub failed_at: Option<i64>,
    /// Earliest timestamp of an unrecognized status, in Unix seconds.
    pub unknown_at: Option<i64>,
    /// Time of the most recent distinct local observation, in Unix seconds.
    pub last_observed_at: i64,
    /// Explicit application correlation identifier supplied with the accepted send.
    pub correlation_id: Option<String>,
}

impl DeliveryRecord {
    /// Returns the estimated delay between local acceptance and provider delivery.
    ///
    /// A missing timestamp or inconsistent clocks leave the latency unknown.
    pub fn estimated_delivery_seconds(&self) -> Option<i64> {
        let elapsed = self.delivered_at?.checked_sub(self.accepted_at?)?;
        (elapsed >= 0).then_some(elapsed)
    }
}

/// A distinct acceptance or status observation. Detailed Meta error payloads are omitted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeliveryObservation {
    /// Local cursor for paginated history, ordered by descending observation ID.
    pub id: i64,
    /// Status reported by the provider or confirmed by an API response.
    pub status: DeliveryStatus,
    /// Provider status time or local acceptance time, in Unix seconds.
    pub occurred_at: i64,
    /// Time the package recorded the observation, in Unix seconds.
    pub observed_at: i64,
    /// Primary numeric Meta error code, when present.
    pub error_code: Option<u32>,
}

/// Reads observations for a single application's configured WhatsApp connection.
pub struct DeliveryTracker {
    connection: AnyConnection,
    scope: Scope,
}

impl DeliveryTracker {
    pub(crate) fn new(client: &WhatsAppClient) -> Result<Self, Error> {
        if Context::current().is_none() {
            return Err(Error::ApplicationScope);
        }
        let connection_name = client.connection_name().ok_or(Error::UnknownConnection)?;
        let config = laravel::config();
        let settings = config.get::<WhatsAppReliabilityConfig>().ok_or(DISABLED)?;
        let scope = Scope {
            application: application_scope(settings)?.to_owned(),
            connection: connection_name.to_owned(),
            phone: client.phone_number_id().clone(),
        };
        Ok(Self {
            connection: database(settings)?,
            scope,
        })
    }

    /// Looks up the evidence for a message. An unobserved ID returns `None`.
    pub async fn find(&self, message_id: impl AsRef<str>) -> Result<Option<DeliveryRecord>, Error> {
        let message_id = MessageId::new(message_id.as_ref())?;
        let record = persistence::find(&self.connection, &self.scope, &message_id).await?;
        Ok(record.map(|record| record.into_public(message_id, self.scope.connection.clone())))
    }

    /// Returns the latest 100 distinct observations in descending cursor order.
    pub async fn history(
        &self,
        message_id: impl AsRef<str>,
    ) -> Result<Vec<DeliveryObservation>, Error> {
        self.history_before(message_id, i64::MAX).await
    }

    /// Returns up to 100 observations whose IDs are strictly below `before_id`.
    ///
    /// Use the last observation's ID to paginate older history.
    pub async fn history_before(
        &self,
        message_id: impl AsRef<str>,
        before_id: i64,
    ) -> Result<Vec<DeliveryObservation>, Error> {
        let message_id = MessageId::new(message_id.as_ref())?;
        persistence::history(&self.connection, &self.scope, &message_id, before_id).await
    }

    pub(crate) async fn accepted(
        &self,
        response: &SendResponse,
        correlation: Option<&str>,
    ) -> Result<(), Error> {
        let observed_at = now()?;
        let mut observations: Vec<_> = response
            .messages
            .iter()
            .map(|message| Observation {
                message_id: &message.id,
                key: "accepted",
                status: DeliveryStatus::Accepted,
                occurred_at: observed_at,
                error_code: None,
                correlation,
            })
            .collect();
        observations.sort_unstable_by(|left, right| {
            left.message_id.as_str().cmp(right.message_id.as_str())
        });
        persistence::record(&self.connection, &self.scope, observed_at, &observations).await
    }
}

const DISABLED: Error = Error::InvalidConfiguration("enable WhatsApp delivery tracking");

fn application_scope(settings: &WhatsAppReliabilityConfig) -> Result<&str, Error> {
    if !settings.delivery_tracking {
        return Err(DISABLED);
    }
    settings.scope()
}

fn database(settings: &WhatsAppReliabilityConfig) -> Result<AnyConnection, Error> {
    crate::storage::database(settings.database_connection.as_deref())
}

fn now() -> Result<i64, Error> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Persistence)?
        .as_secs();
    i64::try_from(seconds).map_err(|_| Error::Persistence)
}

#[cfg(test)]
mod tests;
