#![cfg(feature = "webhooks")]

use std::sync::{Arc, Mutex};

use hmac::{Hmac, KeyInit, Mac};
use laravel::Application;
use laravel::config::Env;
use laravel::event::Event;
use laravel::http::client;
use laravel::testing::{MakesHttpRequests, TestResponse};
use sha2::Sha256;

use whatsapp_for_laravel_rust::events::{
    MessageDelivered, MessageFailed, MessageRead, MessageReceived, MessageSent,
    UnknownMessageReceived, UnknownWebhookReceived,
};
use whatsapp_for_laravel_rust::webhooks::{MAX_BODY_BYTES, VerifiedWebhook, WebhookEvent};
use whatsapp_for_laravel_rust::{
    ConnectionConfig, Error, Message, WhatsAppClient, WhatsAppServiceProvider,
};

const BODY: &str = include_str!("fixtures/webhook.json");
const APP_SECRET: &str = "fictional-webhook-app-secret";
const VERIFY_TOKEN: &str = "fictional-webhook-verify+token";
const PATH: &str = "/meta/callback";

fn webhook_env() -> Env {
    Env::from_iter([
        ("WHATSAPP_WEBHOOK_ENABLED", "true"),
        ("WHATSAPP_WEBHOOK_PATH", PATH),
        ("WHATSAPP_APP_SECRET", APP_SECRET),
        ("WHATSAPP_VERIFY_TOKEN", VERIFY_TOKEN),
    ])
}

