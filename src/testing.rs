//! Application-scoped WhatsApp assertions backed by Laravel's native HTTP fake.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::http::{Method, client};
use serde_json::{Value, json};

/// Installs a fake for the default Meta Graph endpoint in the current Laravel application.
///
/// Use a fresh Laravel application per concurrent test. The fake blocks unmatched HTTP requests
/// within its scope. For a custom base URL or failure responses, use Laravel's HTTP fake directly.
///
/// # Panics
///
/// Panics outside an active Laravel application scope, as Laravel's HTTP fake does.
pub fn fake() -> WhatsAppFake {
    let sequence = AtomicU64::new(1);
    let http = client::fake()
        .with(
            "https://graph.facebook.com/*/messages",
            move |request: &client::Request| {
                if request.method() != Method::POST {
                    return client::response().status(405);
                }
                let data = request.data();
                if data["status"] == "read" {
                    return client::response().json(json!({ "success": true }));
                }
                let id = sequence.fetch_add(1, Ordering::Relaxed);
                client::response().json(json!({
                    "messaging_product": "whatsapp",
                    "messages": [{ "id": format!("wamid.fake-{id}") }]
                }))
            },
        )
        .prevent_stray_requests();
    WhatsAppFake { http }
}

/// Assertions against WhatsApp send requests observed by a Laravel HTTP fake.
pub struct WhatsAppFake {
    http: client::HttpFake,
}

impl WhatsAppFake {
    /// Returns the observed send requests without HTTP headers or credentials.
    pub fn sent(&self) -> Vec<SentMessage> {
        self.http
            .sent()
            .into_iter()
            .filter_map(|request| {
                if request.method() != Method::POST || !request.url().ends_with("/messages") {
                    return None;
                }
                let body = request.data();
                if body["messaging_product"] != "whatsapp" || body["type"].as_str().is_none() {
                    return None;
                }
                let recipient = body
                    .get("to")
                    .or_else(|| body.get("recipient"))?
                    .as_str()?
                    .to_owned();
                Some(SentMessage { recipient, body })
            })
            .collect()
    }

    /// Asserts a message was sent to an address and matches the predicate.
    #[track_caller]
    pub fn assert_sent_to(
        &self,
        recipient: impl AsRef<str>,
        predicate: impl Fn(&SentMessage) -> bool,
    ) {
        assert!(
            self.sent()
                .iter()
                .any(|message| message.recipient() == recipient.as_ref() && predicate(message)),
            "no WhatsApp message matched the recipient and predicate"
        );
    }

    /// Asserts at least one message used the given template.
    #[track_caller]
    pub fn assert_sent_template(&self, name: &str) {
        assert!(
            self.sent().iter().any(|message| message.is_template(name)),
            "no WhatsApp message matched the template"
        );
    }

    /// Asserts the number of sends. Read receipts are excluded.
    #[track_caller]
    pub fn assert_sent_count(&self, count: usize) {
        assert_eq!(
            self.sent().len(),
            count,
            "unexpected number of WhatsApp messages"
        );
    }

    /// Asserts no WhatsApp send was recorded.
    #[track_caller]
    pub fn assert_nothing_sent(&self) {
        self.assert_sent_count(0);
    }
}

/// A recorded WhatsApp send available to test assertions.
pub struct SentMessage {
    recipient: String,
    body: Value,
}

impl SentMessage {
    /// Returns the recipient address used for this message.
    pub fn recipient(&self) -> &str {
        &self.recipient
    }

    /// Whether the message was sent with the given template name.
    pub fn is_template(&self, name: &str) -> bool {
        self.body["type"] == "template" && self.body["template"]["name"] == name
    }

    /// Returns the body of a text message, if present.
    pub fn text(&self) -> Option<&str> {
        self.body["text"]["body"].as_str()
    }

    /// Returns the Graph request body for assertions on any supported field.
    pub fn payload(&self) -> &Value {
        &self.body
    }
}
