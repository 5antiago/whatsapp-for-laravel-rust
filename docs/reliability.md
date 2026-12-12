# Run WhatsApp reliably in Laravel Rust

## Choose a deployment profile

| Profile | Features | Acknowledgement | Required infrastructure |
| --- | --- | --- | --- |
| Minimal | Default features, or `webhooks` alone | `inline` awaits Laravel's listeners in the HTTP request. A listener error returns HTTP 500. | None beyond the Laravel app. |
| Asynchronous | Add `queue` and keep `webhooks` for inbound processing | `queued` returns HTTP 200 after Laravel accepts all event jobs. | A Laravel worker and a durable Laravel queue connection. |
| Durable | Add `durable-inbox` and optionally `delivery-tracking` | `durable` returns HTTP 200 after the inbox transaction commits. | PostgreSQL or SQLite, a Laravel queue, workers, and scheduled recovery. |

The `queue` feature compiles Laravel's SQLite driver so the package can check deferred dispatch in any application build. A Redis, SQS, or Cloud queue needs no WhatsApp database connection.

Set `WHATSAPP_WEBHOOK_ENABLED=true` and keep the existing webhook path, signing secret, and verification token. Set `WHATSAPP_WEBHOOK_PROCESSING` to switch profiles. Disable transaction middleware for the queued webhook route so job dispatch completes before the HTTP response. If a queued batch fails partway, jobs Laravel has accepted can still run. Meta can replay that batch. Enable durable mode for persistent intake deduplication.

