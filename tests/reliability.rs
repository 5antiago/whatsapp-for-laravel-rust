#![cfg(feature = "durable-inbox")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use laravel::Application;
use laravel::config::Env;
use laravel::config::database::ConnectionConfig;
use laravel::config::queue::DatabaseQueue;
use laravel::db;
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::sync::Notify;

use whatsapp_for_laravel_rust::events::MessageReceived;
use whatsapp_for_laravel_rust::{
    WebhookProcessingMode, WhatsAppReliabilityConfig, WhatsAppServiceProvider,
};

const APP_SECRET: &str = "fictional-inbox-secret";
const TEXT: &str = "private inbound content";
const PATH: &str = "/meta/callback";

mod queue_tables {
    laravel::queue::tables!();
}

fn application(mode: WebhookProcessingMode) -> ApplicationBuilder {
    with_database(mode, "sqlite::memory:".to_owned())
}

fn with_database(mode: WebhookProcessingMode, url: String) -> ApplicationBuilder {
    let sqlite = url.starts_with("sqlite:");
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_ENV", "testing"),
            ("CACHE_STORE", "memory"),
            ("WHATSAPP_WEBHOOK_ENABLED", "true"),
            ("WHATSAPP_WEBHOOK_PATH", PATH),
            ("WHATSAPP_APP_SECRET", APP_SECRET),
            ("WHATSAPP_VERIFY_TOKEN", "fictional-inbox-verify-token"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            let mut database = ConnectionConfig::new(url.clone());
            database.max_connections = if sqlite { 1 } else { 8 };
            database.idle_timeout = None;
            database.max_lifetime = None;
            config.database.default = "inbox-db".into();
            config.database.add_connection("inbox-db", database);
            config.queue.default = "inbox-jobs".into();
            config
                .queue
                .add_connection("inbox-jobs", DatabaseQueue::new());
            let mut reliability = WhatsAppReliabilityConfig::default().with_processing(mode);
            reliability.application_scope = Some("test-application".into());
            reliability.database_connection = Some("inbox-db".into());
            reliability.queue_connection = Some("inbox-jobs".into());
            reliability.queue_name = "whatsapp-inbound".into();
            config.set(reliability);
        })
}

fn message(id: &str) -> Value {
    json!({
        "id": id,
        "from": "16505551234",
        "timestamp": "1758254144",
        "type": "text",
        "text": {"body": TEXT}
    })
}

fn entry(account: &str, messages: &[Value]) -> Value {
    json!({
        "id": account,
        "changes": [{
            "field": "messages",
            "value": {
                "metadata": {"phone_number_id": "106540352242922"},
                "messages": messages
            }
        }]
    })
}

fn envelope(entries: &[Value]) -> String {
    json!({"object": "whatsapp_business_account", "entry": entries}).to_string()
}

