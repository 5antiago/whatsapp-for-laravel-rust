use laravel::config::Config;

use crate::{Error, WhatsAppConfig};

pub(crate) const MAX_LEASE_SECONDS: u32 = 3_600;

/// Selects when the webhook route acknowledges a verified delivery.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WebhookProcessingMode {
    /// Acknowledge after dispatching events in the HTTP request.
    #[default]
    Inline,
    /// Acknowledge after all normalized jobs are accepted by the configured queue.
    Queued,
    /// Acknowledge after committing the events to the database inbox.
    Durable,
}

/// Optional Laravel infrastructure used by the package.
///
/// Install overrides through `ApplicationBuilder::with_config`. Inline mode and delivery
/// tracking disabled preserve the infrastructure requirements of an existing installation.
#[derive(Clone, laravel::config::Section)]
#[non_exhaustive]
pub struct WhatsAppReliabilityConfig {
    #[env("WHATSAPP_WEBHOOK_PROCESSING", default = "inline")]
    processing: String,
    /// Encrypt asynchronous webhook payloads with Laravel's application key.
    #[env("WHATSAPP_WEBHOOK_ENCRYPT_PAYLOADS", default = false)]
    pub encrypt_webhook_payloads: bool,
    /// Stable namespace shared by processes of one application.
    #[env("WHATSAPP_APPLICATION_SCOPE")]
    pub application_scope: Option<String>,
    /// Named Laravel queue connection. Uses Laravel's default when omitted.
    #[env("WHATSAPP_QUEUE_CONNECTION")]
    pub queue_connection: Option<String>,
    /// Queue name used by package webhook and outbound jobs.
    #[env("WHATSAPP_QUEUE_NAME", default = "whatsapp")]
    pub queue_name: String,
    /// Inbox and delivery tables live on this Laravel database connection.
    #[env("WHATSAPP_DATABASE_CONNECTION")]
    pub database_connection: Option<String>,
    /// Maximum inbox claims before an event requires operator intervention.
    #[env("WHATSAPP_INBOX_MAX_ATTEMPTS", default = 5)]
    pub max_attempts: u32,
    /// Interval in seconds after which another worker can claim interrupted work.
    #[env("WHATSAPP_INBOX_LEASE_SECONDS", default = 120)]
    pub lease_seconds: u32,
    /// Minimum seconds between recovery dispatches for the same inbox row.
    #[env("WHATSAPP_INBOX_RECOVERY_INTERVAL_SECONDS", default = 60)]
    pub recovery_interval_seconds: u32,
    /// Register the minute-based recovery task with Laravel's scheduler.
    #[env("WHATSAPP_INBOX_SCHEDULE_RECOVERY", default = true)]
    pub schedule_recovery: bool,
    /// Days to keep processed payloads.
    #[env("WHATSAPP_INBOX_RETENTION_DAYS", default = 7)]
    pub retention_days: u32,
    /// Days to keep terminal failures available for manual retry.
    #[env("WHATSAPP_INBOX_FAILED_RETENTION_DAYS", default = 30)]
    pub failed_retention_days: u32,
    /// Minimum days to keep a deduplication key after completion.
    #[env("WHATSAPP_INBOX_DEDUPLICATION_DAYS", default = 14)]
    pub deduplication_days: u32,
    /// Send budget per business phone per minute. Zero disables the application default.
    #[env("WHATSAPP_RATE_LIMIT_PER_MINUTE", default = 0)]
    pub rate_limit_per_minute: u32,
    /// Store local observations of outbound acceptance and provider delivery.
    #[env("WHATSAPP_DELIVERY_TRACKING_ENABLED", default = false)]
    pub delivery_tracking: bool,
    /// Days to keep delivery records since the most recent local observation.
    #[env("WHATSAPP_DELIVERY_RETENTION_DAYS", default = 30)]
    pub delivery_retention_days: u32,
}

impl WhatsAppReliabilityConfig {
    /// Overrides the webhook processing mode programmatically.
    pub fn with_processing(mut self, mode: WebhookProcessingMode) -> Self {
        self.processing = match mode {
            WebhookProcessingMode::Inline => "inline",
            WebhookProcessingMode::Queued => "queued",
            WebhookProcessingMode::Durable => "durable",
        }
        .to_owned();
        self
    }

