use laravel::config::Env;
use laravel::container::Inject;
use laravel::http::client;
use laravel::testing::MakesHttpRequests;
use laravel::{Application, task};
use serde_json::json;
use whatsapp_for_laravel_rust::{
    ConnectionConfig, Error, Message, PhoneNumberId, WhatsAppClient, WhatsAppConnections,
    WhatsAppConnectionsConfig, WhatsAppServiceProvider, whatsapp, whatsapp_connections,
};

const SALES_ID: &str = "106540352242921";
const SALES_TOKEN: &str = "fictional-sales-token";
const SALES_URL: &str = "https://graph.facebook.com/v27.0/106540352242921/messages";
const SUPPORT_ID: &str = "106540352242922";
const SUPPORT_TOKEN: &str = "fictional-support-token";
const SUPPORT_URL: &str = "https://graph.facebook.com/v26.0/106540352242922/messages";
const BUSINESS_ACCOUNT_ID: &str = "102290129340398";
const CUSTOMER: &str = "16505551234";
const MESSAGE_ID: &str = "wamid.response";

fn sales() -> ConnectionConfig {
    ConnectionConfig::new(SALES_TOKEN, SALES_ID, "v27.0")
}

fn support() -> ConnectionConfig {
    ConnectionConfig::new(SUPPORT_TOKEN, SUPPORT_ID, "v26.0")
        .business_account_id(BUSINESS_ACCOUNT_ID)
}

fn configured(env: Env, connections: WhatsAppConnectionsConfig) -> Application {
    Application::configure()
        .replace_env(env)
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            config.set(connections.clone());
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes.get("/default", async |client: Inject<WhatsAppClient>| {
                    client.phone_number_id().as_str().to_owned()
                });
                routes.get(
                    "/registry",
                    async |connections: Inject<WhatsAppConnections>| -> laravel::Result<String> {
                        let client = connections.connection("support")?;
                        Ok(client.phone_number_id().as_str().to_owned())
                    },
                );
            });
        })
        .create()
}

#[laravel::test]
async fn selects_clients_and_keeps_legacy_default_injection() {
    let config = WhatsAppConnectionsConfig::new()
        .with_connection("sales", sales())
        .with_connection("support", support())
        .with_default("sales");
    assert!(!format!("{:?}", sales()).contains(SALES_TOKEN));

    let app = configured(
        Env::from_iter([("WHATSAPP_ACCESS_TOKEN", "legacy-token-without-other-fields")]),
        config,
    );
    app.boot().await.unwrap();
    assert_eq!(app.get("/default").await.assert_ok().text(), SALES_ID);
    assert_eq!(app.get("/registry").await.assert_ok().text(), SUPPORT_ID);
    app.scope(async || {
        let default = whatsapp().await.unwrap();
        assert_eq!(default.connection_name(), Some("sales"));
        assert_eq!(default.phone_number_id().as_str(), SALES_ID);
        let support_id = PhoneNumberId::new(SUPPORT_ID).unwrap();
        let from_name = default.connection("support").unwrap();
        let from_phone = default.for_phone_number(&support_id).unwrap();
        assert_eq!(from_phone.connection_name(), Some("support"));
        assert_eq!(from_name.phone_number_id(), from_phone.phone_number_id());
        assert_eq!(
            from_phone.business_account_id().unwrap().as_str(),
            BUSINESS_ACCOUNT_ID
        );
        let connections = whatsapp_connections().await.unwrap();
        assert_eq!(
            connections.default_connection().unwrap().connection_name(),
            Some("sales")
        );
        assert!(matches!(
            default.connection("unknown"),
            Err(Error::UnknownConnection)
        ));
        assert!(matches!(
            connections.for_phone_number(&PhoneNumberId::new("12").unwrap()),
            Err(Error::UnknownPhoneNumber)
        ));
        assert!(!format!("{default:?}").contains(SALES_TOKEN));
        assert!(!format!("{connections:?}").contains(SUPPORT_TOKEN));
    })
    .await;
    assert!(whatsapp_connections().await.is_err());
}

#[laravel::test]
async fn legacy_environment_registers_the_default_connection() {
    let app = configured(
        Env::from_iter([
            ("WHATSAPP_ACCESS_TOKEN", SALES_TOKEN),
            ("WHATSAPP_PHONE_NUMBER_ID", SALES_ID),
            ("WHATSAPP_API_VERSION", "v27.0"),
        ]),
        WhatsAppConnectionsConfig::new(),
    );
    app.scope(async || {
        let whatsapp = whatsapp().await.unwrap();
        assert_eq!(whatsapp.connection_name(), Some("default"));
        assert_eq!(
            whatsapp.connection("default").unwrap().phone_number_id(),
            whatsapp.phone_number_id()
        );
    })
    .await;
}

