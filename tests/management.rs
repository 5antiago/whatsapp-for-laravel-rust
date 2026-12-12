#![cfg(feature = "management")]
use laravel::{Application, http::client, task};
use serde_json::json;
use whatsapp_for_laravel_rust::{
    ApplicationId, ConnectionConfig, Error, WhatsAppClient, WhatsAppConnectionsConfig,
    WhatsAppServiceProvider,
    management::{FlowCategory, FlowDefinition, FlowStatus},
    whatsapp_connections,
};

const GRAPH: &str = "https://graph.facebook.com/v27.0/*";
fn app() -> Application {
    Application::configure().create()
}
fn account() -> WhatsAppClient {
    WhatsAppClient::new(
        ConnectionConfig::new("sender", "111", "v27.0")
            .management_token("manager")
            .business_account_id("222"),
    )
    .unwrap()
}
#[laravel::test(app=app)]
async fn continuations_rebuild_the_query_and_never_follow_links() {
    let page = json!({"data":[],"paging":{"next":"https://evil.invalid/?access_token=injected","cursors":{"after":"a+/=&z"}}});
    let http = client::fake()
        .with(
            GRAPH,
            client::sequence()
                .push(page.clone())
                .push(json!({"data":[{"id":"123"},{"id":"456"}]}))
                .push(page.clone())
                .push(page),
        )
        .prevent_stray_requests();
    let client = account();
    let records = client
        .templates()
        .list()
        .unwrap()
        .name("sample")
        .limit(2)
        .collect(1)
        .await
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id.as_str(), "123");
    assert!(matches!(
        client.flows().list().unwrap().collect(20).await,
        Err(Error::Pagination)
    ));
    let sent = http.sent();
    assert_eq!(sent.len(), 4);
    assert!(
        sent[1]
            .url()
            .contains("name=sample&limit=2&after=a%2B%2F%3D%26z")
    );
    for request in sent {
        assert!(
            request
                .url()
                .starts_with("https://graph.facebook.com/v27.0/222/")
        );
        assert!(!request.url().contains("access_token"));
        assert!(request.has_header("authorization", "Bearer manager"));
    }
}

#[laravel::test(app=app)]
async fn cursors_cannot_cross_accounts_or_filters() {
    let http = client::fake()
        .with(
            GRAPH,
            json!({"data":[],"paging":{"previous":"ignore","cursors":{"before":"opaque"}}}),
        )
        .prevent_stray_requests();
    let client = account();
    let cursor = client
        .templates()
        .list()
        .unwrap()
        .fetch()
        .await
        .unwrap()
        .previous
        .unwrap();
    assert!(matches!(
        account()
            .templates()
            .list()
            .unwrap()
            .before(cursor.clone())
            .fetch()
            .await,
        Err(Error::Pagination)
    ));
    assert!(matches!(
        client
            .templates()
            .list()
            .unwrap()
            .name("changed")
            .before(cursor)
            .fetch()
            .await,
        Err(Error::Pagination)
    ));
    assert!(matches!(
        client.flows().list().unwrap().limit(0).fetch().await,
        Err(Error::Pagination)
    ));
    let outbound = WhatsAppClient::new(ConnectionConfig::new("sender", "123", "v27.0")).unwrap();
    assert!(matches!(
        outbound.business().get().await,
        Err(Error::InvalidConfiguration(_))
    ));
    assert_eq!(http.sent().len(), 1);
}

#[laravel::test]
async fn concurrent_named_clients_keep_management_credentials_local() {
    let settings = WhatsAppConnectionsConfig::new()
        .with_default("sales")
        .with_connection(
            "sales",
            ConnectionConfig::new("send", "1", "v27.0")
                .business_account_id("2")
                .management_token("admin"),
        )
        .with_connection(
            "support",
            ConnectionConfig::new("support", "3", "v27.0").business_account_id("4"),
        );
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .with_config(move |config, _| {
            config.set(settings.clone());
        })
        .create();
    app.boot().await.unwrap();
    app.scope(async || {
        let http = client::fake()
            .with(GRAPH, json!({"data":[]}))
            .prevent_stray_requests();
        let connections = whatsapp_connections().await.unwrap();
        let a = connections.connection("sales").unwrap();
        let b = connections.connection("support").unwrap();
        let first = a.flows().list().unwrap();
        let second = b.flows().list().unwrap();
        let (x, y) = task::join!(first.fetch(), second.fetch());
        x.unwrap();
        y.unwrap();
        let sent = http.sent();
        assert_eq!(sent.len(), 2);
        for (id, token) in [("2", "admin"), ("4", "support")] {
            assert!(
                sent.iter()
                    .any(|r| r.url().contains(&format!("/{id}/flows?"))
                        && r.has_header("authorization", &format!("Bearer {token}")))
            );
        }
    })
    .await;
}