Laravel provides the database, Redis, SQS, and Cloud queue drivers. Use the driver features and configuration in the application. SQLite and PostgreSQL are tested with Laravel's database queue. Redis, SQS, and Laravel Cloud use the same native dispatch interface and need deployment-level verification. The package rejects Laravel's sync and discard connections for asynchronous processing. SQS FIFO requires package support for message grouping, so use a standard queue. [Laravel queue drivers](https://laravel.com/rust/docs/queues#drivers)

## Configure optional infrastructure

Use the environment or install `WhatsAppReliabilityConfig` through `ApplicationBuilder::with_config`. Keep the same application scope, database, keys, and named WhatsApp connections across the web server, workers, and scheduler.

| Variable | Default | Meaning |
| --- | --- | --- |
| `WHATSAPP_WEBHOOK_PROCESSING` | `inline` | `inline`, `queued`, or `durable`. |
| `WHATSAPP_APPLICATION_SCOPE` | Unset | Required for asynchronous webhooks or delivery tracking. Use a unique, stable application name with up to 128 ASCII letters, digits, dots, hyphens, or underscores. |
| `WHATSAPP_QUEUE_CONNECTION` | Laravel default | Named Laravel connection. Applies to webhook and outbound WhatsApp jobs. |
| `WHATSAPP_QUEUE_NAME` | `whatsapp` | Queue consumed by your workers. |
| `WHATSAPP_DATABASE_CONNECTION` | Laravel default | Connection that holds inbox and delivery tables. Required only with those capabilities enabled. |
| `WHATSAPP_INBOX_MAX_ATTEMPTS` | `5` | Maximum claims per event. Valid range is 1 through 25. |
| `WHATSAPP_INBOX_LEASE_SECONDS` | `120` | Processing lease in seconds. Valid range is 10 through 3600. |
| `WHATSAPP_INBOX_SCHEDULE_RECOVERY` | `true` | Registers the recovery command with Laravel on a one-minute cadence. |
| `WHATSAPP_INBOX_RECOVERY_INTERVAL_SECONDS` | `60` | Minimum time between scheduled submissions for the same row. Valid range is 10 through 86400. |
| `WHATSAPP_INBOX_RETENTION_DAYS` | `7` | Days to retain a processed payload after completion. |
| `WHATSAPP_INBOX_FAILED_RETENTION_DAYS` | `30` | Days to retain a terminal failure's payload for inspection and retry. |
| `WHATSAPP_INBOX_DEDUPLICATION_DAYS` | `14` | Minimum days to retain a terminal row's deduplication key. |
| `WHATSAPP_WEBHOOK_ENCRYPT_PAYLOADS` | `false` | Encrypt queued or durable webhook payloads with the Laravel application key. |
| `WHATSAPP_DELIVERY_TRACKING_ENABLED` | `false` | Persist local send acceptance and verified status observations. |
| `WHATSAPP_DELIVERY_RETENTION_DAYS` | `30` | Days after the last distinct observation before a delivery record can be pruned. |
| `WHATSAPP_RATE_LIMIT_PER_MINUTE` | `0` | Laravel rate-limit budget per business phone. Zero disables the default. |

Install the native `laravel::queue::tables!()` migration if you choose a database queue or database failed-job storage. Run Laravel's migrations explicitly on the configured database. The provider registers migrations and schedules at startup. It performs no migrations or Meta requests at registration.

```sh
laravel migrate --database production --force
laravel whatsapp:doctor --probe-queue
laravel queue:work database --queue=whatsapp --concurrency=4
```

Use `laravel schedule:work` for local development or invoke `schedule:run` every minute under your production scheduler. On Laravel Cloud, run migrations as a deployment command, use your configured worker connection, and enable a scheduler process. Use a stable worker binary and restart workers on deploy. Configure database and queue connection names independently if they use separate backends. [Laravel migrations](https://laravel.com/rust/docs/migrations) · [Laravel scheduling](https://laravel.com/rust/docs/scheduling)

## Recover interrupted processing

The inbox is the durable source for accepted work. The route inserts all normalized events in one transaction. The database enforces unique keys, so a replay can carry duplicates and new events in one request. The route tries to submit fresh row IDs for up to two seconds after commit. Recovery finds eligible rows if that submission fails or the process exits after committing. Running recovery from several instances is safe. The database claim prevents duplicate jobs from holding the same live lease.

| Current state | Next state |
| --- | --- |
| Pending or due retry | Processing when a worker acquires a claim. |
| Processing | Processed when the listener chain succeeds and the worker owns a live claim. |
| Processing | Retry scheduled on a retryable failure with attempts remaining. |
| Processing | Failed on an invalid stored event or exhausted attempts. |
| Processing with an expired lease | A new processing claim, or failed if the attempts are exhausted. |
| Failed with retained payload | Pending after explicit operator retry. |
| Processed | Payload pruning, then deduplication key pruning. |

The inbox owns retries. Each Laravel inbox job has one attempt. Recovery drives exponential backoff with bounded jitter, renews work after an expired claim, and keeps terminal failures visible. The listener deadline is two seconds shorter than its lease. The native job has a separate 3660-second ceiling to leave time for database operations around the listener. Fencing protects the database against stale completion. A worker can still crash after an application listener commits work and before it records completion.

Use `MessageReceived::idempotency_key()` in application storage. Commit the key together with the listener's database changes. For external effects, use a provider's own idempotency contract or an application outbox. Laravel Rust 0.2's queued-listener contract requires queueable event types. The package's existing events complete once Laravel finishes the awaited listeners. An awaited listener can enqueue its own job, whose execution is independent of the inbox.

```sh
laravel whatsapp:inbox:stats --connection support
laravel whatsapp:inbox:recover
laravel whatsapp:inbox:failed --after 0
laravel whatsapp:inbox:retry 42 --force
laravel whatsapp:inbox:prune
laravel whatsapp:inbox:prune --force
```

These commands operate in the configured application scope. Inbox commands also accept a named WhatsApp connection filter. Failed row IDs are internal inbox IDs. A failed event keeps its identity on retry. Inspect any possible side effects before retrying. Processing never replays successful rows automatically.

## Inspect delivery and send failures

With `delivery-tracking` enabled and migrated, use `client.deliveries()?.find(id).await?` and `history(id).await?`. Use `history_before(id, cursor)` for older observations. This reports locally observed evidence for your selected business phone.

API acceptance and provider `sent` are different milestones. The projection keeps positive delivery or read evidence when delayed sent, failed, or unknown statuses arrive. With no read or delivery evidence, a failure takes precedence over sent. The tracker keeps conflicting observations in the history, deduplicates repeated status events, and merges a later acceptance with an earlier webhook. A message sent elsewhere can appear once the app sees its status webhook. The projection tracks individual messages. Group status webhooks remain visible to event listeners.

Use `Recipient::correlation_id(CorrelationId::new("order-42")?)` with a non-sensitive application ID. Meta can echo this value in a status callback. The tracker records the value from local acceptance and matches status events by provider message ID. Correlation conveys no replay protection. [Meta status webhook fields](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/status/)

```sh
laravel whatsapp:delivery:inspect wamid.example --connection support
laravel whatsapp:delivery:prune
laravel whatsapp:delivery:prune --apply
```

`Recipient::send_tracked` returns the accepted response and a `TrackingOutcome`. A database failure after Meta accepts a send returns `TrackingOutcome::Unavailable` alongside the provider message ID. The original `send` method also returns the accepted response in that case.

| Evidence | Outcome |
| --- | --- |
| Invalid typed input or `Error::LocalRateLimited` | Failure before contacting Meta. Local throttle errors include a retry delay. |
| Meta rejection with a structured non-5xx response | Inspect its status, Meta error code, and `retry_after` if present. |
| Timeout, interrupted connection, unparseable success, or HTTP 5xx | The outcome may be ambiguous. Check `Error::is_outcome_unknown()`. |
| Provider accepts the send | The response includes a provider message ID. Wait for status webhooks for delivery evidence. |

Set per-connection send budgets with `ConnectionConfig::rate_limit_per_minute`. The limiter uses Laravel's cache store. Use a shared Redis or database cache with compare-and-swap for a fleet-wide limit. A memory cache limits only one process. A local budget does not reflect Meta's recipient, phone, or account caps. [Laravel rate limiting](https://laravel.com/rust/docs/rate-limiting) · [Meta error codes](https://developers.facebook.com/documentation/business-messaging/whatsapp/support/error-codes)

## Queue sends and notifications

`Recipient::queue` and `queue_with` return a Laravel job ID. `SendQueueOptions` sets the connection, queue, delay, and up to five resubmissions for confirmed local throttles. Local throttle retries use bounded exponential backoff, respect the Laravel retry delay, and add jitter. The worker resolves credentials by connection and checks the expected business phone and account. The job uses one native try. It never schedules a retry after contacting Meta, including for provider rate limits and ambiguous outcomes. A job ID or correlation ID does not deduplicate a repeated send. Treat native failed outbound jobs as potentially ambiguous until you reconcile them.

Jobs encrypt validated outbound messages with Laravel's application key. Use uploaded media IDs or stable provider-supported URLs. Upload files before queuing and keep any URL available to the provider through delivery. Configure `APP_KEY` on all producers and workers. During rotation, preserve old keys in `APP_PREVIOUS_KEYS` until every old job and encrypted inbox payload has left storage.

With `notifications`, implement `Receives<WhatsAppChannel>` and return the notifiable's `WhatsAppId` from `route`. Return a `WhatsAppNotification` from a native `#[via(WhatsAppChannel)]` method. Use Laravel's notification `send` and `fake` for this channel. Laravel Rust 0.2's generic notification queue retries custom channels on ambiguous errors. Queue WhatsApp notifications with `WhatsAppNotification::queue_to` to use the package's one-attempt Laravel job. Use approved templates outside WhatsApp's customer service window and honor the recipient's consent. [Laravel package channels](https://laravel.com/rust/docs/notifications#package-channels) · [WhatsApp Business Messaging Policy](https://business.whatsapp.com/policy)

## Control stored data and observe the system

Inbox payloads can contain message text, sender details, media identifiers, and temporary URLs. Limit access to the database and queue. Enable encryption for queued or durable webhook payloads if operators or other applications can read storage. Laravel propagates application context into queued jobs. Keep credentials and personal data out of queue-propagated context values.

Prune inbox and delivery records regularly according to your retention policy. Inbox payload pruning leaves the deduplication key until its retention expires. In-flight rows are ineligible for pruning. The default 14-day key retention covers Meta's documented retry period of up to seven days. Delivery records store provider IDs, timestamps, numeric failure codes, and explicit local correlation values. [Meta WhatsApp webhook retries](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview#webhook-delivery-failure)

The package emits structured events to the Laravel tracing subscriber under the `whatsapp` target. Application logs can correlate intake and dispatch using Laravel request and job spans. The package avoids message bodies, phone numbers, tokens, and arbitrary provider errors in its own log fields. Use a `metrics` recorder for counters and histograms. Histograms with a `_seconds` suffix report seconds. Metric labels are limited to fixed status and inbox state values. No recorder or collector is required. [Laravel logging](https://laravel.com/rust/docs/logging) · [Laravel tracing](https://laravel.com/rust/docs/tracing) · [Metrics recorder interface](https://docs.rs/metrics/0.24.6/metrics/)


## Reproduce the local intake load test

Run the ignored `measure_webhook_intake` test. It drives the actual signed Laravel route with eight concurrent requests of sixteen events, backed by in-memory SQLite and the Laravel database queue. It checks every acknowledgement and the expected row and job counts across five rounds of new, duplicate, and mixed traffic. It then drains the jobs with a native worker and checks the final state.

```sh
cargo test --locked --features durable-inbox --test reliability -- measure_webhook_intake --ignored --nocapture
```

The run includes HTTP routing within Laravel, SQLite writes, and queue submission. It omits TCP, remote databases, application listeners, and API calls. Use it as a reproducible local workload. It provides no production throughput target.