fn signature(body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(APP_SECRET.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn signed_request(app: &Application, body: &str) -> TestResponse {
    app.post(PATH)
        .header("content-type", "application/json")
        .header("x-hub-signature-256", signature(body))
        .body(body.to_owned())
        .await
}

async fn install_queue_tables(app: &Application) {
    app.scope(async || {
        db::transaction(async |tx| queue_tables::migrate(tx).await)
            .await
            .unwrap();
    })
    .await;
}

async fn count(app: &Application, sql: &'static str) -> i64 {
    app.scope(async || {
        db::default_connection()
            .unwrap()
            .query(sql)
            .scalar()
            .await
            .unwrap()
            .unwrap()
    })
    .await
}

async fn work(app: &Application) {
    tokio::time::timeout(
        Duration::from_secs(15),
        app.command("queue:work inbox-jobs --queue=whatsapp-inbound --stop-when-empty"),
    )
    .await
    .expect("Laravel worker should drain the test queue")
    .assert_successful();
}

#[laravel::test]
async fn durable_ingress_accepts_new_events_in_a_concurrent_replay() {
    let app = application(WebhookProcessingMode::Durable).create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;

    let body = envelope(&[entry("100", &[message("wamid.first")])]);
    app.post(PATH)
        .header("x-hub-signature-256", signature(&body))
        .body(body.replace(TEXT, "different signed bytes"))
        .await
        .assert_status(401);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await, 0);

    signed_request(&app, &body).await.assert_ok();
    let mut multiple_changes = entry("100", &[message("wamid.first"), message("wamid.new")]);
    multiple_changes["changes"][0]["value"]["statuses"] = json!([
        {"id": "wamid.out", "status": "sent", "timestamp": "1758254148"},
        {"id": "wamid.out", "status": "delivered", "timestamp": "1758254148"}
    ]);
    multiple_changes["changes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"field": "future_account_update", "value": {"future": true}}));
    let mixed = envelope(&[multiple_changes, entry("200", &[message("wamid.first")])]);
    let (first, second) = tokio::join!(signed_request(&app, &mixed), signed_request(&app, &mixed));
    first.assert_ok();
    second.assert_ok();

    assert_eq!(count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await, 6);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM jobs WHERE queue = 'whatsapp-inbound'"
        )
        .await,
        6
    );
}

#[laravel::test]
async fn durable_ingress_does_not_acknowledge_when_the_inbox_is_unavailable() {
    let app = application(WebhookProcessingMode::Durable).create();
    install_queue_tables(&app).await;
    let body = envelope(&[entry("100", &[message("wamid.unstored")])]);

    signed_request(&app, &body).await.assert_status(500);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);

    app.command("migrate --force").await.assert_successful();
    signed_request(&app, &body).await.assert_ok();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await, 1);
}

#[laravel::test]
async fn native_worker_recovers_a_committed_webhook_after_queue_failure() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let events_seen = Arc::clone(&received);
    let app = application(WebhookProcessingMode::Durable)
        .with_events(move |events, _| {
            events.listen(move |event: Event<MessageReceived>| {
                let events_seen = Arc::clone(&events_seen);
                async move {
                    events_seen.lock().unwrap().push(event.idempotency_key());
                }
            });
        })
        .create();
    app.command("migrate --force").await.assert_successful();

    let body = envelope(&[entry("100", &[message("wamid.recover")])]);
    signed_request(&app, &body).await.assert_ok();
    signed_request(&app, &body).await.assert_ok();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await, 1);
    assert!(received.lock().unwrap().is_empty());

    install_queue_tables(&app).await;
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 1.");
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 0.");

    let payload: String = app
        .scope(async || {
            db::default_connection()
                .unwrap()
                .query("SELECT payload FROM jobs")
                .scalar()
                .await
                .unwrap()
                .unwrap()
        })
        .await;
    assert!(!payload.contains(TEXT));
    assert!(!payload.contains(APP_SECRET));

    work(&app).await;
    let keys = received.lock().unwrap().clone();
    assert_eq!(keys.len(), 1);
    assert!(keys[0].starts_with("v1:"));
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);
    app.command("whatsapp:inbox:stats")
        .await
        .assert_successful()
        .assert_output_contains("processed count=1");

    signed_request(&app, &body).await.assert_ok();
    work(&app).await;
    assert_eq!(*received.lock().unwrap(), keys);

    app.scope(async || {
        db::default_connection()
            .unwrap()
            .query("UPDATE whatsapp_inbox SET terminal_at = unixepoch('now', '-8 days')")
            .update()
            .await
            .unwrap();
    })
    .await;
    app.command("whatsapp:inbox:prune")
        .await
        .assert_successful()
        .assert_output_contains("Dry run");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE payload IS NOT NULL"
        )
        .await,
        1
    );
    app.command("whatsapp:inbox:prune --force")
        .await
        .assert_successful();
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE payload IS NULL"
        )
        .await,
        1
    );

    signed_request(&app, &body).await.assert_ok();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);
}

