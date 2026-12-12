use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::WebhookEvent;
use super::payload::{decode_message, decode_status, unknown};
use crate::MessageId;
use crate::events::{Contact, WebhookMetadata};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EventKind {
    Message,
    Status,
    Unknown,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct NormalizedEvent {
    pub(super) object: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) time: Option<u64>,
    pub(super) field: Option<String>,
    pub(crate) metadata: WebhookMetadata,
    pub(super) contacts: Arc<[Contact]>,
    pub(crate) kind: EventKind,
    pub(crate) raw: Value,
}

impl NormalizedEvent {
    pub(crate) fn decode(self) -> WebhookEvent {
        match self.kind {
            EventKind::Message => decode_message(self.metadata, self.contacts, self.raw),
            EventKind::Status => {
                decode_status(&self.object, self.metadata, self.contacts, self.raw)
            }
            EventKind::Unknown => {
                if let Some(account) = &self.metadata.business_account_id
                    && let Some(field) = &self.field
                    && let Some(change) =
                        super::management::decode(account, self.time, field, &self.raw)
                {
                    return change;
                }
                unknown(self.object, self.field, self.metadata, self.raw)
            }
        }
    }

    #[cfg(feature = "durable-inbox")]
    pub(crate) fn idempotency_key(&self) -> String {
        let id = self.raw["id"]
            .as_str()
            .and_then(|id| MessageId::new(id).ok());
        match (self.kind, id) {
            (EventKind::Message, Some(id)) => return message_key(&self.metadata, &id),
            (EventKind::Status, Some(id)) => {
                if let Some(status) = self.raw["status"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    && let Some(timestamp) = self.raw["timestamp"]
                        .as_str()
                        .and_then(|value| value.parse::<i64>().ok())
                {
                    return fingerprint(
                        &self.metadata,
                        json!([
                            "status",
                            id.as_str(),
                            status,
                            timestamp,
                            self.raw["recipient_participant_id"],
                            self.raw["errors"]
                                .get(0)
                                .and_then(|error| error["code"].as_u64())
                        ]),
                    );
                }
            }
            (EventKind::Unknown, _) if self.time.is_some() => {
                return fingerprint(
                    &self.metadata,
                    json!(["change", self.object, self.field, self.time, self.raw]),
                );
            }
            _ => {}
        }
        fingerprint(
            &self.metadata,
            json!(["fallback", self.kind, self.object, self.field, self.raw]),
        )
    }
}

pub(crate) fn message_key(metadata: &WebhookMetadata, id: &MessageId) -> String {
    fingerprint(metadata, json!(["message", id.as_str()]))
}

fn fingerprint(metadata: &WebhookMetadata, identity: Value) -> String {
    let envelope = json!([
        metadata.business_account_id,
        metadata.phone_number_id,
        identity
    ]);
    let mut hash = Sha256::new();
    hash.update(b"whatsapp-webhook-v1:");
    // Explicit sorting preserves the identity when an app enables serde_json's preserve_order.
    hash.update(serde_json::to_vec(&canonicalize(envelope)).expect("JSON values serialize"));
    format!("v1:{}", hex::encode(hash.finalize()))
}

fn canonicalize(value: Value) -> Value {
    match value {
        Value::Array(values) => Value::Array(values.into_iter().map(canonicalize).collect()),
        Value::Object(values) => {
            let mut entries: Vec<_> = values.into_iter().collect();
            entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, canonicalize(value)))
                    .collect(),
            )
        }
        scalar => scalar,
    }
}
