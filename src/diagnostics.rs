use laravel::config::Section;
use laravel::console::{Console, command};

use crate::{
    Error, WebhookProcessingMode, WhatsAppConfig, WhatsAppConnections, WhatsAppReliabilityConfig,
};

/// Check the local Laravel WhatsApp configuration and required database tables.
#[command("whatsapp:doctor")]
async fn doctor(
    console: &mut Console,
    whatsapp: Section<WhatsAppConfig>,
    reliability: Section<WhatsAppReliabilityConfig>,
    connections: laravel::container::Inject<WhatsAppConnections>,
    /// Query the configured backend for queue counts. Can contact a remote Laravel queue.
    #[arg(long)]
    probe_queue: bool,
) -> laravel::Result<()> {
    let app = laravel::config();
    whatsapp.validate_webhook()?;
    reliability.validate(&app, &whatsapp)?;
    let mode = reliability.processing_mode()?;
    console.line(format!(
        "WhatsApp {}. Laravel Rust 0.4 interface.",
        env!("CARGO_PKG_VERSION")
    ));
    console.line(format!(
        "Configured business phone connections: {}. Webhook route enabled: {}. Mode: {mode:?}.",
        connections.len(),
        whatsapp.webhook_enabled,
    ));
    #[cfg(feature = "management")]
    if let Ok(client) = connections.default_connection() {
        console.line(format!(
            "Default WhatsApp business account configured: {}. Remote permissions unchecked.",
            client.business_account_id().is_some()
        ));
    }
    if whatsapp.webhook_enabled {
        console.line("Webhook signing secret and subscription token are configured.");
    }
    if probe_queue || mode != WebhookProcessingMode::Inline {
        let queue = crate::reliability::validate_queue(
            &app,
            reliability.queue_connection.as_deref(),
            &reliability.queue_name,
        )?;
        let queues = app.section::<laravel::config::queue::Queue>();
        console.line(format!(
            "Queue driver configured: {}.",
            queues.connections[queue].driver()
        ));
        if probe_queue {
            let sizes = laravel::task::timeout(
                std::time::Duration::from_secs(5),
                laravel::queue::manager().sizes(queue, &reliability.queue_name),
            )
            .await
            .map_err(|_| Error::OperationalQueueProbe)?
            .map_err(|_| Error::OperationalQueueProbe)?;
            if let Some(sizes) = sizes {
                console.line(format!(
                    "Queue reachable. Pending {}. Delayed {}. Reserved {}. Approximate counts: {}.",
                    sizes.pending, sizes.delayed, sizes.reserved, sizes.approximate
                ));
            } else {
                console
                    .line("The driver does not expose queue size. Backend readiness unverified.");
            }
        } else {
            console.line("Queue backend unchecked.");
        }
        console.line("Worker processes unchecked.");
    }
    if mode == WebhookProcessingMode::Durable {
        console.line(if reliability.schedule_recovery {
            "Laravel recovery task registered. Scheduler process unchecked."
        } else {
            "Run whatsapp:inbox:recover regularly from the application scheduler."
        });
    }
    #[cfg(any(feature = "durable-inbox", feature = "delivery-tracking"))]
    if reliability.delivery_tracking || mode == WebhookProcessingMode::Durable {
        let db = crate::storage::database(reliability.database_connection.as_deref())?;
        if mode == WebhookProcessingMode::Durable {
            db.query("SELECT id FROM whatsapp_inbox WHERE 1 = 0")
                .use_write_connection()
                .select()
                .await
                .map_err(|_| Error::Persistence)?;
            console.line("Inbox table is available on the configured database writer.");
        }
        if reliability.delivery_tracking {
            db.query("SELECT d.id FROM whatsapp_deliveries d JOIN whatsapp_delivery_observations o ON o.delivery_id = d.id WHERE 1 = 0")
                .use_write_connection().select().await.map_err(|_| Error::Persistence)?;
            console.line("Delivery tables are available on the configured database writer.");
        }
    }
    if reliability.encrypt_webhook_payloads {
        laravel::crypt::encrypt_string("whatsapp-doctor").map_err(|_| Error::WebhookEncryption)?;
        console.line("Laravel can encrypt webhook payloads with its active application key.");
    }
    console.line(format!(
        "Delivery tracking enabled: {}. Default send budget: {} per minute.",
        reliability.delivery_tracking, reliability.rate_limit_per_minute,
    ));
    console.line("Meta connectivity and public webhook reachability unchecked.");
    Ok(())
}