#[laravel::test]
async fn queued_ingress_waits_for_native_queue_acceptance() {
    let app = application(WebhookProcessingMode::Queued).create();
    let body = envelope(&[entry("100", &[message("wamid.queued")])]);

    signed_request(&app, &body).await.assert_status(500);

    install_queue_tables(&app).await;
    signed_request(&app, &body).await.assert_ok();
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM jobs WHERE queue = 'whatsapp-inbound'"
        )
        .await,
        1
    );
    work(&app).await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);
}

#[laravel::test]
async fn a_recovered_worker_completion_survives_a_stale_worker_failure() {
    let calls = Arc::new(AtomicUsize::new(0));
    let claimed = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let app = application(WebhookProcessingMode::Durable)
        .with_events({
            let calls = Arc::clone(&calls);
            let claimed = Arc::clone(&claimed);
            let resume = Arc::clone(&resume);
            move |events, _| {
                events.listen(move |_: Event<MessageReceived>| {
                    let calls = Arc::clone(&calls);
                    let claimed = Arc::clone(&claimed);
                    let resume = Arc::clone(&resume);
                    async move {
                        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                            claimed.notify_one();
                            resume.notified().await;
                            return Err(laravel::abort_with(500, "private listener error"));
                        }
                        Ok(())
                    }
                });
            }
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;
    let body = envelope(&[entry("100", &[message("wamid.abandoned")])]);
    signed_request(&app, &body).await.assert_ok();

    tokio::join!(work(&app), async {
        tokio::time::timeout(Duration::from_secs(5), claimed.notified())
            .await
            .expect("first worker should enter the listener");

        app.scope(async || {
            let expired = db::default_connection()
                .unwrap()
                .query("UPDATE whatsapp_inbox SET ready_at = 0, dispatch_at = 0 WHERE state = 'processing'")
                .update()
                .await
                .unwrap();
            assert_eq!(expired, 1);
        })
        .await;
        app.command("whatsapp:inbox:recover")
            .await
            .assert_successful()
            .assert_output_contains("Submitted 1.");
        work(&app).await;
        resume.notify_one();
    });

    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'processed' AND attempts = 2"
        )
        .await,
        1
    );
}

#[laravel::test]
async fn terminal_failures_are_redacted_and_require_explicit_retry() {
    let calls = Arc::new(AtomicUsize::new(0));
    let attempts = Arc::clone(&calls);
    let app = application(WebhookProcessingMode::Durable)
        .with_config(|config, _| {
            config
                .section_mut::<WhatsAppReliabilityConfig>()
                .max_attempts = 1;
        })
        .with_events(move |events, _| {
            events.listen(move |_: Event<MessageReceived>| {
                let attempts = Arc::clone(&attempts);
                async move {
                    if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Err(laravel::abort_with(500, TEXT));
                    }
                    Ok(())
                }
            });
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;

    let body = envelope(&[entry("100", &[message("wamid.failed")])]);
    signed_request(&app, &body).await.assert_ok();
    work(&app).await;
    app.command("whatsapp:inbox:failed")
        .await
        .assert_successful()
        .assert_output_contains("code=dispatch_failed")
        .assert_output_missing(TEXT)
        .assert_output_missing(APP_SECRET);
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 0.");

    let id = count(&app, "SELECT id FROM whatsapp_inbox WHERE state = 'failed'").await;
    app.command(&format!("whatsapp:inbox:retry {id}"))
        .await
        .assert_failed();
    app.command(&format!("whatsapp:inbox:retry {id} --force"))
        .await
        .assert_successful();
    work(&app).await;

    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        count(
            &app,
            "SELECT id FROM whatsapp_inbox WHERE state = 'processed'"
        )
        .await,
        id
    );
}

