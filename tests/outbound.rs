use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use laravel::config::Env;
use laravel::http::{Method, client};
use laravel::testing::MakesHttpRequests;
use laravel::{Application, container::Inject};
use serde_json::{Value, json};
use whatsapp_for_laravel_rust::{
    ButtonParameter, ConnectionConfig, Error, MediaId, MediaSource, Message, TemplateParameter,
    WhatsAppClient, WhatsAppConfig, WhatsAppServiceProvider, whatsapp,
};

const URL: &str = "https://graph.facebook.com/v27.0/106540352242922/messages";
const NUMBER: &str = "5492641234567";
const PHONE_ID: &str = "106540352242922";
const TOKEN: &str = "test-bearer-fictional";
const MESSAGE_ID: &str = "wamid.HBgLMTY1MDM4Nzk0MzkV";

fn env() -> Env {
    Env::from_iter([
        ("WHATSAPP_ACCESS_TOKEN", TOKEN),
        ("WHATSAPP_PHONE_NUMBER_ID", PHONE_ID),
        ("WHATSAPP_API_VERSION", "v27.0"),
        ("WHATSAPP_TIMEOUT", "7"),
    ])
}

fn app() -> Application {
    Application::configure()
        .replace_env(env())
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes.get("/dependency", async |client: Inject<WhatsAppClient>| {
                    client.phone_number_id().as_str().to_owned()
                });
            });
        })
        .create()
}

fn accepted() -> Value {
    json!({
        "messaging_product": "whatsapp",
        "contacts": [{ "input": NUMBER, "wa_id": NUMBER, "user_id": "US.Test1" }],
        "messages": [{"id": MESSAGE_ID, "message_status": "accepted"}]
    })
}

#[laravel::test]
async fn config_and_injection_use_the_registered_provider() {
    let app = app();
    let config = app.config().section::<WhatsAppConfig>();
    assert_eq!(config.timeout_seconds, 7);
    assert!(!config.webhook_enabled);
    assert!(!format!("{config:?}").contains(TOKEN));
    app.boot().await.unwrap();
    assert_eq!(app.get("/dependency").await.assert_ok().text(), PHONE_ID);
    app.scope(async || {
        let from_helper = whatsapp().await.unwrap();
        assert_eq!(from_helper.phone_number_id().as_str(), PHONE_ID);
        assert!(from_helper.business_account_id().is_none());
    })
    .await;
    assert!(whatsapp().await.is_err());
}

