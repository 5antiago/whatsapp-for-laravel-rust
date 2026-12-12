use laravel::queue::{Queueable, job};

use super::VerifiedWebhook;
use super::normalized::NormalizedEvent;
use crate::{Error, WhatsAppConnections, WhatsAppReliabilityConfig, whatsapp_connections};

const QUEUED_EVENT_BYTES: usize = 64 * 1024;
const DURABLE_BATCH_BYTES: usize = 12 * 1024 * 1024;

pub(crate) struct EncodedEvent {
    #[cfg(feature = "durable-inbox")]
    pub(crate) key: String,
    pub(crate) connection: Option<String>,
    pub(crate) payload: String,
}

pub(crate) async fn encode(
    webhook: VerifiedWebhook,
    durable: bool,
    encrypt: bool,
) -> laravel::Result<Vec<EncodedEvent>> {
    let events = webhook.into_normalized();
    let registry = whatsapp_connections().await?;
    let mut total = 0;
    events
        .into_iter()
        .map(|event| {
            let payload = serde_json::to_string(&event).map_err(|_| Error::Serialization)?;
            if !durable && payload.len() > QUEUED_EVENT_BYTES {
                return Err(Error::WebhookProcessingLimit.into());
            }
            let payload = if encrypt {
                format!(
                    "encrypted:v1:{}",
                    laravel::crypt::encrypt_string(&payload)
                        .map_err(|_| Error::WebhookEncryption)?
                )
            } else {
                payload
            };
            total += payload.len();
            if total > DURABLE_BATCH_BYTES {
                return Err(Error::WebhookProcessingLimit.into());
            }
            let connection = event_connection(&registry, &event)
                .and_then(|client| client.connection_name().map(str::to_owned));
            Ok(EncodedEvent {
                #[cfg(feature = "durable-inbox")]
                key: if durable {
                    event.idempotency_key()
                } else {
                    String::new()
                },
                connection,
                payload,
            })
        })
        .collect()
}

fn event_connection(
    registry: &WhatsAppConnections,
    event: &NormalizedEvent,
) -> Option<crate::WhatsAppClient> {
    registry
        .for_phone_number(event.metadata.phone_number_id.as_ref()?)
        .ok()
}

pub(crate) async fn dispatch_normalized(
    payload: &str,
    connection: Option<&str>,
) -> laravel::Result<()> {
    let decrypted;
    let payload = if let Some(ciphertext) = payload.strip_prefix("encrypted:v1:") {
        decrypted =
            laravel::crypt::decrypt_string(ciphertext).map_err(|_| Error::WebhookEncryption)?;
        decrypted.as_str()
    } else {
        payload
    };
    let event: NormalizedEvent =
        serde_json::from_str(payload).map_err(|_| Error::InvalidWebhookPayload)?;
    let registry = whatsapp_connections().await?;
    let client = event_connection(&registry, &event);
    if client
        .as_ref()
        .and_then(crate::WhatsAppClient::connection_name)
        != connection
    {
        return Err(Error::WrongPhoneNumber.into());
    }
    if let Some(client) = client
        && client
            .business_account_id()
            .is_some_and(|account| event.metadata.business_account_id.as_ref() != Some(account))
    {
        return Err(Error::WrongBusinessAccount.into());
    }
    super::dispatch::dispatch(event).await
}

#[derive(Queueable)]
struct ProcessQueuedWebhook {
    scope: Option<String>,
    connection: Option<String>,
    payload: String,
}

#[job(name = "whatsapp.process-queued-webhook.v1", tries = 1)]
impl ProcessQueuedWebhook {
    async fn handle(self) -> laravel::Result<()> {
        let settings = crate::reliability::settings();
        if self.scope != settings.application_scope {
            return Err(Error::InvalidConfiguration(
                "the queued webhook belongs to a different WhatsApp application scope",
            )
            .into());
        }
        dispatch_normalized(&self.payload, self.connection.as_deref())
            .await
            .map_err(|_| Error::WebhookProcessingFailed.into())
    }
}

pub(super) async fn accept(
    webhook: VerifiedWebhook,
    settings: &WhatsAppReliabilityConfig,
) -> laravel::Result<()> {
    require_immediate_dispatch().await?;
    for event in encode(webhook, false, settings.encrypt_webhook_payloads).await? {
        crate::queue::push(
            ProcessQueuedWebhook {
                scope: settings.application_scope.clone(),
                connection: event.connection,
                payload: event.payload,
            },
            settings,
        )
        .await?;
    }
    Ok(())
}

async fn require_immediate_dispatch() -> laravel::Result<()> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let reached = Arc::new(AtomicBool::new(false));
    let callback = Arc::clone(&reached);
    laravel::db::after_commit(move || async move {
        callback.store(true, Ordering::Relaxed);
        Ok(())
    })
    .await?;
    if !reached.load(Ordering::Relaxed) {
        return Err(Error::InvalidConfiguration(
            "exclude the queued WhatsApp webhook route from database transaction middleware",
        )
        .into());
    }
    Ok(())
}
