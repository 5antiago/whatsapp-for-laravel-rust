use super::VerifiedWebhook;
#[cfg(any(feature = "queue", feature = "delivery-tracking"))]
use super::normalized::NormalizedEvent;
use crate::{WebhookProcessingMode, WhatsAppReliabilityConfig};

pub(super) async fn accept(
    webhook: VerifiedWebhook,
    settings: &WhatsAppReliabilityConfig,
) -> laravel::Result<()> {
    match settings.processing_mode()? {
        WebhookProcessingMode::Inline => inline(webhook, settings).await,
        #[cfg(feature = "queue")]
        WebhookProcessingMode::Queued => super::queued::accept(webhook, settings).await,
        #[cfg(feature = "durable-inbox")]
        WebhookProcessingMode::Durable => crate::inbox::accept(webhook, settings).await,
        #[allow(unreachable_patterns)]
        _ => Err(crate::Error::InvalidConfiguration(
            "enable the Cargo feature for the webhook processing mode",
        )
        .into()),
    }
}

async fn inline(
    webhook: VerifiedWebhook,
    settings: &WhatsAppReliabilityConfig,
) -> laravel::Result<()> {
    #[cfg(feature = "delivery-tracking")]
    if settings.delivery_tracking {
        for event in webhook.into_normalized() {
            dispatch(event).await?;
        }
        return Ok(());
    }
    let _ = settings;
    webhook.dispatch().await
}

#[cfg(any(feature = "queue", feature = "delivery-tracking"))]
pub(super) async fn dispatch(event: NormalizedEvent) -> laravel::Result<()> {
    #[cfg(feature = "delivery-tracking")]
    crate::deliveries::observe(&event).await?;
    event.decode().dispatch().await
}
