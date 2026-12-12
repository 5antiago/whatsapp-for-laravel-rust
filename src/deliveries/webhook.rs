use sha2::{Digest, Sha256};

use crate::webhooks::normalized::{EventKind, NormalizedEvent};
use crate::{MessageId, WhatsAppReliabilityConfig, whatsapp_connections};

use super::persistence::{self, Observation};
use super::{DeliveryStatus, DeliveryTracker, now};

pub(crate) async fn observe(event: &NormalizedEvent) -> laravel::Result<()> {
    if !matches!(event.kind, EventKind::Status)
        || event.raw["recipient_type"].as_str() == Some("group")
        || !laravel::config()
            .get::<WhatsAppReliabilityConfig>()
            .is_some_and(|settings| settings.delivery_tracking)
    {
        return Ok(());
    }

    let Some((message_id, occurred_at, original_status)) = identification(&event.raw) else {
        return Ok(());
    };
    let Some(phone) = &event.metadata.phone_number_id else {
        return Ok(());
    };
    let Some(client) = whatsapp_connections().await?.for_phone_number(phone).ok() else {
        return Ok(());
    };
    if client
        .business_account_id()
        .is_some_and(|account| event.metadata.business_account_id.as_ref() != Some(account))
    {
        return Ok(());
    }

    let status = match original_status {
        "sent" => DeliveryStatus::Sent,
        "delivered" => DeliveryStatus::Delivered,
        "read" => DeliveryStatus::Read,
        "failed" => DeliveryStatus::Failed,
        _ => DeliveryStatus::Unknown,
    };
    let error_code = event.raw["errors"]
        .as_array()
        .and_then(|errors| errors.first())
        .and_then(|error| error["code"].as_u64())
        .and_then(|code| u32::try_from(code).ok());
    let key = format!(
        "v1:{}:{occurred_at}:{error_code:?}",
        hex::encode(Sha256::digest(original_status.as_bytes()))
    );
    let observation = Observation {
        message_id: &message_id,
        key: &key,
        status,
        occurred_at,
        error_code,
        correlation: None,
    };

    let tracker = DeliveryTracker::new(&client)?;
    persistence::record(&tracker.connection, &tracker.scope, now()?, &[observation]).await?;
    metrics::counter!("whatsapp.delivery.status_updates", "status" => status.as_str()).increment(1);
    tracing::debug!(target: "whatsapp", event = "delivery.observed", status = status.as_str());
    Ok(())
}

fn identification(raw: &serde_json::Value) -> Option<(MessageId, i64, &str)> {
    let id = MessageId::new(raw["id"].as_str()?).ok()?;
    let timestamp = raw["timestamp"].as_str()?.parse::<i64>().ok()?;
    let status = raw["status"].as_str().filter(|value| !value.is_empty())?;
    (timestamp >= 0).then_some((id, timestamp, status))
}