    /// Returns the configured mode or a configuration error for an unknown value.
    pub fn processing_mode(&self) -> Result<WebhookProcessingMode, Error> {
        match self.processing.as_str() {
            "inline" => Ok(WebhookProcessingMode::Inline),
            "queued" => Ok(WebhookProcessingMode::Queued),
            "durable" => Ok(WebhookProcessingMode::Durable),
            _ => Err(Error::InvalidConfiguration(
                "WHATSAPP_WEBHOOK_PROCESSING must be inline, queued, or durable",
            )),
        }
    }

    pub(crate) fn validate(&self, config: &Config, webhook: &WhatsAppConfig) -> Result<(), Error> {
        let mode = self.processing_mode()?;
        if mode != WebhookProcessingMode::Inline && !webhook.webhook_enabled {
            return Err(Error::InvalidConfiguration(
                "queued and durable webhook processing require WHATSAPP_WEBHOOK_ENABLED",
            ));
        }
        if mode == WebhookProcessingMode::Queued && !cfg!(feature = "queue") {
            return Err(Error::InvalidConfiguration(
                "queued webhooks require the queue feature",
            ));
        }
        if mode == WebhookProcessingMode::Durable && !cfg!(feature = "durable-inbox") {
            return Err(Error::InvalidConfiguration(
                "durable webhooks require the durable-inbox feature",
            ));
        }
        if self.encrypt_webhook_payloads
            && (mode == WebhookProcessingMode::Inline || config.app.key.is_none())
        {
            return Err(Error::InvalidConfiguration(
                "webhook payload encryption requires queued or durable processing and Laravel APP_KEY",
            ));
        }
        if mode != WebhookProcessingMode::Inline {
            validate_queue(config, self.queue_connection.as_deref(), &self.queue_name)?;
        }
        if self.delivery_tracking && !cfg!(feature = "delivery-tracking") {
            return Err(Error::InvalidConfiguration(
                "delivery tracking requires the delivery-tracking feature",
            ));
        }
        if self.delivery_tracking || mode != WebhookProcessingMode::Inline {
            self.scope()?;
        }
        if self.delivery_tracking || mode == WebhookProcessingMode::Durable {
            #[cfg(any(feature = "durable-inbox", feature = "delivery-tracking"))]
            crate::storage::validate_database(config, self.database_connection.as_deref())?;
        }
        if mode == WebhookProcessingMode::Durable
            && (!(1..=25).contains(&self.max_attempts)
                || !(10..=MAX_LEASE_SECONDS).contains(&self.lease_seconds)
                || !(10..=86_400).contains(&self.recovery_interval_seconds)
                || self.retention_days == 0
                || self.failed_retention_days == 0
                || self.deduplication_days < self.retention_days)
        {
            return Err(Error::InvalidConfiguration(
                "invalid inbox attempts, lease, recovery, or retention limits",
            ));
        }
        if self.delivery_tracking && self.delivery_retention_days == 0 {
            return Err(Error::InvalidConfiguration(
                "delivery retention must be at least one day",
            ));
        }
        Ok(())
    }

    pub(crate) fn scope(&self) -> Result<&str, Error> {
        self.application_scope
            .as_deref()
            .filter(|scope| {
                (1..=128).contains(&scope.len())
                    && scope
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            })
            .ok_or(Error::InvalidConfiguration(
                "set WHATSAPP_APPLICATION_SCOPE to a stable 1-128 character application name",
            ))
    }
}

pub(crate) fn validate_queue<'a>(
    config: &'a Config,
    connection: Option<&'a str>,
    queue: &str,
) -> Result<&'a str, Error> {
    use laravel::config::queue::{ConnectionConfig, Queue};
    let routes = config.section::<Queue>();
    let connection = connection.unwrap_or(&routes.default);
    if queue.trim().is_empty() {
        return Err(Error::InvalidConfiguration(
            "the WhatsApp queue name must not be blank",
        ));
    }
    let durable = |name| {
        matches!(
            routes.connections.get(name),
            Some(
                ConnectionConfig::Database(_)
                    | ConnectionConfig::Redis(_)
                    | ConnectionConfig::Sqs(_)
                    | ConnectionConfig::Cloud(_)
            ),
        )
    };
    if !durable(connection)
        || (config.app.env.as_str() == "testing" && !durable(routes.default.as_str()))
    {
        return Err(Error::InvalidConfiguration(
            "configure a database, Redis, SQS, or Cloud Laravel queue for WhatsApp jobs, including the testing default",
        ));
    }
    Ok(connection)
}

pub(crate) fn settings() -> WhatsAppReliabilityConfig {
    laravel::config()
        .get::<WhatsAppReliabilityConfig>()
        .cloned()
        .unwrap_or_default()
}
