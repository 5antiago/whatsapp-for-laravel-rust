use std::time::Duration;

use laravel::queue::{Attempt, Job, JobId, PendingDispatch, Queueable, job};
use serde::{Deserialize, Serialize};

use crate::prepared_message::PreparedMessage;
use crate::reliability::{settings, validate_queue};
use crate::{
    CorrelationId, Error, Message, MessageId, Recipient, WhatsAppId, WhatsAppReliabilityConfig,
};

pub(crate) fn route<J: Job>(
    job: J,
    settings: &WhatsAppReliabilityConfig,
    connection: Option<&str>,
    queue: Option<&str>,
) -> Result<PendingDispatch<J>, Error> {
    let config = laravel::config();
    let queue = queue.unwrap_or(&settings.queue_name);
    let connection = validate_queue(
        &config,
        connection.or(settings.queue_connection.as_deref()),
        queue,
    )?;
    Ok(laravel::queue::dispatch(job)
        .on_connection(connection)
        .on_queue(queue))
}

#[cfg(feature = "webhooks")]
pub(crate) async fn push<J: Job>(
    job: J,
    settings: &WhatsAppReliabilityConfig,
) -> Result<JobId, Error> {
    route(job, settings, None, None)?
        .await
        .map_err(|_| Error::QueueUnavailable)
}

/// Placement and pre-request throttling options for a queued send.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct SendQueueOptions {
    /// Overrides the configured Laravel queue connection.
    pub connection: Option<String>,
    /// Overrides the configured queue name.
    pub queue: Option<String>,
    /// Initial delay supported by the selected Laravel queue driver.
    pub delay: Option<Duration>,
    /// Number of delayed resubmissions allowed after the local limiter blocks a send.
    ///
    /// Allows 0 through 5. A local throttle occurs before any provider request.
    pub local_throttle_retries: u8,
}

#[derive(Deserialize, Serialize)]
struct OutboundPayload {
    scope: Option<String>,
    message: PreparedMessage,
    recipient: WhatsAppId,
    reply: Option<MessageId>,
    correlation: Option<CorrelationId>,
    retries: u8,
    throttle_count: u8,
}

#[derive(Queueable)]
struct SendWhatsAppMessage {
    ciphertext: String,
}

#[job(name = "whatsapp.send-message.v1", tries = 1)]
impl SendWhatsAppMessage {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let OutboundPayload {
            scope,
            message,
            recipient,
            reply,
            correlation,
            retries,
            throttle_count,
        } = serde_json::from_str(
            &laravel::crypt::decrypt_string(&self.ciphertext).map_err(|_| Error::QueuePayload)?,
        )
        .map_err(|_| Error::QueuePayload)?;
        let settings = settings();
        if scope != settings.application_scope {
            return Err(Error::InvalidConfiguration(
                "the queued send belongs to a different WhatsApp application scope",
            )
            .into());
        }
        let result = message
            .clone()
            .send(recipient.clone(), reply.clone(), correlation.clone())
            .await;
        if let Err(Error::LocalRateLimited {
            retry_after_seconds,
        }) = result
            && throttle_count < retries
        {
            let base = 1_u64 << throttle_count;
            let jitter = attempt.id().to_string().bytes().map(u64::from).sum::<u64>() % base;
            let delay = Duration::from_secs(retry_after_seconds.max(base + jitter));
            let job = OutboundPayload {
                scope,
                message,
                recipient,
                reply,
                correlation,
                retries,
                throttle_count: throttle_count + 1,
            }
            .job()?;
            route(
                job,
                &settings,
                Some(attempt.connection()),
                Some(attempt.queue()),
            )?
            .delay(delay)
            .await
            .map_err(|_| Error::QueueUnavailable)?;
            return Ok(());
        }
        result.map_err(Into::into)
    }
}

impl OutboundPayload {
    fn job(&self) -> Result<SendWhatsAppMessage, Error> {
        let bytes = serde_json::to_vec(self).map_err(|_| Error::QueuePayload)?;
        if bytes.len() > 64 * 1024 {
            return Err(Error::QueuePayload);
        }
        let plaintext = String::from_utf8(bytes).map_err(|_| Error::QueuePayload)?;
        let ciphertext =
            laravel::crypt::encrypt_string(&plaintext).map_err(|_| Error::QueuePayload)?;
        Ok(SendWhatsAppMessage { ciphertext })
    }
}

impl Recipient {
    /// Validates and queues a message. The returned ID identifies a Laravel job.
    ///
    /// The worker resolves the named connection at runtime. It makes at most one provider
    /// attempt per job run and never schedules a retry after contacting Meta.
    pub async fn queue(self, message: impl Into<Message>) -> Result<JobId, Error> {
        self.queue_with(message, SendQueueOptions::default()).await
    }

    /// Queues a validated message with explicit placement or local throttle policy.
    pub async fn queue_with(
        self,
        message: impl Into<Message>,
        options: SendQueueOptions,
    ) -> Result<JobId, Error> {
        let (message, recipient, reply, correlation) = self.into_queued(message.into())?;
        enqueue(message, recipient, reply, correlation, options).await
    }
}

pub(crate) async fn enqueue(
    message: PreparedMessage,
    recipient: WhatsAppId,
    reply: Option<MessageId>,
    correlation: Option<CorrelationId>,
    options: SendQueueOptions,
) -> Result<JobId, Error> {
    if laravel::context::Context::current().is_none() {
        return Err(Error::ApplicationScope);
    }
    if options.local_throttle_retries > 5 {
        return Err(Error::InvalidConfiguration(
            "queued sends support at most five local throttle retries",
        ));
    }
    let settings = settings();
    let job = OutboundPayload {
        scope: settings.application_scope.clone(),
        message,
        recipient,
        reply,
        correlation,
        retries: options.local_throttle_retries,
        throttle_count: 0,
    }
    .job()?;
    let mut dispatch = route(
        job,
        &settings,
        options.connection.as_deref(),
        options.queue.as_deref(),
    )?;
    if let Some(delay) = options.delay {
        dispatch = dispatch.delay(delay);
    }
    dispatch.await.map_err(|_| Error::QueueUnavailable)
}
