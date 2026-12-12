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
        let wrong_account = WhatsAppClient::new(
            ConnectionConfig::new("fake-token", "106540352242922", "v27.0")
                .business_account_id("999"),
        )
        .unwrap();
        assert!(matches!(
            message.reply(&wrong_account),
            Err(Error::WrongBusinessAccount)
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

#[test]
fn signed_rich_batch_exposes_typed_content_and_preserves_unknown_data() {
    use whatsapp_for_laravel_rust::events::{IncomingContent, InteractiveReply};

    let bytes = include_bytes!("fixtures/rich-webhook.json");
    let events: Vec<_> = VerifiedWebhook::from_signed_body(APP_SECRET, &signatures(bytes), bytes)
        .unwrap()
        .into_events()
        .collect();

    let received = |index: usize| {
        let WebhookEvent::Received(event) = &events[index] else {
            panic!("expected an incoming message at index {index}");
        };
        &event.message
    };

    assert_eq!(events.len(), 17);
    assert_eq!(received(0).sender().unwrap().as_str(), "16505551234");
    assert_eq!(received(0).timestamp, "1714510003");
    assert_eq!(received(0).text(), "");
    assert_eq!(received(0).as_text(), None);
    assert_eq!(received(0).forwarding().forwarded, Some(true));
    assert_eq!(received(0).forwarding().frequently_forwarded, Some(true));
    assert_eq!(received(0).raw()["image"]["future_field"], true);
    let image = received(0).image().unwrap();
    assert_eq!(image.media.id.as_str(), "2754859441498128");
    assert_eq!(
        image.media.id.owner_phone_number_id().unwrap().as_str(),
        "106540352242922"
    );
    assert_eq!(image.media.mime_type.as_deref(), Some("image/jpeg"));
    assert!(image.media.sha256.is_some());
    assert_eq!(image.caption.as_deref(), Some("Package label"));
    assert_eq!(
        received(1).video().unwrap().caption.as_deref(),
        Some("Delivery instructions")
    );
    let audio = received(2).audio().unwrap();
    assert_eq!(audio.media.id.as_str(), "2754859441498130");
    assert_eq!(audio.voice, Some(true));
    let document = received(3).document().unwrap();
    assert_eq!(document.filename.as_deref(), Some("receipt.pdf"));
    assert_eq!(document.caption.as_deref(), Some("Receipt"));
    assert_eq!(received(4).sticker().unwrap().animated, Some(true));
    let location = received(5).location().unwrap();
    assert_eq!(
        (location.latitude, location.longitude),
        (-31.5375, -68.5364)
    );
    assert_eq!(location.address.as_deref(), Some("San Juan, Argentina"));
    assert_eq!(location.url.as_deref(), Some("https://example.com/office"));
    let WebhookEvent::Received(contact_event) = &events[6] else {
        panic!("expected contact sharing");
    };
    assert_eq!(
        contact_event.contacts[0].wa_id.as_ref().unwrap().as_str(),
        "16505551234"
    );
    let cards = contact_event.message.contacts().unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].name.formatted_name, "Alex Example");
    assert_eq!(cards[0].birthday.as_deref(), Some("1990-02-03"));
    assert!(cards[1].name.formatted_name.is_empty());
    assert_eq!(
        cards[1].phones[0].wa_id.as_ref().unwrap().as_str(),
        "5492641234568"
    );
    let reaction = received(7).reaction().unwrap();
    assert_eq!(received(7).id.as_str(), "wamid.rich-reaction");
    assert_eq!(reaction.message_id.as_str(), "wamid.target");
    assert_eq!(reaction.emoji.as_deref(), Some("👍🏽"));
    assert_eq!(received(8).reaction().unwrap().emoji, None);
    let Some(InteractiveReply::Button(selection)) = received(9).interactive_reply() else {
        panic!("expected button selection");
    };
    assert_eq!(selection.id, "orders");
    assert_eq!(selection.title, "My orders");
    assert_eq!(
        received(9).original_message_id().unwrap().as_str(),
        "wamid.menu"
    );
    let Some(InteractiveReply::List(selection)) = received(10).interactive_reply() else {
        panic!("expected list selection");
    };
    assert_eq!(selection.id, "express");
    assert_eq!(selection.description.as_deref(), Some("Next business day"));
    assert_eq!(
        received(10).original_message_id().unwrap().as_str(),
        "wamid.catalog"
    );
    assert!(received(11).interactive_reply().is_none());
    let quick_reply = received(11).template_quick_reply().unwrap();
    assert_eq!(quick_reply.payload, "confirm_order");
    assert_eq!(quick_reply.text, "Confirm");
    assert_eq!(
        received(11).original_message_id().unwrap().as_str(),
        "wamid.template"
    );
    for (index, message_type) in [(12, "interactive"), (13, "document"), (14, "image")] {
        let WebhookEvent::UnknownMessage(event) = &events[index] else {
            panic!("expected unknown message at index {index}");
        };
        assert_eq!(event.message_type.as_deref(), Some(message_type));
        if index == 12 {
            assert_eq!(event.raw["interactive"]["future_reply"]["value"], 42);
        }
    }
    assert!(matches!(received(15).content(), IncomingContent::Text(body) if body == "Hello again"));
    assert!(
        matches!(&events[16], WebhookEvent::Read(event) if event.status.id.as_str() == "wamid.target")
    );
}