#[laravel::test]
async fn provider_reports_invalid_settings_without_printing_secret_values() {
    let app = Application::configure()
        .replace_env(Env::from_iter([
            ("WHATSAPP_ACCESS_TOKEN", "fictional\nmalformed-token"),
            ("WHATSAPP_PHONE_NUMBER_ID", PHONE_ID),
            ("WHATSAPP_API_VERSION", "v27.0"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .create();
    let error = app.boot().await.unwrap_err();
    let error = format!("{error:#?}");
    assert!(error.contains("WHATSAPP_ACCESS_TOKEN"), "{error}");
    assert!(!error.contains("malformed-token"));
    assert!(matches!(
        WhatsAppClient::new(
            ConnectionConfig::new(TOKEN, PHONE_ID, "27")
                .base_url("https://credential@graph.facebook.com")
        ),
        Err(Error::InvalidConfiguration(_))
    ));
    for config in [
        ConnectionConfig::new(TOKEN, "123/other", "v27.0"),
        ConnectionConfig::new(TOKEN, PHONE_ID, "v27.0").base_url("http://example.org"),
        ConnectionConfig::new(TOKEN, PHONE_ID, "v27.0").timeout(Duration::ZERO),
    ] {
        assert!(matches!(
            WhatsAppClient::new(config),
            Err(Error::InvalidConfiguration(_))
        ));
    }
}

#[laravel::test(app = app)]
async fn text_reply_and_mark_as_read_use_the_expected_graph_payloads() {
    let http = client::fake()
        .with(
            URL,
            client::sequence()
                .push(accepted())
                .push(json!({"success":true})),
        )
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let response = whatsapp
        .to(NUMBER)
        .reply_to(MESSAGE_ID)
        .send(Message::text("Example site https://example.org").preview_url(true))
        .await
        .unwrap();
    assert_eq!(response.messages[0].id.as_str(), MESSAGE_ID);
    assert_eq!(
        response.messages[0].message_status.as_deref(),
        Some("accepted")
    );
    assert_eq!(
        response.contacts[0].user_id.as_ref().unwrap().as_str(),
        "US.Test1"
    );
    assert!(whatsapp.mark_as_read(MESSAGE_ID).await.unwrap().success);

    let sends = http.sent();
    assert_eq!(sends.len(), 2);
    for request in &sends {
        assert_eq!(request.method(), Method::POST);
        assert_eq!(request.url(), URL);
        assert!(request.has_header("authorization", &format!("Bearer {TOKEN}")));
        assert!(request.has_header("content-type", "application/json"));
    }
    assert_eq!(
        sends[0].data(),
        json!({
            "messaging_product": "whatsapp", "recipient_type": "individual", "to": NUMBER, "type": "text",
            "text": { "body": "Example site https://example.org", "preview_url": true },
            "context": {"message_id": MESSAGE_ID}
        })
    );
    assert_eq!(
        sends[1].data(),
        json!({
            "messaging_product": "whatsapp", "status": "read", "message_id": MESSAGE_ID
        })
    );
}

#[laravel::test(app = app)]
async fn templates_encode_typed_parameters_and_scoped_recipients() {
    let http = client::fake()
        .with(URL, accepted())
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    whatsapp
        .to("+5492641234567")
        .send(Message::template("order_confirmed", "es_AR").body(["John", "ORD-1024"]))
        .await
        .unwrap();
    whatsapp
        .to("US.ENT.Test123")
        .send(
            Message::template("shipping_update", "en_US")
                .header(TemplateParameter::Image {
                    image: MediaSource::Id {
                        id: MediaId::new("92345").unwrap(),
                    },
                })
                .body_parameters([TemplateParameter::named_text("order_id", "ORD-1024")])
                .button(0, ButtonParameter::Url("ORD-1024".into()))
                .button(1, ButtonParameter::QuickReply("accept".into()))
                .button(2, ButtonParameter::CopyCode("DISCOUNT".into())),
        )
        .await
        .unwrap();
    let sent = http.sent();
    assert_eq!(
        sent[0].data(),
        json!({
            "messaging_product":"whatsapp","recipient_type":"individual","to":"+5492641234567","type":"template",
            "template":{"name":"order_confirmed","language":{"code":"es_AR"},"components":[{
                "type":"body","parameters":[{"type":"text","text":"John"},{"type":"text","text":"ORD-1024"}]
            }]}
        })
    );
    assert_eq!(
        sent[1].data(),
        json!({
            "messaging_product":"whatsapp","recipient_type":"individual","recipient":"US.ENT.Test123","type":"template",
            "template":{"name":"shipping_update","language":{"code":"en_US"},"components":[
                {"type":"header","parameters":[{"type":"image","image":{"id":"92345"}}]},
                {"type":"body","parameters":[{"type":"text","parameter_name":"order_id","text":"ORD-1024"}]},
                {"type":"button","index":"0","sub_type":"url","parameters":[{"type":"text","text":"ORD-1024"}]},
                {"type":"button","index":"1","sub_type":"quick_reply","parameters":[{"type":"payload","payload":"accept"}]},
                {"type":"button","index":"2","sub_type":"copy_code","parameters":[{"type":"coupon_code","coupon_code":"DISCOUNT"}]}
            ]}
        })
    );
}

#[laravel::test(app = app)]
async fn invalid_input_never_reaches_the_http_transport() {
    let http = client::fake().prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    assert!(matches!(
        whatsapp
            .to("bad-address")
            .send(Message::text("hello"))
            .await,
        Err(Error::InvalidMessage(_))
    ));
    assert!(matches!(
        whatsapp.to(NUMBER).send(Message::text(" ")).await,
        Err(Error::InvalidMessage(_))
    ));
    assert!(matches!(
        whatsapp
            .to(NUMBER)
            .send(Message::text("x".repeat(4097)))
            .await,
        Err(Error::InvalidMessage(_))
    ));
    assert!(matches!(
        whatsapp
            .to(NUMBER)
            .send(Message::template("Invalid Name", "es_AR"))
            .await,
        Err(Error::InvalidMessage(_))
    ));
    http.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn preserves_graph_errors_redacts_tokens_and_does_not_retry() {
    let response = client::response()
        .status(429)
        .header("retry-after", "60")
        .json(json!({
            "error": {
                "message": format!("Rejected {TOKEN}"),
                "type": "OAuthException", "code": 130429, "error_subcode": 8,
                "error_data": {"details": "Limit reached", "echo": [TOKEN]},
                "fbtrace_id": "test-trace", "is_transient": true
            }
        }));
    let http = client::fake()
        .with(URL, client::sequence().push(response).push(accepted()))
        .prevent_stray_requests();
    let err = whatsapp()
        .await
        .unwrap()
        .to(NUMBER)
        .send(Message::text("hello"))
        .await
        .unwrap_err();
    assert!(err.is_rate_limited());
    assert!(!err.is_authentication_failure());
    let details = err.meta_error().unwrap();
    assert_eq!(details.status, 429);
    assert_eq!(details.code, Some(130429));
    assert_eq!(details.subcode, Some(8));
    assert_eq!(details.error_type.as_deref(), Some("OAuthException"));
    assert_eq!(details.trace_id.as_deref(), Some("test-trace"));
    assert_eq!(details.retry_after.as_deref(), Some("60"));
    assert_eq!(details.message.as_deref(), Some("[redacted]"));
    assert_eq!(details.details.as_ref().unwrap()["echo"][0], "[redacted]");
    assert!(!format!("{err:?} {err}").contains(TOKEN));
    assert!(!format!("{err:?} {err}").contains("Limit reached"));
    http.assert_sent_count(1);
}

#[laravel::test(app = app)]
async fn classifies_connection_authentication_authorization_and_invalid_success() {
    let http = client::fake()
        .with(
            URL,
            client::sequence()
                .push(client::failed_connection())
                .push(
                    client::response()
                        .status(400)
                        .json(json!({"error":{"code":190}})),
                )
                .push(client::response().status(403).body("Forbidden"))
                .push(json!({"messages":[]})),
        )
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let result = || whatsapp.to(NUMBER).send(Message::text("hello"));
    let error = result().await.unwrap_err();
    assert!(matches!(error, Error::Network));
    assert!(error.is_outcome_unknown());
    assert!(result().await.unwrap_err().is_authentication_failure());
    assert!(result().await.unwrap_err().is_authorization_failure());
    assert!(matches!(
        result().await.unwrap_err(),
        Error::Deserialization
    ));
    http.assert_sent_count(4);
}

fn read_request(stream: &TcpStream) -> (String, Value) {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    let mut len = 0;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            len = value.trim().parse().unwrap();
        }
        headers.push_str(&line);
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    (headers, serde_json::from_slice(&body).unwrap())
}

#[laravel::test]
async fn an_in_scope_client_cannot_bypass_its_fake_by_leaving_laravel_scope() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let app = app();
    let whatsapp = app
        .scope(async || {
            WhatsAppClient::new(
                ConnectionConfig::new(TOKEN, PHONE_ID, "v27.0")
                    .base_url(endpoint)
                    .timeout(Duration::from_millis(100)),
            )
            .unwrap()
        })
        .await;
    let error = whatsapp
        .to(NUMBER)
        .send(Message::text("scope"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::ApplicationScope));
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[laravel::test]
async fn independent_client_sends_over_loopback_without_a_laravel_scope() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/graph", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (headers, payload) = read_request(&stream);
        assert!(headers.starts_with("POST /graph/v27.0/777/messages HTTP/1.1\r\n"));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains(&format!("authorization: bearer {TOKEN}"))
        );
        assert_eq!(payload["recipient"], "US.Profile123");
        let body = accepted().to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let whatsapp = WhatsAppClient::new(
        ConnectionConfig::new(TOKEN, "777", "v27.0")
            .base_url(endpoint)
            .timeout(Duration::from_secs(3)),
    )
    .unwrap();
    let response = whatsapp
        .to("US.Profile123")
        .send(Message::text("standalone"))
        .await
        .unwrap();
    assert_eq!(response.messages[0].id.as_str(), MESSAGE_ID);
    server.join().unwrap();
}

#[laravel::test]
async fn timeout_leaves_unknown_outcome_without_replaying_the_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let (_, body) = read_request(&stream);
        assert_eq!(body["text"]["body"], "no duplicate");
        std::thread::sleep(Duration::from_millis(600));
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    });
    let whatsapp = WhatsAppClient::new(
        ConnectionConfig::new(TOKEN, PHONE_ID, "v27.0")
            .base_url(endpoint)
            .timeout(Duration::from_millis(250)),
    )
    .unwrap();
    let error = whatsapp
        .to(NUMBER)
        .send(Message::text("no duplicate"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Timeout));
    assert!(error.is_outcome_unknown());
    server.join().unwrap();
}

#[cfg(feature = "testing")]
#[test]
fn high_level_fakes_isolate_two_concurrent_laravel_applications() {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    std::thread::scope(|threads| {
        for recipient in [NUMBER, "15555550101"] {
            let barrier = barrier.clone();
            threads.spawn(move || {
                let app = app();
                laravel::testing::__run(app.scope(async || {
                    let fake = whatsapp_for_laravel_rust::testing::fake();
                    barrier.wait();
                    fake.assert_nothing_sent();
                    let whatsapp = whatsapp().await.unwrap();
                    whatsapp
                        .to(recipient)
                        .send(Message::template("confirm_order", "en_US"))
                        .await
                        .unwrap();
                    whatsapp.mark_as_read(MESSAGE_ID).await.unwrap();
                    fake.assert_sent_to(recipient, |message| message.is_template("confirm_order"));
                    fake.assert_sent_count(1);
                    fake.assert_sent_template("confirm_order");
                }));
            });
        }
    });
}