#[laravel::test]
#[ignore = "requires WHATSAPP_TEST_POSTGRES_URL pointing to a disposable empty database"]
async fn postgres_migrates_recovers_and_processes_a_concurrent_replay() {
    let url = std::env::var("WHATSAPP_TEST_POSTGRES_URL").expect("PostgreSQL integration test URL");
    let seen = Arc::new(AtomicUsize::new(0));
    let app = with_database(WebhookProcessingMode::Durable, url)
        .with_events({
            let seen = Arc::clone(&seen);
            move |events, _| {
                events.listen(move |_event: Event<MessageReceived>| {
                    let seen = Arc::clone(&seen);
                    async move {
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    let body = envelope(&[entry(
        "100",
        &[message("wamid.postgres-1"), message("wamid.postgres-2")],
    )]);
    let (first, second) = tokio::join!(signed_request(&app, &body), signed_request(&app, &body));
    first.assert_ok();
    second.assert_ok();
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'pending'"
        )
        .await,
        2
    );
    assert_eq!(seen.load(Ordering::Relaxed), 0);
    install_queue_tables(&app).await;
    app.command("whatsapp:doctor --probe-queue")
        .await
        .assert_successful()
        .assert_output_contains("Queue reachable");
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 2.");
    work(&app).await;
    assert_eq!(seen.load(Ordering::Relaxed), 2);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'processed'"
        )
        .await,
        2
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);
}

#[laravel::test]
async fn optionally_encrypts_inbox_payloads_and_decrypts_them_in_the_worker() {
    let seen = Arc::new(AtomicUsize::new(0));
    let app = application(WebhookProcessingMode::Durable)
        .with_config(|config, _| {
            config.app.key = Some(laravel::crypt::Encrypter::generate_key(
                laravel::crypt::Cipher::Aes256Gcm,
            ));
            config
                .section_mut::<WhatsAppReliabilityConfig>()
                .encrypt_webhook_payloads = true;
        })
        .with_events({
            let seen = Arc::clone(&seen);
            move |events, _| {
                events.listen(move |event: Event<MessageReceived>| {
                    let seen = Arc::clone(&seen);
                    async move {
                        assert_eq!(event.message.text(), TEXT);
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;
    let body = envelope(&[entry("100", &[message("wamid.encrypted")])]);
    signed_request(&app, &body).await.assert_ok();
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE payload LIKE 'encrypted:v1:%'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE payload LIKE '%private inbound content%'"
        )
        .await,
        0
    );
    work(&app).await;
    assert_eq!(seen.load(Ordering::Relaxed), 1);
}

#[laravel::test]
#[ignore = "local load test with verified database and queue effects"]
async fn measure_webhook_intake() {
    use std::time::Instant;
    const CONCURRENCY: usize = 8;
    const BATCH: usize = 16;
    const ROUNDS: usize = 5;
    let app = application(WebhookProcessingMode::Durable).create();
    app.command("migrate").await.assert_successful();
    install_queue_tables(&app).await;
    let mut stored = 0_i64;
    for round in 0..ROUNDS {
        for workload in ["unique", "duplicate", "mixed"] {
            let requests: Vec<_> = (0..CONCURRENCY)
                .map(|request| {
                    let messages: Vec<_> = (0..BATCH)
                        .map(|event| {
                            let kind = if workload == "mixed" && event % 2 == 0 {
                                "mixed"
                            } else {
                                "unique"
                            };
                            message(&format!("wamid.load-{round}-{kind}-{request}-{event}"))
                        })
                        .collect();
                    let body = envelope(&[entry("100", &messages)]);
                    (signature(&body), body)
                })
                .collect();
            let app_ref = &app;
            let started = Instant::now();
            let latencies =
                laravel::task::map(requests, CONCURRENCY, move |(signature, body)| async move {
                    let request_at = Instant::now();
                    let response = app_ref
                        .post(PATH)
                        .header("x-hub-signature-256", signature)
                        .body(body)
                        .await;
                    response.assert_ok();
                    Ok::<_, std::convert::Infallible>(request_at.elapsed().as_secs_f64() * 1000.0)
                })
                .await
                .unwrap();
            let seconds = started.elapsed().as_secs_f64();
            let mut latencies = latencies;
            latencies.sort_unstable_by(f64::total_cmp);
            stored += match workload {
                "unique" => (CONCURRENCY * BATCH) as i64,
                "mixed" => (CONCURRENCY * BATCH / 2) as i64,
                _ => 0,
            };
            assert_eq!(
                count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await,
                stored
            );
            assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, stored);
            println!(
                "round={round} workload={workload} requests={CONCURRENCY} events_per_request={BATCH} elapsed_s={seconds:.6} p50_ms={:.3} max_ms={:.3} events_per_s={:.0} persisted_total={stored}",
                latencies[CONCURRENCY / 2 - 1],
                latencies[CONCURRENCY - 1],
                (CONCURRENCY * BATCH) as f64 / seconds,
            );
        }
    }
    let started = Instant::now();
    work(&app).await;
    let seconds = started.elapsed().as_secs_f64();
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'processed'"
        )
        .await,
        stored
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM jobs").await, 0);
    println!(
        "processed={stored} elapsed_s={seconds:.6} events_per_s={:.0}",
        stored as f64 / seconds
    );
}

#[laravel::test]
async fn listener_failure_stays_scheduled_until_the_persisted_retry_is_due() {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = application(WebhookProcessingMode::Durable)
        .with_events({
            let calls = Arc::clone(&calls);
            move |events, _| {
                events.listen(move |_event: Event<MessageReceived>| {
                    let calls = Arc::clone(&calls);
                    async move {
                        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                            return Err(laravel::abort_with(500, "test listener failure"));
                        }
                        Ok(())
                    }
                });
            }
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;
    let body = envelope(&[entry("100", &[message("wamid.retry")])]);
    signed_request(&app, &body).await.assert_ok();
    work(&app).await;
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'retry' AND attempts = 1"
        )
        .await,
        1
    );
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 0.");
    app.scope(async || {
        db::default_connection()
            .unwrap()
            .query("UPDATE whatsapp_inbox SET ready_at = 0, dispatch_at = 0 WHERE state = 'retry'")
            .update()
            .await
            .unwrap()
    })
    .await;
    app.command("whatsapp:inbox:recover")
        .await
        .assert_successful()
        .assert_output_contains("Submitted 1.");
    work(&app).await;
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM whatsapp_inbox WHERE state = 'processed' AND attempts = 2"
        )
        .await,
        1
    );
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[laravel::test]
async fn template_changes_are_scoped_by_waba_and_trigger_time_in_the_inbox() {
    use whatsapp_for_laravel_rust::events::TemplateStatusUpdated;
    let seen = Arc::new(AtomicUsize::new(0));
    let received = Arc::clone(&seen);
    let app = application(WebhookProcessingMode::Durable)
        .with_events(move |events, _| {
            events.listen(move |event: Event<TemplateStatusUpdated>| {
                let received = Arc::clone(&received);
                async move {
                    assert_eq!(event.status, "APPROVED");
                    received.fetch_add(1, Ordering::Relaxed);
                }
            });
        })
        .create();
    app.command("migrate --force").await.assert_successful();
    install_queue_tables(&app).await;
    let change = |account: &str, time: u64| {
        json!({"id":account,"time":time,"changes":[
            {"field":"message_template_status_update","value":{"message_template_id":123,"event":"APPROVED"}}
        ]})
    };
    let body = envelope(&[change("100", 1), change("200", 1), change("100", 2)]);
    signed_request(&app, &body).await.assert_ok();
    signed_request(&app, &body).await.assert_ok();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM whatsapp_inbox").await, 3);
    work(&app).await;
    assert_eq!(seen.load(Ordering::Relaxed), 3);
}