#[test]
fn list_selection_can_omit_description_and_v01_text_deserialization_still_works() {
    use whatsapp_for_laravel_rust::events::{IncomingMessage, InteractiveReply};

    let list: IncomingMessage = serde_json::from_value(serde_json::json!({
        "id": "wamid.selection",
        "timestamp": "1714510013",
        "from": "16505551234",
        "type": "interactive",
        "interactive": { "type": "list_reply", "list_reply": { "id": "standard", "title": "Standard" } },
    }))
    .unwrap();
    let Some(InteractiveReply::List(selection)) = list.interactive_reply() else {
        panic!("expected list selection");
    };
    assert_eq!(selection.description, None);
    assert!(list.original_message_id().is_none());

    let old_text: IncomingMessage = serde_json::from_value(serde_json::json!({
        "id": "wamid.v01",
        "timestamp": "1714510013",
        "from_user_id": "AR.Sender",
        "text": { "body": " " },
    }))
    .unwrap();
    assert_eq!(old_text.text(), " ");
    assert_eq!(old_text.as_text(), Some(" "));
    assert_eq!(old_text.sender().unwrap().as_str(), "AR.Sender");
}

#[laravel::test]
async fn supported_rich_content_dispatches_once_to_the_existing_message_listener() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    let app = Application::configure()
        .replace_env(webhook_env())
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_events(move |events, _| {
            let recorded = Arc::clone(&recorded);
            events.listen(move |event: Event<MessageReceived>| {
                let recorded = Arc::clone(&recorded);
                async move {
                    recorded.lock().unwrap().push(event.message.id.clone());
                }
            });
        })
        .create();

    let body = include_str!("fixtures/rich-webhook.json");
    let signature = signatures(body.as_bytes());
    post(&app, body.replace("Package label", "Changed"), &signature)
        .await
        .assert_status(401);
    assert!(seen.lock().unwrap().is_empty());
    post(&app, body, &signature).await.assert_ok();
    let ids = seen.lock().unwrap();
    let received: Vec<_> = ids.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        received,
        [
            "wamid.rich-image",
            "wamid.rich-video",
            "wamid.rich-audio",
            "wamid.rich-document",
            "wamid.rich-sticker",
            "wamid.rich-location",
            "wamid.rich-contacts",
            "wamid.rich-reaction",
            "wamid.rich-removal",
            "wamid.rich-button",
            "wamid.rich-list",
            "wamid.rich-quick-reply",
            "wamid.rich-text",
        ],
    );
}