#[laravel::test(app=app)]
async fn flow_lifecycle_preserves_validation_and_remote_rejections() {
    let rejection = client::response().status(403).json(json!({
        "error":{"message":"manager sender","code":200,"fbtrace_id":"trace"}
    }));
    let replies=client::sequence()
        .push(json!({"id":"333"}))
        .push(json!({"success":true,"validation_errors":[{"line_start":12,"message":"missing field"}]}))
        .push(json!({"id":"333","status":"NEW","name":"feedback"}))
        .push(json!({"success":true}))
        .push(json!({"success":true}))
        .push(rejection);
    let http = client::fake().with(GRAPH, replies).prevent_stray_requests();
    let client = account();
    let flows = client.flows();
    let id = flows
        .create("feedback", FlowCategory::Survey)
        .await
        .unwrap();
    assert!(FlowDefinition::new(&json!({"screens":[]})).is_err());
    let definition =
        FlowDefinition::new(&json!({"version":"7.1","screens":[{"id":"START"}]})).unwrap();
    let result = flows.upload_json(&id, definition).await.unwrap();
    assert_eq!(result.validation_errors[0]["line_start"], 12);
    assert_eq!(flows.get(&id).await.unwrap().status, FlowStatus::Unknown);
    flows.publish(&id).await.unwrap();
    flows.deprecate(&id).await.unwrap();
    let error = flows.delete_draft(&id).await.unwrap_err();
    assert!(error.is_authorization_failure());
    assert_eq!(
        error.meta_error().unwrap().message.as_deref(),
        Some("[redacted]")
    );
    assert_eq!(
        error.meta_error().unwrap().trace_id.as_deref(),
        Some("trace")
    );
    let sent = http.sent();
    assert_eq!(sent.len(), 6);
    assert!(sent[0].url().ends_with("/222/flows"));
    assert!(sent[1].has_file("file", "flow.json"));
    assert!(sent[3].url().ends_with("/333/publish"));
    assert!(sent[4].url().ends_with("/333/deprecate"));
}
#[laravel::test(app=app)]
async fn resumable_session_is_distinct_from_a_media_id() {
    let http = client::fake()
        .with(
            GRAPH,
            client::sequence()
                .push(json!({"id":"upload:session?sig=X_2"}))
                .push(json!({"h":"4:example"})),
        )
        .prevent_stray_requests();
    let handle = account()
        .upload_handle(
            &ApplicationId::new("789").unwrap(),
            "photo.jpg",
            "image/jpeg",
            vec![1, 2, 3],
        )
        .await
        .unwrap();
    assert_eq!(handle.as_str(), "4:example");
    let sent = http.sent();
    assert!(sent[0].url().contains("/789/uploads?"));
    assert!(sent[1].url().ends_with("/upload:session?sig=X_2"));
    assert!(sent[1].has_header("authorization", "OAuth manager"));
    assert!(sent[1].has_header("file_offset", "0"));
    assert_eq!(sent[1].body(), [1, 2, 3]);
}

#[laravel::test(app=app)]
async fn bound_resources_cannot_be_reused_by_another_account() {
    let http = client::fake()
        .with(
            GRAPH,
            client::sequence()
                .push(json!({"id":"333"}))
                .push(json!({"data":[{"id":"777"}]}))
                .push(json!({"data":[{"id":"888"}]})),
        )
        .prevent_stray_requests();
    let owner = account();
    let other = WhatsAppClient::new(
        ConnectionConfig::new("manager", "112", "v27.0").business_account_id("223"),
    )
    .unwrap();
    let flow = owner
        .flows()
        .create("feedback", FlowCategory::Survey)
        .await
        .unwrap();
    let page = owner.templates().list().unwrap().fetch().await.unwrap();
    let catalog = owner
        .commerce()
        .catalogs()
        .unwrap()
        .fetch()
        .await
        .unwrap()
        .data
        .remove(0)
        .id;
    assert!(matches!(
        other
            .templates()
            .delete_variant(&page.data[0].id, "order_ready")
            .await,
        Err(Error::WrongBusinessAccount)
    ));
    assert!(matches!(
        other.flows().publish(&flow).await,
        Err(Error::WrongBusinessAccount)
    ));
    use whatsapp_for_laravel_rust::{Message, ProductRetailerId};
    assert!(matches!(
        other
            .to("16505551234")
            .send(Message::flow(flow).cta("Start").body("Feedback"))
            .await,
        Err(Error::WrongBusinessAccount)
    ));
    assert!(matches!(
        other
            .to("16505551234")
            .send(Message::product(
                catalog,
                ProductRetailerId::new("sku").unwrap()
            ))
            .await,
        Err(Error::WrongBusinessAccount)
    ));
    assert_eq!(http.sent().len(), 3);
}

#[laravel::test]
async fn management_mutations_refuse_redirects_and_do_not_repeat_after_a_server_failure() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        time::Duration,
    };
    for status in [307, 503] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let client = WhatsAppClient::new(
            ConnectionConfig::new("sender", "111", "v27.0")
                .management_token("manager")
                .business_account_id("222")
                .base_url(&origin)
                .timeout(Duration::from_secs(3)),
        )
        .unwrap();
        let responder = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0; 4096];
            let mut len = 0;
            while !request[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                let count = stream.read(&mut request[len..]).unwrap();
                assert!(count > 0);
                len += count;
            }
            let request = String::from_utf8_lossy(&request[..len]).to_ascii_lowercase();
            assert!(request.starts_with("post /v27.0/222/flows "));
            assert!(request.contains("authorization: bearer manager"));
            assert!(!request.contains("sender"));
            write!(stream,"HTTP/1.1 {status} Error\r\nLocation: {origin}/unsafe\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            listener
        });
        let err = client
            .flows()
            .create("feedback", FlowCategory::Survey)
            .await
            .unwrap_err();
        assert_eq!(err.meta_error().unwrap().status, status);
        assert_eq!(err.is_outcome_unknown(), status == 503);
        let listener = responder.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