#[laravel::test]
async fn sends_from_named_connections_concurrently_with_distinct_authentication() {
    let app = configured(
        Env::from_iter([] as [(&str, &str); 0]),
        WhatsAppConnectionsConfig::new()
            .with_connection("default", sales())
            .with_connection("support", support()),
    );
    app.scope(async || {
        let accepted = json!({"messages":[{"id":MESSAGE_ID}]});
        let fake = client::fake()
            .with(SALES_URL, accepted.clone())
            .with(SUPPORT_URL, accepted)
            .prevent_stray_requests();
        let sales = whatsapp().await.unwrap();
        let support = sales.connection("support").unwrap();
        let (sales, support) = task::join!(
            sales.to(CUSTOMER).send(Message::text("Order ready")),
            support.to(CUSTOMER).send(Message::text("Need help?"))
        );
        assert_eq!(sales.unwrap().messages[0].id.as_str(), MESSAGE_ID);
        assert_eq!(support.unwrap().messages[0].id.as_str(), MESSAGE_ID);
        let sent = fake.sent();
        assert_eq!(sent.len(), 2);
        let sales = sent
            .iter()
            .find(|request| request.url() == SALES_URL)
            .unwrap();
        let support = sent
            .iter()
            .find(|request| request.url() == SUPPORT_URL)
            .unwrap();
        assert!(sales.has_header("authorization", &format!("Bearer {SALES_TOKEN}")));
        assert!(support.has_header("authorization", &format!("Bearer {SUPPORT_TOKEN}")));
        assert_eq!(sales.data()["text"]["body"], "Order ready");
        assert_eq!(support.data()["text"]["body"], "Need help?");
    })
    .await;
}

#[cfg(all(feature = "media", feature = "testing"))]
#[laravel::test]
async fn rejects_sending_other_phones_media_and_records_the_correct_named_send() {
    use whatsapp_for_laravel_rust::{ButtonHeader, TemplateParameter, testing};

    let app = configured(
        Env::default(),
        WhatsAppConnectionsConfig::new()
            .with_connection("sales", sales())
            .with_connection("support", support())
            .with_default("sales"),
    );
    app.scope(async || {
        let fake = testing::fake();
        let sales = whatsapp().await.unwrap();
        let support = sales.connection("support").unwrap();
        let uploaded = sales
            .media()
            .upload_bytes("an image", "support.jpg", "image/jpeg")
            .await
            .unwrap();
        let attempts: [Message; 3] = [
            Message::image(&uploaded.id).into(),
            Message::buttons("Help")
                .header(ButtonHeader::image(&uploaded.id))
                .button("option", "Choose")
                .into(),
            Message::template("order_update", "en_US")
                .header(TemplateParameter::Image {
                    image: (&uploaded.id).into(),
                })
                .into(),
        ];
        for message in attempts {
            assert!(matches!(
                support.to(CUSTOMER).send(message).await,
                Err(Error::WrongPhoneNumber)
            ));
        }
        fake.assert_nothing_sent();
        sales
            .to(CUSTOMER)
            .send(Message::image(uploaded.id))
            .await
            .unwrap();
        fake.assert_sent_on_connection("sales", |message| message.is_image())
            .await;
        fake.assert_sent_count(1);
    })
    .await;
}

async fn send_in_isolated_application(app: &Application, name: &str, url: &str, token: &str) {
    app.scope(async || {
        let fake = client::fake()
            .with(url, json!({"messages":[{"id":MESSAGE_ID}]}))
            .prevent_stray_requests();
        whatsapp_connections()
            .await
            .unwrap()
            .connection(name)
            .unwrap()
            .to(CUSTOMER)
            .send(Message::text("Hello"))
            .await
            .unwrap();
        let sent = fake.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].url(), url);
        assert!(sent[0].has_header("authorization", &format!("Bearer {token}")));
    })
    .await;
}

#[laravel::test]
async fn names_and_http_fakes_are_isolated_between_applications() {
    let app_a = configured(
        Env::from_iter([] as [(&str, &str); 0]),
        WhatsAppConnectionsConfig::new().with_connection("default", sales()),
    );
    let app_b = configured(
        Env::from_iter([] as [(&str, &str); 0]),
        WhatsAppConnectionsConfig::new().with_connection("default", support()),
    );
    task::join!(
        send_in_isolated_application(&app_a, "default", SALES_URL, SALES_TOKEN),
        send_in_isolated_application(&app_b, "default", SUPPORT_URL, SUPPORT_TOKEN)
    );
}