#[laravel::test]
async fn rich_event_resolves_the_originating_phone_and_checks_the_business_account() {
    use whatsapp_for_laravel_rust::{
        BusinessAccountId, PhoneNumberId, WhatsAppConnectionsConfig, whatsapp_connections,
    };

    let connections = WhatsAppConnectionsConfig::new()
        .with_connection(
            "sales",
            ConnectionConfig::new("sales-token", "12345", "v27.0"),
        )
        .with_connection(
            "support",
            ConnectionConfig::new("support-token", "106540352242922", "v27.0")
                .business_account_id("102290129340398"),
        )
        .with_default("sales");
    let app = Application::configure()
        .replace_env(webhook_env())
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            config.set(connections.clone());
        })
        .create();

    let bytes = include_bytes!("fixtures/rich-webhook.json");
    let mut events = VerifiedWebhook::from_signed_body(APP_SECRET, &signatures(bytes), bytes)
        .unwrap()
        .into_events();
    let Some(WebhookEvent::Received(mut event)) = events.next() else {
        panic!("expected rich message");
    };

    app.scope(async move || {
        let connections = whatsapp_connections().await.unwrap();
        let client = event.connection(&connections).unwrap();
        assert_eq!(client.connection_name(), Some("support"));
        event.metadata.business_account_id = Some(BusinessAccountId::new("999").unwrap());
        assert!(matches!(
            event.connection(&connections),
            Err(Error::WrongBusinessAccount)
        ));
        event.metadata.business_account_id = None;
        assert!(matches!(
            event.connection(&connections),
            Err(Error::WrongBusinessAccount)
        ));
        event.metadata.phone_number_id = Some(PhoneNumberId::new("67890").unwrap());
        assert!(matches!(
            event.connection(&connections),
            Err(Error::UnknownPhoneNumber)
        ));
        event.metadata.phone_number_id = None;
        assert!(matches!(
            event.connection(&connections),
            Err(Error::WrongPhoneNumber)
        ));
    })
    .await;
}

fn business_changes(body: &str) -> Vec<WebhookEvent> {
    let bytes = body.as_bytes();
    VerifiedWebhook::from_signed_body(APP_SECRET, &signatures(bytes), bytes)
        .unwrap()
        .into_events()
        .collect()
}

#[test]
fn customers_submit_exact_order_amounts_and_typed_flow_responses() {
    let body = r#"{"object":"whatsapp_business_account","entry":[{"id":"100","changes":[
      {"field":"messages","value":{"messages":[
        {"type":"order","from":"16505551234","timestamp":"1","id":"wamid.o","order":{
          "catalog_id":"543","text":"two please","product_items":[{"product_retailer_id":"SKU-1",
          "quantity":2,"item_price":12345678901234567890.123450,"currency":"ARS"}]}},
        {"type":"interactive","from":"16505551234","timestamp":"2","id":"wamid.f","context":{"id":"wamid.parent"},
          "interactive":{"type":"nfm_reply","nfm_reply":{"name":"flow","body":"Sent",
            "response_json":"{\"flow_token\":\"private\",\"rating\":4}"}}},
        {"type":"text","from":"16505551234","timestamp":"3","id":"wamid.q","text":{"body":"Stock?"},
          "context":{"referred_product":{"catalog_id":"543","product_retailer_id":"SKU-1"}}},
        {"type":"text","from":"16505551234","timestamp":"4","id":"wamid.x","text":{"body":"Other"},
          "context":{"referred_product":{"future":true}}}
      ]}}
    ]}]}"#;
    let events = business_changes(body);
    let [
        WebhookEvent::Received(order),
        WebhookEvent::Received(flow),
        WebhookEvent::Received(question),
        WebhookEvent::Received(other),
    ] = &events[..]
    else {
        panic!("expected four customer messages")
    };
    let order = order.message.order().unwrap();
    assert_eq!(order.catalog_id.as_str(), "543");
    assert_eq!(order.text.as_deref(), Some("two please"));
    let line = &order.product_items[0];
    assert_eq!(line.quantity, 2);
    assert_eq!(line.currency, "ARS");
    assert_eq!(line.item_price.to_string(), "12345678901234567890.123450");
    assert_eq!(line.product_retailer_id.as_str(), "SKU-1");
    assert_eq!(
        question
            .message
            .referred_product()
            .unwrap()
            .product_retailer_id
            .as_str(),
        "SKU-1"
    );
    assert!(other.message.referred_product().is_none());
    assert_eq!(
        other.message.raw()["context"]["referred_product"]["future"],
        true
    );
    assert_eq!(
        flow.message.original_message_id().unwrap().as_str(),
        "wamid.parent"
    );
    #[derive(serde::Deserialize)]
    struct Feedback {
        rating: u8,
    }
    let response = flow.message.flow_response().unwrap();
    assert_eq!(response.token(), Some("private"));
    assert_eq!(response.deserialize::<Feedback>().unwrap().rating, 4);
    assert!(
        !response
            .deserialize::<u8>()
            .unwrap_err()
            .to_string()
            .contains("private")
    );
    assert!(matches!(
        &business_changes(&body.replace("4}", "}"))[1],
        WebhookEvent::UnknownMessage(_)
    ));
}

