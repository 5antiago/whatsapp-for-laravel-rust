#![cfg(feature = "flow-endpoint")]
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::{
    body::{Body, to_bytes},
    extract::Request,
};
use serde_json::{Value, json};
use sha2::Sha256;
use whatsapp_for_laravel_rust::flow_endpoint::{
    FlowAction, FlowEndpoint, FlowResponse, HandlerError,
};

async fn fresh(_: [u8; 32]) -> Result<bool, HandlerError> {
    Ok(true)
}
fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/flow-test-only.json")).unwrap()
}
fn endpoint() -> FlowEndpoint {
    FlowEndpoint::new(
        "test-secret".into(),
        STANDARD
            .decode(fixture()["test_only_pkcs8"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap()
}
fn request(input: &Value, secret: &str) -> Request {
    let bytes = input.to_string();
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(bytes.as_bytes());
    Request::builder()
        .method("POST")
        .header(
            "X-Hub-Signature-256",
            format!("sha256={}", hex::encode(mac.finalize().into_bytes())),
        )
        .body(Body::from(bytes))
        .unwrap()
}

#[laravel::test]
async fn interops_with_node_crypto_and_dispatches_only_application_actions() {
    let data = fixture();
    let endpoint = endpoint();
    assert_eq!(endpoint.public_key(), data["public_key"]);
    for name in ["ping", "init", "error"] {
        let response = endpoint
            .respond(
                request(&data[name]["request"], "test-secret"),
                fresh,
                |input| async move {
                    assert_eq!(name, "init");
                    assert!(input.action == FlowAction::Init);
                    assert_eq!(input.flow_token.as_deref(), Some("opaque"));
                    FlowResponse::screen("START", json!({"ready":true}))
                },
            )
            .await;
        assert_eq!(response.status(), 200);
        let bytes = to_bytes(response.into_http().into_body(), 4096)
            .await
            .unwrap();
        assert_eq!(
            bytes.as_ref(),
            data[name]["response"].as_str().unwrap().as_bytes()
        );
    }
}

#[laravel::test]
async fn rejects_unsigned_oversized_corrupt_or_unsupported_requests() {
    let data = fixture();
    let endpoint = endpoint();
    let valid = &data["init"]["request"];
    use aws_lc_rs::{
        encoding::{AsDer, Pkcs8V1Der},
        rsa::{KeySize, PrivateDecryptingKey},
    };
    let other: Pkcs8V1Der = PrivateDecryptingKey::generate(KeySize::Rsa2048)
        .unwrap()
        .as_der()
        .unwrap();
    let other = FlowEndpoint::new("test-secret".into(), other.as_ref().to_vec()).unwrap();
    assert_eq!(
        other
            .respond(request(valid, "test-secret"), fresh, |_| async {
                panic!("wrong tenant")
            })
            .await
            .status(),
        421
    );
    let reject = |_| async { panic!("unexpected dispatch") };
    assert_eq!(
        endpoint
            .respond(
                request(valid, "test-secret"),
                |_| async { Ok(false) },
                reject
            )
            .await
            .status(),
        409
    );
    assert_eq!(
        endpoint
            .respond(request(valid, "other-app"), fresh, reject)
            .await
            .status(),
        432
    );
    assert_eq!(
        endpoint
            .respond(
                request(&data["version"]["request"], "test-secret"),
                fresh,
                reject
            )
            .await
            .status(),
        400
    );
    assert_eq!(
        endpoint
            .respond(request(valid, "test-secret"), fresh, |_| async {
                Err(HandlerError)
            })
            .await
            .status(),
        500
    );
    for key in ["initial_vector", "encrypted_aes_key", "encrypted_flow_data"] {
        let mut input = valid.clone();
        let mut bytes = STANDARD.decode(input[key].as_str().unwrap()).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        input[key] = json!(STANDARD.encode(bytes));
        assert_eq!(
            endpoint
                .respond(request(&input, "test-secret"), fresh, reject)
                .await
                .status(),
            421
        );
        input[key] = json!("***");
        assert_eq!(
            endpoint
                .respond(request(&input, "test-secret"), fresh, reject)
                .await
                .status(),
            421
        );
    }
    assert_eq!(
        endpoint
            .limit(32)
            .unwrap()
            .respond(request(valid, "test-secret"), fresh, reject)
            .await
            .status(),
        413
    );
    assert!(FlowEndpoint::new("test-secret".into(), vec![0; 10]).is_err());
}

#[cfg(feature = "management")]
#[laravel::test]
async fn registers_only_public_material() {
    use laravel::http::client;
    use whatsapp_for_laravel_rust::{ConnectionConfig, WhatsAppClient};
    let app = laravel::Application::configure().create();
    app.scope(async || {
        let url = "https://graph.facebook.com/v27.0/123/whatsapp_business_encryption";
        let replies = client::sequence()
            .push(json!({"success":true}))
            .push(json!({
                "business_public_key":fixture()["public_key"],
                "business_public_key_signature_status":"VALID"
            }));
        let http = client::fake().with(url, replies).prevent_stray_requests();
        let client =
            WhatsAppClient::new(ConnectionConfig::new("key-admin", "123", "v27.0")).unwrap();
        client.register_flow_key(&endpoint()).await.unwrap();
        let registered = client.flow_key().await.unwrap();
        assert_eq!(registered.business_public_key_signature_status, "VALID");
        assert_eq!(
            http.sent()[0].data(),
            json!({"business_public_key":fixture()["public_key"]})
        );
    })
    .await;
}

#[laravel::test]
async fn native_route_verifies_exact_bytes_and_rejects_replay_before_dispatch() {
    use laravel::testing::MakesHttpRequests;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let key = Arc::new(endpoint());
    let app = laravel::Application::configure()
        .with_routing(move |routing, _| {
            routing.routes(move |routes| {
                routes.post("/feedback", move |request: Request| {
                    let key = key.clone();
                    let seen = seen.clone();
                    async move {
                        key.respond(
                            request,
                            |id| async move { Ok(seen.lock().unwrap().insert(id)) },
                            |_| async { panic!("pings bypass the handler") },
                        )
                        .await
                    }
                });
            });
        })
        .create();
    let ping = &fixture()["ping"];
    let signed = request(&ping["request"], "test-secret");
    let signature = signed.headers()["x-hub-signature-256"].to_str().unwrap();
    let body = ping["request"].to_string();
    let post = || {
        app.post("/feedback")
            .header("x-hub-signature-256", signature)
    };
    post().body(format!("{body} ")).await.assert_status(432);
    assert_eq!(
        post().body(body.clone()).await.assert_ok().text(),
        ping["response"]
    );
    post().body(body).await.assert_status(409);
}