#[laravel::test]
async fn invalid_named_configurations_fail_at_boot_without_exposing_credentials() {
    let cases = [
        (
            WhatsAppConnectionsConfig::new()
                .with_connection("default", sales())
                .with_connection("default", support()),
            Error::DuplicateConnectionName,
        ),
        (
            WhatsAppConnectionsConfig::new()
                .with_connection("default", sales())
                .with_connection("other", sales()),
            Error::AmbiguousConnection,
        ),
        (
            WhatsAppConnectionsConfig::new()
                .with_connection("default", sales())
                .with_default("missing"),
            Error::MissingDefaultConnection,
        ),
        (
            WhatsAppConnectionsConfig::new().with_connection(
                "   ",
                ConnectionConfig::new(SUPPORT_TOKEN, SUPPORT_ID, "v26.0"),
            ),
            Error::InvalidConfiguration(""),
        ),
    ];

    for (config, expected) in cases {
        let app = configured(Env::from_iter([] as [(&str, &str); 0]), config);
        let error = app.boot().await.unwrap_err();
        let actual = error.downcast_ref::<Error>().unwrap();
        assert_eq!(
            std::mem::discriminant(actual),
            std::mem::discriminant(&expected),
            "{error:?}"
        );
        let error = format!("{error:?}");
        assert!(!error.contains(SALES_TOKEN));
        assert!(!error.contains(SUPPORT_TOKEN));
        assert!(!error.contains(SALES_ID));
        assert!(!error.contains(SUPPORT_ID));
    }
}

#[cfg(feature = "webhooks")]
#[laravel::test]
async fn webhook_reply_uses_the_receiving_connection() {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    use whatsapp_for_laravel_rust::webhooks::{VerifiedWebhook, WebhookEvent};

    let app = configured(
        Env::from_iter([] as [(&str, &str); 0]),
        WhatsAppConnectionsConfig::new()
            .with_connection("default", sales())
            .with_connection("support", support()),
    );
    let bytes = include_bytes!("fixtures/webhook.json");
    let secret = "fictional-app-secret";
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(bytes);
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let event = VerifiedWebhook::from_signed_body(secret, &signature, bytes)
        .unwrap()
        .into_events()
        .find_map(|event| match event {
            WebhookEvent::Received(event) => Some(event),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        event
            .metadata
            .business_account_id
            .as_ref()
            .unwrap()
            .as_str(),
        BUSINESS_ACCOUNT_ID
    );

    app.scope(async || {
        let fake = client::fake()
            .with(SUPPORT_URL, json!({"messages":[{"id":MESSAGE_ID}]}))
            .prevent_stray_requests();
        let default = whatsapp().await.unwrap();
        assert!(matches!(
            event.reply(&default),
            Err(Error::WrongPhoneNumber)
        ));
        let support = default
            .for_phone_number(event.metadata.phone_number_id.as_ref().unwrap())
            .unwrap();
        event
            .reply(&support)
            .unwrap()
            .send(Message::text("Thank you!"))
            .await
            .unwrap();
        let sent = fake.sent();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].has_header("authorization", &format!("Bearer {SUPPORT_TOKEN}")));
        assert_eq!(
            sent[0].data()["context"]["message_id"],
            event.message.id.as_str()
        );
    })
    .await;
}

#[cfg(feature = "webhooks")]
#[laravel::test]
async fn webhook_only_registry_has_no_implicit_client() {
    let app = configured(
        Env::from_iter([
            ("WHATSAPP_WEBHOOK_ENABLED", "true"),
            ("WHATSAPP_APP_SECRET", "fictional-app-secret"),
            ("WHATSAPP_VERIFY_TOKEN", "fictional-verify-token"),
        ]),
        WhatsAppConnectionsConfig::new(),
    );
    app.boot().await.unwrap();
    app.scope(async || {
        let registry = whatsapp_connections().await.unwrap();
        assert!(matches!(
            registry.default_connection(),
            Err(Error::MissingDefaultConnection)
        ));
        assert!(matches!(
            registry.for_phone_number(&PhoneNumberId::new(SUPPORT_ID).unwrap()),
            Err(Error::UnknownPhoneNumber)
        ));
        assert!(whatsapp().await.is_err());
    })
    .await;
}
