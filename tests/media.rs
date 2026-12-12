#![cfg(feature = "media")]

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use laravel::axum::body::{Body, Bytes, to_bytes};
use laravel::axum::extract::Request;
use laravel::axum::response::{IntoResponse, Response};
use laravel::axum::{Json, Router};
use laravel::http::{Method, StatusCode};
use serde_json::json;
use sha2::{Digest, Sha256};
use whatsapp_for_laravel_rust::media::MediaOperation;
use whatsapp_for_laravel_rust::{ConnectionConfig, Error, MediaId, WhatsAppClient};

const TOKEN: &str = "sample-media-token";
const PHONE: &str = "777";

#[tokio::test]
async fn malformed_metadata_does_not_report_an_uncertain_write() {
    let server = Server::start(|_, _| "{".into_response()).await;
    let error = client(&server.endpoint, PHONE)
        .media()
        .retrieve(&id())
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("invalid JSON"), "{error}");
}
const PDF: &[u8] = b"%PDF-1.7\nexample document\n";

fn client(endpoint: &str, phone: &str) -> WhatsAppClient {
    WhatsAppClient::new(
        ConnectionConfig::new(TOKEN, phone, "v27.0")
            .base_url(endpoint)
            .timeout(Duration::from_secs(3)),
    )
    .unwrap()
}

struct Observed {
    method: Method,
    target: String,
    content_type: String,
    bytes: Bytes,
}

struct Server {
    endpoint: String,
    requests: Arc<Mutex<Vec<Observed>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    async fn start(respond: impl Fn(&str, usize) -> Response + Send + Sync + 'static) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let address = endpoint.clone();
        let respond = Arc::new(respond);
        let router = Router::new().fallback(move |request: Request| {
            let respond = respond.clone();
            let seen = seen.clone();
            let address = address.clone();
            async move {
                let (parts, body) = request.into_parts();
                assert_eq!(parts.headers["authorization"], format!("Bearer {TOKEN}"));
                let bytes = to_bytes(body, 1024 * 1024).await.unwrap();
                let mut seen = seen.lock().unwrap();
                let index = seen.len();
                seen.push(Observed {
                    method: parts.method,
                    target: parts.uri.to_string(),
                    content_type: parts
                        .headers
                        .get("content-type")
                        .and_then(|header| header.to_str().ok())
                        .unwrap_or_default()
                        .to_owned(),
                    bytes,
                });
                respond(&address, index)
            }
        });
        let task = tokio::spawn(async move {
            laravel::axum::serve(listener, router).await.unwrap();
        });
        Self {
            endpoint,
            requests,
            task,
        }
    }

