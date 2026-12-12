mod commands;
mod store;

use std::time::{Duration, Instant};

use laravel::container::Registrar;
use laravel::queue::{Queueable, job};

use self::store::{NewEvent, Outcome, Store};
use crate::reliability::MAX_LEASE_SECONDS;
use crate::webhooks::{VerifiedWebhook, queued};
use crate::{Error, WebhookProcessingMode, WhatsAppReliabilityConfig};

laravel::db::migrations!(fn migrations = "database/inbox");

pub(crate) fn register(app: &mut Registrar, config: &WhatsAppReliabilityConfig) {
    if matches!(config.processing_mode(), Ok(WebhookProcessingMode::Durable)) {
        app.migrations().add(migrations());
        if config.schedule_recovery {
            app.schedule()
                .command("whatsapp:inbox:recover")
                .every_minute();
        }
    }
}

fn store(config: &WhatsAppReliabilityConfig) -> Result<Store, Error> {
    let scope = config.scope()?.to_owned();
    let db = crate::storage::database(config.database_connection.as_deref())?;
    Ok(Store::new(db, scope))
}

pub(crate) async fn accept(
    webhook: VerifiedWebhook,
    config: &WhatsAppReliabilityConfig,
) -> laravel::Result<()> {
    let inbox = store(config)?;
    let events: Vec<_> = queued::encode(webhook, true, config.encrypt_webhook_payloads)
        .await?
        .into_iter()
        .map(|event| NewEvent {
            key: event.key,
            connection: event.connection,
            payload: event.payload,
        })
        .collect();
    let total = events.len();
    let ids = inbox.accept(&events).await?;
    metrics::counter!("whatsapp.inbox.persisted").increment(ids.len() as u64);
    metrics::counter!("whatsapp.inbox.duplicates").increment((total - ids.len()) as u64);
    tracing::info!(target: "whatsapp", event = "inbox.accepted", persisted = ids.len(), duplicates = total - ids.len());
    if tokio::time::timeout(Duration::from_secs(2), submit(config, ids))
        .await
        .is_err()
    {
        tracing::warn!(target: "whatsapp", event = "inbox.dispatch_timed_out");
    }
    Ok(())
}

async fn submit(config: &WhatsAppReliabilityConfig, ids: Vec<i64>) -> usize {
    let Ok(scope) = config.scope() else { return 0 };
    let mut pushed = 0;
    for id in ids {
        let job = ProcessInboxEvent {
            scope: scope.to_owned(),
            id,
        };
        if crate::queue::push(job, config).await.is_err() {
            tracing::warn!(target: "whatsapp", event = "inbox.dispatch_failed");
            break;
        }
        pushed += 1;
    }
    pushed
}

async fn recover(
    config: &WhatsAppReliabilityConfig,
    connection: Option<&str>,
) -> laravel::Result<(usize, usize)> {
    let (ids, exhausted) = store(config)?
        .recover(
            100,
            config.max_attempts,
            config.recovery_interval_seconds,
            connection,
        )
        .await?;
    metrics::counter!("whatsapp.inbox.finished", "state" => "failed").increment(exhausted);
    let eligible = ids.len();
    let pushed = submit(config, ids).await;
    metrics::counter!("whatsapp.inbox.recovered").increment(pushed as u64);
    tracing::info!(target: "whatsapp", event = "inbox.recovered", eligible, pushed, exhausted);
    Ok((eligible, pushed))
}

#[derive(Queueable)]
struct ProcessInboxEvent {
    scope: String,
    id: i64,
}

#[job(
    name = "whatsapp.process-inbox.v1",
    tries = 1,
    timeout = Duration::from_secs(u64::from(MAX_LEASE_SECONDS) + 60),
)]
impl ProcessInboxEvent {
    async fn handle(self) -> laravel::Result<()> {
        let config = crate::reliability::settings();
        if config.scope()? != self.scope {
            return Err(Error::InvalidConfiguration(
                "the queued inbox event belongs to a different WhatsApp application scope",
            )
            .into());
        }
        let inbox = store(&config)?;
        let Some(claim) = inbox
            .claim(self.id, config.lease_seconds, config.max_attempts)
            .await?
        else {
            return Ok(());
        };
        let started = Instant::now();
        metrics::histogram!("whatsapp.inbox.processing_lag_seconds")
            .record(claim.lag_seconds.max(0) as f64);
        tracing::debug!(target: "whatsapp", event = "inbox.claimed", attempt = claim.attempts);
        let result = tokio::time::timeout(
            Duration::from_secs(u64::from(config.lease_seconds.saturating_sub(2))),
            queued::dispatch_normalized(&claim.payload, claim.connection.as_deref()),
        )
        .await;
        let (outcome, state) = match result {
            Ok(Ok(())) => (Outcome::Processed, "processed"),
            result => {
                let code = match result {
                    Err(_) => "timeout",
                    Ok(Err(ref error))
                        if matches!(
                            error.downcast_ref::<Error>(),
                            Some(
                                Error::WrongBusinessAccount
                                    | Error::WrongPhoneNumber
                                    | Error::InvalidWebhookPayload
                            )
                        ) =>
                    {
                        "invalid_event"
                    }
                    _ => "dispatch_failed",
                };
                if claim.attempts >= i64::from(config.max_attempts) || code == "invalid_event" {
                    (Outcome::Failed { code }, "failed")
                } else {
                    let delay_seconds = retry_delay(self.id, claim.attempts);
                    (
                        Outcome::Retry {
                            delay_seconds,
                            code,
                        },
                        "retry_scheduled",
                    )
                }
            }
        };
        let saved = inbox.finish(&claim, outcome).await?;
        metrics::histogram!("whatsapp.inbox.processing_duration_seconds")
            .record(started.elapsed().as_secs_f64());
        if saved {
            metrics::counter!("whatsapp.inbox.finished", "state" => state).increment(1);
        }
        tracing::info!(target: "whatsapp", event = "inbox.processing_finished", state, saved, duration_ms = started.elapsed().as_secs_f64() * 1000.0);
        Ok(())
    }
}

fn retry_delay(id: i64, attempts: i64) -> u32 {
    let seconds = 5 << attempts.saturating_sub(1).clamp(0, 8);
    let jitter = id.rem_euclid(i64::from(seconds / 2 + 1)) as u32;
    (seconds + jitter).min(900)
}

#[cfg(test)]
mod tests {
    use laravel::queue::Job;

    use super::*;

    #[test]
    fn native_worker_deadline_allows_inbox_to_record_its_own_timeout() {
        let options = ProcessInboxEvent::options();
        assert_eq!(options.tries, Some(1));
        let deadline = Duration::from(options.timeout.expect("explicit native worker deadline"));
        assert!(deadline > Duration::from_secs(u64::from(MAX_LEASE_SECONDS)));
    }
}
