#![cfg(all(feature = "queue", feature = "webhooks"))]

use hmac::{Hmac, KeyInit, Mac};
use laravel::Application;
use laravel::axum::extract::Request;
use laravel::config::{Env, Section, database::ConnectionConfig, queue::DatabaseQueue};
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::StatusCode;
use laravel::testing::MakesHttpRequests;
use sha2::Sha256;

use whatsapp_for_laravel_rust::{
    WebhookProcessingMode, WhatsAppConfig, WhatsAppReliabilityConfig, WhatsAppServiceProvider,
};

const SECRET: &str = "sample-queue-webhook-secret";

fn application() -> ApplicationBuilder {
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_ENV", "testing"),
            ("WHATSAPP_WEBHOOK_ENABLED", "true"),
            ("WHATSAPP_APP_SECRET", SECRET),
            ("WHATSAPP_VERIFY_TOKEN", "sample-verify-token"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(|config, _| {
            let mut database = ConnectionConfig::new("sqlite::memory:");
            database.max_connections = 1;
            config.database.default = "queue-test".into();
            config.database.add_connection("queue-test", database);
            config.queue.default = "queue-test".into();
            config
                .queue
                .add_connection("queue-test", DatabaseQueue::new());
            let mut settings =
                WhatsAppReliabilityConfig::default().with_processing(WebhookProcessingMode::Queued);
            settings.application_scope = Some("test-queue".to_owned());
            settings.queue_connection = Some("queue-test".to_owned());
            config.set(settings);
        })
}

#[laravel::test]
async fn queued_route_rejects_dispatch_deferred_by_an_ambient_transaction() {
    let app = application()
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes.post(
                    "/ambient-transaction",
                    async |config: Section<WhatsAppConfig>, request: Request| {
                        db::transaction(async |_tx| {
                            let status =
                                whatsapp_for_laravel_rust::webhooks::receive(config, request).await;
                            Ok::<StatusCode, laravel::Error>(status)
                        })
                        .await
                    },
                );
            });
        })
        .create();
    let body = r#"{"object":"whatsapp_business_account","entry":[{"id":"100","changes":[{"field":"messages","value":{"messages":[{"id":"wamid.ambient","type":"text","from":"16505551234","text":{"body":"hello"}}]}}]}]}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    app.post("/ambient-transaction")
        .header("x-hub-signature-256", signature)
        .body(body)
        .await
        .assert_status(500);
}

#[laravel::test]
async fn queued_route_rejects_a_discard_default_when_laravel_reroutes_test_jobs() {
    let app = application()
        .with_config(|config, _| {
            config.queue.default = "discard".into();
        })
        .create();
    let error = app.boot().await.unwrap_err();
    assert!(error.to_string().contains("testing default"));
}
