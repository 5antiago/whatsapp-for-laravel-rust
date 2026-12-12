use laravel::config::Section;
use laravel::console::{Console, command};

use crate::{Error, WebhookProcessingMode, WhatsAppReliabilityConfig};

fn require_durable(config: &WhatsAppReliabilityConfig) -> laravel::Result<()> {
    if config.processing_mode()? != WebhookProcessingMode::Durable {
        return Err(Error::InvalidConfiguration(
            "enable durable webhook processing to use inbox commands",
        )
        .into());
    }
    Ok(())
}

/// Show inbox state counts, oldest received Unix time, and expired leases.
#[command("whatsapp:inbox:stats")]
async fn stats(
    console: &mut Console,
    config: Section<WhatsAppReliabilityConfig>,
    #[arg(long)] connection: Option<String>,
) -> laravel::Result<()> {
    require_durable(&config)?;
    for row in super::store(&config)?.stats(connection.as_deref()).await? {
        console.line(format!(
            "{} count={} oldest_at={} oldest_age_seconds={} expired_leases={}",
            row.state, row.count, row.oldest_at, row.oldest_age_seconds, row.stale
        ));
    }
    Ok(())
}

/// Submit a bounded batch of eligible inbox events to the Laravel queue.
#[command("whatsapp:inbox:recover")]
async fn recover(
    console: &mut Console,
    config: Section<WhatsAppReliabilityConfig>,
    #[arg(long)] connection: Option<String>,
) -> laravel::Result<()> {
    require_durable(&config)?;
    let (eligible, submitted) = super::recover(&config, connection.as_deref()).await?;
    console.line(format!("Eligible {eligible}. Submitted {submitted}."));
    if submitted < eligible {
        return Err(Error::QueueUnavailable.into());
    }
    Ok(())
}

/// List up to 100 failed rows without printing webhook data.
#[command("whatsapp:inbox:failed")]
async fn failed(
    console: &mut Console,
    config: Section<WhatsAppReliabilityConfig>,
    #[arg(long)] connection: Option<String>,
    #[arg(long, default_value_t = 0)] after: i64,
) -> laravel::Result<()> {
    require_durable(&config)?;
    for row in super::store(&config)?
        .failed(connection.as_deref(), after, 100)
        .await?
    {
        console.line(format!(
            "id={} attempts={} failed_at={} code={} retryable={}",
            row.id,
            row.attempts,
            row.failed_at,
            row.code.as_deref().unwrap_or("-"),
            row.has_payload
        ));
    }
    Ok(())
}

/// Retry one retained failed inbox event. A listener can repeat earlier side effects.
#[command("whatsapp:inbox:retry")]
async fn retry(
    console: &mut Console,
    config: Section<WhatsAppReliabilityConfig>,
    id: i64,
    #[arg(long)] connection: Option<String>,
    #[arg(long)] force: bool,
) -> laravel::Result<()> {
    require_durable(&config)?;
    if !force {
        return Err(Error::InvalidConfiguration(
            "pass --force to retry a failed event with possible repeat side effects",
        )
        .into());
    }
    if !super::store(&config)?
        .retry(id, connection.as_deref())
        .await?
    {
        return Err(Error::InvalidConfiguration(
            "no retryable failed event matches that inbox row",
        )
        .into());
    }
    super::submit(&config, vec![id]).await;
    console.line("Retry recorded. Scheduled recovery can submit it again if needed.");
    Ok(())
}

/// Show expired payloads and deduplication keys. Pass --force to apply a bounded batch.
#[command("whatsapp:inbox:prune")]
async fn prune(
    console: &mut Console,
    config: Section<WhatsAppReliabilityConfig>,
    #[arg(long)] connection: Option<String>,
    #[arg(long)] force: bool,
) -> laravel::Result<()> {
    require_durable(&config)?;
    let result = super::store(&config)?
        .prune(
            config.retention_days,
            config.failed_retention_days,
            config.deduplication_days,
            connection.as_deref(),
            force,
        )
        .await?;
    let mode = if force { "Pruned" } else { "Dry run" };
    console.line(format!(
        "{mode}. Payloads {}. Deduplication keys {}.",
        result.payloads, result.tombstones
    ));
    Ok(())
}