#[test]
fn account_changes_keep_future_values_and_unknown_fields_without_a_phone() {
    let events = business_changes(
        r#"{"object":"whatsapp_business_account","entry":[{"id":"100","time":123,"changes":[
      {"field":"message_template_status_update","value":{"message_template_id":41,"event":"REJECTED","reason":"OTHER"}},
      {"field":"message_template_quality_update","value":{"message_template_id":"42","new_quality_score":"FUTURE"}},
      {"field":"template_category_update","value":{"message_template_id":43,"new_category":"UTILITY","correct_category":"MARKETING"}},
      {"field":"message_template_components_update","value":{"message_template_id":44,"message_template_element":"Hello"}},
      {"field":"phone_number_quality_update","value":{"event":"THROUGHPUT_UPGRADE","display_phone_number":"15550783881"}},
      {"field":"business_capability_update","value":{"max_phone_numbers_per_waba":25}},
      {"field":"account_update","value":{"event":"FUTURE"}},
      {"field":"flows","value":{"flow_id":"45","event":"ENDPOINT_ERROR_RATE","alert_state":"ACTIVATED","extra":true}},
      {"field":"flows","value":{"event":"INCOMPLETE"}}
    ]}]}"#,
    );
    assert!(
        matches!(&events[0],WebhookEvent::TemplateStatusUpdated(e) if e.status=="REJECTED" && e.template_id.as_str()=="41" && e.business_account_id.as_str()=="100" && e.time==Some(123))
    );
    assert!(
        matches!(&events[1],WebhookEvent::TemplateQualityUpdated(e) if e.new_quality_score=="FUTURE")
    );
    assert!(
        matches!(&events[2],WebhookEvent::TemplateCategoryUpdated(e) if e.correct_category.as_deref()==Some("MARKETING"))
    );
    assert!(
        matches!(&events[3],WebhookEvent::TemplateComponentsUpdated(e) if e.body.as_deref()==Some("Hello"))
    );
    assert!(
        matches!(&events[4],WebhookEvent::PhoneNumberQualityUpdated(e) if e.event=="THROUGHPUT_UPGRADE")
    );
    assert!(
        matches!(&events[5],WebhookEvent::BusinessCapabilityUpdated(e) if e.max_phone_numbers_per_waba==Some(25))
    );
    assert!(matches!(&events[6],WebhookEvent::AccountUpdated(e) if e.event=="FUTURE"));
    assert!(
        matches!(&events[7],WebhookEvent::FlowUpdated(e) if e.flow_id.as_str()=="45" && e.raw["value"]["extra"]==true)
    );
    assert!(matches!(&events[8], WebhookEvent::UnknownWebhook(_)));
}

#[laravel::test]
async fn managed_account_changes_must_belong_to_a_configured_waba() {
    let app = webhook_app(Env::from_iter([
        ("WHATSAPP_WEBHOOK_ENABLED", "true"),
        ("WHATSAPP_WEBHOOK_PATH", PATH),
        ("WHATSAPP_APP_SECRET", APP_SECRET),
        ("WHATSAPP_VERIFY_TOKEN", VERIFY_TOKEN),
        ("WHATSAPP_ACCESS_TOKEN", "example"),
        ("WHATSAPP_PHONE_NUMBER_ID", "200"),
        ("WHATSAPP_BUSINESS_ACCOUNT_ID", "100"),
        ("WHATSAPP_API_VERSION", "v27.0"),
    ]));
    let body = r#"{"object":"whatsapp_business_account","entry":[{"id":"100","changes":[{"field":"account_update","value":{"event":"TEST"}}]}]}"#;
    post(&app, body, &signatures(body.as_bytes()))
        .await
        .assert_ok();
    let other = body.replace("100", "101");
    post(&app, other.clone(), &signatures(other.as_bytes()))
        .await
        .assert_status(500);
}
