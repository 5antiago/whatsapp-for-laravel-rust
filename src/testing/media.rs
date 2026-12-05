use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use laravel::axum::body::Bytes;
use laravel::http::{Method, client};
use serde_json::json;
use sha2::{Digest, Sha256};
use url::Url;

use super::WhatsAppFake;
use crate::PhoneNumberId;

const GRAPH: &str = "https://graph.facebook.com";
const CONTENT: &str = "https://lookaside.fbsbx.com/whatsapp_business/attachments/";

#[derive(Default)]
struct Store {
    sequence: u64,
    files: HashMap<String, StoredFile>,
}

struct StoredFile {
    phone: String,
    mime_type: String,
    bytes: Bytes,
}

pub(super) fn register(http: client::HttpFake) -> client::HttpFake {
    let store = Arc::new(Mutex::new(Store::default()));
    let uploads = store.clone();
    let resources = store.clone();
    http.with(
        "https://graph.facebook.com/*/media",
        move |request: &client::Request| {
            let Some((phone, file)) = upload(request) else {
                return client::response().status(400);
            };
            let mut store = uploads.lock().expect("media fake store lock");
            store.sequence += 1;
            let id = store.sequence.to_string();
            store.files.insert(
                id.clone(),
                StoredFile {
                    phone: phone.as_str().to_owned(),
                    mime_type: file.content_type().to_owned(),
                    bytes: Bytes::copy_from_slice(file.contents()),
                },
            );
            client::response().json(json!({ "id": id }))
        },
    )
    .with(
        "https://graph.facebook.com/*?phone_number_id=*",
        move |request: &client::Request| {
            let url = Url::parse(request.url()).expect("HTTP fake URL is parsed");
            let id = url.path().rsplit('/').next().unwrap_or_default();
            let phone = query(&url, "phone_number_id");
            let mut store = resources.lock().expect("media fake store lock");
            let Some(file) = store
                .files
                .get(id)
                .filter(|file| phone.as_deref() == Some(&file.phone))
            else {
                return missing();
            };
            match *request.method() {
                Method::GET => client::response().json(json!({
                    "id": id,
                    "messaging_product": "whatsapp",
                    "url": format!("{CONTENT}?mid={id}"),
                    "mime_type": file.mime_type,
                    "file_size": file.bytes.len(),
                    "sha256": hex::encode(Sha256::digest(&file.bytes)),
                })),
                Method::DELETE => {
                    store.files.remove(id);
                    client::response().json(json!({ "success": true }))
                }
                _ => client::response().status(405),
            }
        },
    )
    .with(
        "https://lookaside.fbsbx.com/whatsapp_business/attachments/*",
        move |request: &client::Request| {
            if request.method() != Method::GET {
                return client::response().status(405);
            }
            let url = Url::parse(request.url()).expect("HTTP fake URL is parsed");
            let store = store.lock().expect("media fake store lock");
            query(&url, "mid")
                .and_then(|id| store.files.get(&id))
                .map_or_else(missing, |file| {
                    client::response()
                        .header("content-type", &file.mime_type)
                        .body(file.bytes.clone())
                })
        },
    )
}

fn query(url: &Url, field: &str) -> Option<String> {
    url.query_pairs()
        .find(|(name, _)| name == field)
        .map(|(_, value)| value.into_owned())
}

fn upload(request: &client::Request) -> Option<(PhoneNumberId, &client::SentFile)> {
    if request.method() != Method::POST || request.data()["messaging_product"] != "whatsapp" {
        return None;
    }
    let path = request.url().strip_prefix(GRAPH)?.strip_suffix("/media")?;
    let phone = PhoneNumberId::new(path.rsplit('/').next()?).ok()?;
    let file = request.files().iter().find(|file| file.name() == "file")?;
    Some((phone, file))
}

fn missing() -> client::FakeResponse {
    client::response().status(404).json(json!({
        "error": { "code": 100, "message": "Media does not belong to this phone or was removed" }
    }))
}

impl WhatsAppFake {
    /// Returns recorded media uploads without their content, request headers, or credentials.
    pub fn media_uploads(&self) -> Vec<SentMediaUpload> {
        self.http
            .sent()
            .iter()
            .filter_map(upload)
            .map(|(phone_number_id, file)| SentMediaUpload {
                phone_number_id,
                filename: file.file_name().to_owned(),
                mime_type: file.content_type().to_owned(),
                size: file.contents().len(),
            })
            .collect()
    }

    /// Asserts at least one captured upload matched the predicate.
    #[track_caller]
    pub fn assert_media_uploaded(&self, predicate: impl Fn(&SentMediaUpload) -> bool) {
        assert!(
            self.media_uploads().iter().any(predicate),
            "no WhatsApp media upload matched the predicate"
        );
    }
}

/// Recorded multipart upload metadata. Treat filenames as potentially sensitive.
pub struct SentMediaUpload {
    phone_number_id: PhoneNumberId,
    filename: String,
    mime_type: String,
    size: usize,
}

impl SentMediaUpload {
    /// Returns the phone that owns the upload.
    pub fn phone_number_id(&self) -> &PhoneNumberId {
        &self.phone_number_id
    }

    /// Returns the multipart filename.
    pub fn filename(&self) -> &str {
        &self.filename
    }

    /// Returns the MIME type of the upload.
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// Returns the number of bytes in the attachment.
    pub fn size(&self) -> usize {
        self.size
    }
}
