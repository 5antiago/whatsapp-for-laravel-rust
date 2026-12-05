use laravel::config::Section;
use laravel::console::{Console, command};

use crate::{WhatsAppReliabilityConfig, whatsapp, whatsapp_connections};

use super::{DeliveryTracker, application_scope, database, now, persistence};

/// Show a message's locally observed delivery evidence on the selected connection.
#[command("whatsapp:delivery:inspect")]
async fn inspect(
    /// The provider message ID to look up.
    message_id: String,
    /// The configured WhatsApp connection. Defaults to the selected default connection.
    #[arg(long)]
    connection: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    let tracker = match connection {
        Some(connection) => {
            DeliveryTracker::new(&whatsapp_connections().await?.connection(&connection)?)?
        }
        None => DeliveryTracker::new(&whatsapp().await?)?,
    };
    let Some(record) = tracker.find(&message_id).await? else {
        console.line("No delivery evidence found.");
        return Ok(());
    };

    console.line(format!("Status: {}", record.status.as_str()));
    for (label, timestamp) in [
        ("accepted", record.accepted_at),
        ("sent", record.sent_at),
        ("delivered", record.delivered_at),
        ("read", record.read_at),
        ("failed", record.failed_at),
        ("unknown", record.unknown_at),
    ] {
        if let Some(timestamp) = timestamp {
            console.line(format!("{label} occurred_at={timestamp}"));
        }
    }
    if let Some(seconds) = record.estimated_delivery_seconds() {
        console.line(format!("Estimated delivery latency: {seconds}s"));
    }
    for observation in tracker.history(&message_id).await? {
        let status = observation.status.as_str();
        let occurred_at = observation.occurred_at;
        let observed_at = observation.observed_at;
        let code = observation
            .error_code
            .map_or(String::new(), |code| format!(" error_code={code}"));
        console.line(format!(
            "{status} occurred_at={occurred_at} observed_at={observed_at}{code}"
        ));
    }
    Ok(())
}

/// Report or delete a batch of expired delivery records in the application scope.
#[command("whatsapp:delivery:prune")]
async fn prune(
    /// Delete the expired batch. Omitting this switch previews the count without changing data.
    #[arg(long)]
    apply: bool,
    settings: Section<WhatsAppReliabilityConfig>,
    console: &mut Console,
) -> laravel::Result<()> {
    let scope = application_scope(&settings)?;
    let cutoff = now()?.saturating_sub(i64::from(settings.delivery_retention_days) * 86_400);
    let count = persistence::prune(&database(&settings)?, scope, cutoff, apply).await?;
    if apply {
        console.line(format!("Pruned {count} delivery records."));
    } else {
        console.line(format!(
            "{count} delivery records can be pruned in this batch."
        ));
    }
    Ok(())
}