fn signatures(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(APP_SECRET.as_bytes()).unwrap();
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn post(
    app: &Application,
    body: impl Into<laravel::axum::body::Bytes>,
    signature: &str,
) -> TestResponse {
    app.post(PATH)
        .header("x-hub-signature-256", signature)
        .header("content-type", "application/json")
        .body(body)
        .await
}

fn webhook_app(env: Env) -> Application {
    Application::configure()
        .replace_env(env)
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .create()
}

#[laravel::test]
async fn webhook_only_boot_challenge_and_route_validation() {
    let app = webhook_app(webhook_env());
    app.boot().await.unwrap();
    let config = app
        .config()
        .section::<whatsapp_for_laravel_rust::WhatsAppConfig>();
    assert!(!format!("{config:?}").contains(APP_SECRET));
    assert!(!format!("{config:?}").contains(VERIFY_TOKEN));
    let verified = app.get(format!(
        "{PATH}?hub.mode=subscribe&hub.verify_token=fictional-webhook-verify%2Btoken&hub.challenge=0042"
    )).await;
    assert_eq!(verified.assert_ok().text(), "0042");
    app.get(format!(
        "{PATH}?hub.mode=subscribe&hub.verify_token=wrong&hub.challenge=42"
    ))
    .await
    .assert_status(403);
    app.get(format!(
        "{PATH}?hub.mode=wrong&hub.verify_token=fictional-webhook-verify%2Btoken&hub.challenge=42"
    ))
    .await
    .assert_status(403);
    app.get(format!("{PATH}?hub.mode=subscribe&hub.challenge=42"))
        .await
        .assert_status(400);
    app.get("/webhooks/whatsapp").await.assert_status(404);

    let bad = webhook_app(Env::from_iter([
        ("WHATSAPP_WEBHOOK_ENABLED", "true"),
        ("WHATSAPP_APP_SECRET", APP_SECRET),
        ("WHATSAPP_VERIFY_TOKEN", VERIFY_TOKEN),
        ("WHATSAPP_WEBHOOK_PATH", "/{bad}"),
    ]));
    assert!(format!("{:?}", bad.boot().await.unwrap_err()).contains("WHATSAPP_WEBHOOK_PATH"));

    let bad = webhook_app(Env::from_iter([
        ("WHATSAPP_WEBHOOK_ENABLED", "true"),
        ("WHATSAPP_VERIFY_TOKEN", VERIFY_TOKEN),
    ]));
    assert!(format!("{:?}", bad.boot().await.unwrap_err()).contains("WHATSAPP_APP_SECRET"));
}

#[laravel::test]
async fn invalid_signatures_and_oversize_payloads_never_reach_decoding() {
    let app = webhook_app(webhook_env());
    let signature = signatures(BODY.as_bytes());
    app.post(PATH).body("{").await.assert_status(401);
    post(&app, "{", "sha256=garbage").await.assert_status(401);
    post(&app, BODY.replace("Hello", "Changed"), &signature)
        .await
        .assert_status(401);
    post(&app, "{", &signature).await.assert_status(401);
    post(&app, "{", &signatures(b"{")).await.assert_status(400);

    let oversized = vec![b' '; MAX_BODY_BYTES + 1];
    let signature = signatures(&oversized);
    assert!(matches!(
        VerifiedWebhook::from_signed_body(APP_SECRET, &signature, &oversized),
        Err(Error::WebhookBodyTooLarge)
    ));
    post(&app, oversized, &signature).await.assert_status(413);
    assert!(matches!(
        VerifiedWebhook::from_signed_body("", &signatures(BODY.as_bytes()), BODY.as_bytes()),
        Err(Error::InvalidSignature)
    ));
}

#[laravel::test]
async fn signed_batch_dispatches_known_and_unknown_events_to_native_listeners() {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let record = Arc::clone(&seen);
    let app = Application::configure()
        .replace_env(webhook_env())
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_events(move |events, _| {
            macro_rules! record {
                ($event:ty, $callback:expr) => {{
                    let record = record.clone();
                    events.listen(move |event: Event<$event>| {
                        let record = record.clone();
                        async move {
                            record.lock().unwrap().push($callback(&event));
                        }
                    });
                }};
            }
            record!(MessageReceived, |event: &MessageReceived| {
                if event.message.id.as_str() == "wamid.first" {
                    assert_eq!(
                        event
                            .message
                            .context
                            .as_ref()
                            .unwrap()
                            .id
                            .as_ref()
                            .unwrap()
                            .as_str(),
                        "wamid.previous"
                    );
                    assert_eq!(
                        event.contacts[0].profile.as_ref().unwrap().name.as_deref(),
                        Some("Pablo M.")
                    );
                    assert_eq!(
                        event
                            .metadata
                            .business_account_id
                            .as_ref()
                            .unwrap()
                            .as_str(),
                        "102290129340398"
                    );
                }
                format!("text={}", event.message.text())
            });
            record!(UnknownMessageReceived, |event: &UnknownMessageReceived| {
                format!("unknown-message={}", event.message_type.as_deref().unwrap())
            });
            record!(MessageSent, |event: &MessageSent| format!(
                "sent={}",
                event.status.id.as_str()
            ));
            record!(MessageDelivered, |event: &MessageDelivered| {
                format!(
                    "delivered={}",
                    event.status.recipient_user_id.as_ref().unwrap().as_str()
                )
            });
            record!(MessageRead, |event: &MessageRead| format!(
                "read={}",
                event.status.timestamp
            ));
            record!(MessageFailed, |event: &MessageFailed| format!(
                "failed={}",
                event.status.errors[0].code
            ));
            record!(UnknownWebhookReceived, |event: &UnknownWebhookReceived| {
                format!("unknown-webhook={}", event.field.as_deref().unwrap())
            });
        })
        .create();

    let signature = signatures(BODY.as_bytes());
    post(&app, BODY.replace("Hola", "changed"), &signature)
        .await
        .assert_status(401);
    assert!(seen.lock().unwrap().is_empty());
    post(&app, BODY, &signature).await.assert_ok();
    assert_eq!(
        &*seen.lock().unwrap(),
        &[
            "text=  Hello!  ",
            "unknown-message=future_format",
            "unknown-message=text",
            "text=Hola",
            "sent=wamid.out",
            "delivered=US.Test1",
            "read=1758254150",
            "failed=131026",
            "unknown-webhook=messages",
            "unknown-webhook=future_account_update",
            "text=Hello again"
        ]
    );
}

#[laravel::test]
async fn listener_failure_returns_500_and_stops_the_batch() {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let record = Arc::clone(&seen);
    let app = Application::configure()
        .replace_env(webhook_env())
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_events(move |events, _| {
            events.listen(move |event: Event<MessageReceived>| {
                let record = record.clone();
                async move {
                    record
                        .lock()
                        .unwrap()
                        .push(event.message.id.as_str().to_owned());
                    if event.message.id.as_str() == "wamid.scoped" {
                        return Err(laravel::abort_with(422, "sensitive listener details"));
                    }
                    Ok(())
                }
            });
        })
        .create();
    let response = post(&app, BODY, &signatures(BODY.as_bytes())).await;
    response.assert_status(500);
    assert!(!response.text().contains("sensitive listener details"));
    assert_eq!(&*seen.lock().unwrap(), &["wamid.first", "wamid.scoped"]);
}

#[laravel::test]
async fn signed_decode_preserves_unknown_data_and_replies_on_the_correct_number() {
    let app = webhook_app(webhook_env());
    let events: Vec<_> = VerifiedWebhook::from_signed_body(
        APP_SECRET,
        &signatures(BODY.as_bytes()),
        BODY.as_bytes(),
    )
    .unwrap()
    .into_events()
    .collect();
    let WebhookEvent::UnknownMessage(event) = &events[1] else {
        panic!("expected unknown message");
    };
    assert_eq!(event.raw["future_format"]["sample"][1], "beta");
    let WebhookEvent::UnknownWebhook(event) = &events[9] else {
        panic!("expected unknown change");
    };
    assert_eq!(event.raw["value"]["hello"], "world");
    let WebhookEvent::Received(message) = &events[3] else {
        panic!("expected scoped sender");
    };

    app.scope(async || {
        let http = client::fake()
            .with(
                "https://graph.facebook.com/v27.0/106540352242922/messages",
                serde_json::json!({"messages":[{"id":"wamid.reply"}]}),
            )
            .prevent_stray_requests();
        let wrong =
            WhatsAppClient::new(ConnectionConfig::new("fake-token", "999", "v27.0")).unwrap();
        assert!(matches!(
            message.reply(&wrong),
            Err(Error::WrongPhoneNumber)
        ));
        http.assert_nothing_sent();
        let right = WhatsAppClient::new(ConnectionConfig::new(
            "fake-token",
            "106540352242922",
            "v27.0",
        ))
        .unwrap();
        message
            .reply(&right)
            .unwrap()
            .send(Message::text("reply"))
            .await
            .unwrap();
        let sent = http.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].data()["recipient"], "AR.Test2");
        assert_eq!(sent[0].data()["context"]["message_id"], "wamid.scoped");
    })
    .await;
}