    fn client(&self) -> WhatsAppClient {
        client(&self.endpoint, PHONE)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn id() -> MediaId {
    MediaId::new("888").unwrap()
}

fn metadata(url: String, size: Option<u64>, sha256: Option<String>) -> Response {
    Json(json!({
        "id": "888",
        "messaging_product": "whatsapp",
        "url": url,
        "file_size": size.map(|size| size.to_string()),
        "mime_type": "application/pdf",
        "sha256": sha256,
    }))
    .into_response()
}

fn chunks<const N: usize>(parts: [&'static [u8]; N]) -> Response {
    let stream =
        laravel::stream::iter(parts.map(|part| Ok::<_, Infallible>(Bytes::from_static(part))));
    Body::from_stream(stream).into_response()
}

#[laravel::test]
async fn native_file_and_standalone_bytes_encode_multipart() {
    let server = Server::start(|_, _| Json(json!({"id": "888"})).into_response()).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test report.pdf");
    tokio::fs::write(&path, PDF).await.unwrap();
    let app = laravel::Application::configure()
        .replace_env(laravel::config::Env::default())
        .create();
    app.scope(async || {
        let media = server.client().media().upload_file(&path).await.unwrap();
        assert_eq!(media.id, id());
    })
    .await;
    let media = server
        .client()
        .media()
        .upload_bytes(PDF, "test report.pdf", "application/pdf")
        .await
        .unwrap();
    assert_eq!(media.id, id());
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests.iter() {
        assert_eq!(request.method, Method::POST);
        assert_eq!(request.target, "/v27.0/777/media");
        let boundary = request
            .content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let body = std::str::from_utf8(&request.bytes).unwrap();
        assert!(body.starts_with(&format!("--{boundary}\r\n")));
        assert!(body.contains("name=\"messaging_product\"\r\n\r\nwhatsapp"));
        assert!(body.contains("name=\"type\"\r\n\r\napplication/pdf"));
        assert!(body.contains("name=\"file\"; filename=\"test report.pdf\""));
        assert!(body.contains("Content-Type: application/pdf\r\n\r\n%PDF-1.7"));
        assert!(body.contains(&format!("\r\n--{boundary}--")));
    }
}

#[laravel::test]
async fn refreshes_once_and_writes_a_verified_file_using_the_connection_token() {
    let server = Server::start(|base, index| match index {
        0 => metadata(format!("{base}/expired"), Some(PDF.len() as u64), None),
        1 => StatusCode::NOT_FOUND.into_response(),
        2 => metadata(
            format!("{base}/fresh?ticket=sensitive"),
            Some(PDF.len() as u64),
            Some(base64::engine::general_purpose::STANDARD.encode(Sha256::digest(PDF))),
        ),
        3 => chunks([&PDF[..4], &PDF[4..]]),
        _ => panic!("download requested more than one refresh"),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.pdf");
    let metadata = server
        .client()
        .media()
        .download_to(&id(), &path)
        .await
        .unwrap();
    assert_eq!(metadata.id, id());
    assert_eq!(metadata.mime_type.as_deref(), Some("application/pdf"));
    assert_eq!(metadata.file_size, Some(PDF.len() as u64));
    assert_eq!(metadata.messaging_product.as_deref(), Some("whatsapp"));
    assert!(!format!("{:?}", metadata.url).contains("sensitive"));
    assert_eq!(tokio::fs::read(path).await.unwrap(), PDF);
    let requests = server.requests.lock().unwrap();
    assert!(requests.iter().all(|request| request.method == Method::GET));
    assert_eq!(
        requests
            .iter()
            .map(|request| request.target.as_str())
            .collect::<Vec<_>>(),
        [
            "/v27.0/888?phone_number_id=777",
            "/expired",
            "/v27.0/888?phone_number_id=777",
            "/fresh?ticket=sensitive"
        ],
    );
}

#[laravel::test]
async fn enforces_chunked_limits_and_removes_a_partially_written_file() {
    let server = Server::start(|base, index| match index {
        0 => metadata(format!("{base}/chunked"), None, None),
        1 => chunks([b"12", b"345"]),
        _ => unreachable!(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oversize");
    let app = laravel::Application::configure()
        .replace_env(laravel::config::Env::default())
        .create();
    let result = app
        .scope(async || {
            server
                .client()
                .media()
                .with_download_limit(3)
                .download_to(&id(), &path)
                .await
        })
        .await;
    assert!(matches!(
        failure(result, MediaOperation::Download),
        Error::MediaSize { limit: 3 }
    ));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
}

#[laravel::test]
async fn destination_created_during_the_transfer_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("created-by-another-writer.pdf");
    let concurrent = path.clone();
    let server = Server::start(move |base, index| match index {
        0 => metadata(format!("{base}/content"), Some(PDF.len() as u64), None),
        1 => {
            std::fs::write(&concurrent, b"another writer").unwrap();
            chunks([PDF])
        }
        _ => unreachable!(),
    })
    .await;
    let result = server.client().media().download_to(&id(), &path).await;
    assert!(matches!(result, Err(Error::UnsafeMediaDestination)));
    assert_eq!(tokio::fs::read(path).await.unwrap(), b"another writer");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[laravel::test]
async fn admits_only_the_meta_attachment_endpoint_in_production() {
    use laravel::http::client as http;
    let app = laravel::Application::configure()
        .replace_env(laravel::config::Env::default())
        .create();
    app.scope(async || {
        let graph = "https://graph.facebook.com";
        let mut sequence = http::sequence();
        for invalid in [
            "http://lookaside.fbsbx.com/whatsapp_business/attachments/?mid=888",
            "https://lookaside.fbsbx.com.example/whatsapp_business/attachments/?mid=888",
            "https://lookaside.fbsbx.com:444/whatsapp_business/attachments/?mid=888",
            "https://user:password@lookaside.fbsbx.com/whatsapp_business/attachments/",
            "https://lookaside.fbsbx.com/other/path",
            "http://127.0.0.1:8888/whatsapp_business/attachments/",
        ] {
            sequence = sequence.push(json!({"id":"888", "url":invalid}));
        }
        let fake = http::fake()
            .with(
                "https://graph.facebook.com/v27.0/888?phone_number_id=777",
                sequence,
            )
            .prevent_stray_requests();
        let client = client(graph, PHONE);
        for _ in 0..6 {
            assert!(matches!(
                failure(
                    client.media().download(&id()).await,
                    MediaOperation::Retrieve
                ),
                Error::UnsafeMediaUrl
            ));
        }
        assert_eq!(fake.sent().len(), 6);
    })
    .await;
}

#[laravel::test]
async fn rejects_mismatched_checksum_without_overwriting_or_leaving_a_file() {
    let server = Server::start(|base, index| match index {
        0 => metadata(format!("{base}/bytes"), Some(3), Some("00".repeat(32))),
        1 => chunks([b"123"]),
        _ => unreachable!(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("requested.pdf");
    tokio::fs::write(&path, b"existing").await.unwrap();
    let result = server.client().media().download_to(&id(), &path).await;
    assert!(matches!(result, Err(Error::UnsafeMediaDestination)));
    assert_eq!(tokio::fs::read(&path).await.unwrap(), b"existing");
    assert!(server.requests.lock().unwrap().is_empty());
    tokio::fs::remove_file(&path).await.unwrap();
    let result = server.client().media().download_to(&id(), &path).await;
    assert!(matches!(
        failure(result, MediaOperation::Download),
        Error::MediaIntegrity
    ));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[laravel::test]
async fn rejects_unsafe_content_destination_and_never_follows_redirects() {
    let untrusted = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("http://{}/private", untrusted.local_addr().unwrap());
    let server = Server::start(move |base, index| match index {
        0 => metadata(target.clone(), None, None),
        1 => metadata(format!("{base}/redirect"), None, None),
        2 => (
            StatusCode::TEMPORARY_REDIRECT,
            [("location", target.as_str())],
        )
            .into_response(),
        _ => panic!("followed a redirect"),
    })
    .await;
    let client = server.client();
    let result = client.media().download(&id()).await;
    assert!(matches!(
        failure(result, MediaOperation::Retrieve),
        Error::UnsafeMediaUrl
    ));
    let result = client.media().download(&id()).await;
    assert!(matches!(
        failure(result, MediaOperation::Download),
        Error::UnsafeMediaUrl
    ));
    assert_eq!(server.requests.lock().unwrap().len(), 3);
    let listener = untrusted.into_std().unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[laravel::test]
async fn repeated_content_not_found_keeps_the_redacted_remote_error() {
    let server = Server::start(|base, index| match index {
        0 | 2 => metadata(format!("{base}/expired"), None, None),
        1 | 3 => (StatusCode::NOT_FOUND, Json(json!({
            "error": {"code": 100, "message": format!("echo {TOKEN}"), "error_data": {"echo": TOKEN}}
        }))).into_response(),
        _ => panic!("unexpected request"),
    }).await;
    let source = failure(
        server.client().media().download(&id()).await,
        MediaOperation::Download,
    );
    assert!(matches!(source, Error::ExpiredMediaUrl { .. }));
    let meta = source.meta_error().unwrap();
    assert_eq!(meta.status, 404);
    assert_eq!(meta.code, Some(100));
    assert_eq!(meta.details.as_ref().unwrap()["echo"], "[redacted]");
    assert!(!format!("{source:?} {source}").contains(TOKEN));
}

#[laravel::test]
async fn validates_upload_sizes_types_names_and_webp_sticker_kind_before_transport() {
    let server = Server::start(|_, _| Json(json!({"id": "888"})).into_response()).await;
    let client = server.client();
    let media = client.media();
    assert!(matches!(
        media.upload_bytes(PDF, "report.html", "text/html").await,
        Err(Error::UnsupportedMediaType)
    ));
    assert!(matches!(
        media
            .upload_bytes(PDF, "../report.pdf", "application/pdf")
            .await,
        Err(Error::MediaInput)
    ));
    assert!(matches!(
        media
            .upload_bytes(Vec::new(), "report.pdf", "application/pdf")
            .await,
        Err(Error::MediaSize { .. })
    ));
    assert!(matches!(
        media.upload_sticker_bytes(PDF, "fake.webp").await,
        Err(Error::UnsupportedMediaType)
    ));
    let mut sticker = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0".to_vec();
    sticker.resize(100 * 1024 + 1, 0);
    assert!(matches!(
        media
            .upload_sticker_bytes(sticker.clone(), "static.webp")
            .await,
        Err(Error::MediaSize { limit: 102_400 })
    ));
    assert!(server.requests.lock().unwrap().is_empty());
    sticker[20] = 2;
    assert_eq!(
        media
            .upload_sticker_bytes(sticker, "animated.webp")
            .await
            .unwrap()
            .id,
        id()
    );
}

#[laravel::test]
async fn enforces_metadata_and_header_limits_before_consuming_content() {
    let server = Server::start(|base, index| match index {
        0 => metadata(format!("{base}/large"), Some(100), None),
        1 => metadata(format!("{base}/large"), None, None),
        2 => ([("content-length", "5")], "12345").into_response(),
        _ => unreachable!(),
    })
    .await;
    let client = server.client();
    let media = client.media().with_download_limit(4);
    assert!(matches!(
        failure(media.download(&id()).await, MediaOperation::Download),
        Error::MediaSize { limit: 4 }
    ));
    assert_eq!(server.requests.lock().unwrap().len(), 1);
    assert!(matches!(
        failure(media.download(&id()).await, MediaOperation::Download),
        Error::MediaSize { limit: 4 }
    ));
    assert_eq!(server.requests.lock().unwrap().len(), 3);
}

fn failure<T>(result: Result<T, Error>, expected: MediaOperation) -> Error {
    match result {
        Err(Error::Media { operation, source }) if operation == expected => *source,
        Err(other) => panic!("unexpected error: {other:?}"),
        Ok(_) => panic!("expected an error"),
    }
}

#[cfg(feature = "testing")]
#[laravel::test]
async fn laravel_fake_keeps_media_within_the_application_and_the_receiving_phone() {
    use whatsapp_for_laravel_rust::testing;
    for contents in [b"first application".as_slice(), b"separate application"] {
        let app = laravel::Application::configure()
            .replace_env(laravel::config::Env::default())
            .create();
        app.scope(async || {
            let fake = testing::fake();
            let owner = client("https://graph.facebook.com", PHONE);
            let other = client("https://graph.facebook.com", "778");
            let media = owner.media();
            let first = MediaId::new("1").unwrap();
            assert!(media.retrieve(&first).await.is_err());
            let uploaded = media
                .upload_bytes(
                    Bytes::copy_from_slice(contents),
                    "invoice.pdf",
                    "application/pdf",
                )
                .await
                .unwrap();
            assert_eq!(uploaded.id, first);
            assert_eq!(
                uploaded.id.owner_phone_number_id(),
                Some(owner.phone_number_id())
            );
            let serialized = serde_json::to_string(&uploaded.id).unwrap();
            assert_eq!(serialized, "\"1\"");
            let bare: MediaId = serde_json::from_str(&serialized).unwrap();
            assert_eq!(bare, uploaded.id);
            assert!(bare.owner_phone_number_id().is_none());
            fake.assert_media_uploaded(|upload| {
                upload.filename() == "invoice.pdf"
                    && upload.mime_type() == "application/pdf"
                    && upload.phone_number_id().as_str() == PHONE
                    && upload.size() == contents.len()
            });
            fake.assert_nothing_sent();
            assert!(matches!(
                other.media().retrieve(&uploaded.id).await,
                Err(Error::WrongPhoneNumber)
            ));
            assert!(matches!(
                other.media().delete(&uploaded.id).await,
                Err(Error::WrongPhoneNumber)
            ));
            assert!(other.media().retrieve(&bare).await.is_err());
            assert!(other.media().delete(&bare).await.is_err());
            assert_eq!(media.download(&uploaded.id).await.unwrap().bytes, contents);
            assert!(media.delete(&uploaded.id).await.unwrap().success);
            assert!(media.retrieve(&uploaded.id).await.is_err());
        })
        .await;
    }
}
