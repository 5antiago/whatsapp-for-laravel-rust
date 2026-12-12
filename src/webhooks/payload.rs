use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::normalized::{EventKind, NormalizedEvent};
use super::{MAX_BODY_BYTES, signature::Signature};
use crate::events::{
    Contact, IncomingMessage, MessageDelivered, MessageFailed, MessageRead, MessageReceived,
    MessageSent, StatusUpdate, UnknownMessageReceived, UnknownWebhookReceived, WebhookMetadata,
};
use crate::{BusinessAccountId, Error, PhoneNumberId};

/// An event decoded from an authenticated webhook.
#[non_exhaustive]
pub enum WebhookEvent {
    /// A supported incoming individual message.
    Received(MessageReceived),
    /// An outgoing message sent by Meta.
    Sent(MessageSent),
    /// Delivery to a recipient device.
    Delivered(MessageDelivered),
    /// A recipient read the outgoing message.
    Read(MessageRead),
    /// The outgoing message failed.
    Failed(MessageFailed),
    /// Dispatches [crate::events::TemplateStatusUpdated].
    TemplateStatusUpdated(crate::events::TemplateStatusUpdated),
    /// Dispatches [crate::events::TemplateQualityUpdated].
    TemplateQualityUpdated(crate::events::TemplateQualityUpdated),
    /// Dispatches [crate::events::TemplateCategoryUpdated].
    TemplateCategoryUpdated(crate::events::TemplateCategoryUpdated),
    /// Dispatches [crate::events::TemplateComponentsUpdated].
    TemplateComponentsUpdated(crate::events::TemplateComponentsUpdated),
    /// Dispatches [crate::events::AccountUpdated].
    AccountUpdated(crate::events::AccountUpdated),
    /// Dispatches [crate::events::BusinessCapabilityUpdated].
    BusinessCapabilityUpdated(crate::events::BusinessCapabilityUpdated),
    /// Dispatches [crate::events::PhoneNumberQualityUpdated].
    PhoneNumberQualityUpdated(crate::events::PhoneNumberQualityUpdated),
    /// Dispatches [crate::events::FlowUpdated].
    FlowUpdated(crate::events::FlowUpdated),
    /// An unrecognized or unsupported incoming message.
    UnknownMessage(UnknownMessageReceived),
    /// An unrecognized change, envelope object, status, or malformed item.
    UnknownWebhook(UnknownWebhookReceived),
}

impl WebhookEvent {
    /// Dispatches this event and awaits Laravel's native listener chain.
    ///
    /// Call from an active Laravel application scope.
    pub async fn dispatch(self) -> laravel::Result<()> {
        if laravel::context::Context::current().is_none() {
            return Err(Error::ApplicationScope.into());
        }
        let account = match &self {
            Self::TemplateStatusUpdated(change) => Some(&change.business_account_id),
            Self::TemplateQualityUpdated(change) => Some(&change.business_account_id),
            Self::TemplateCategoryUpdated(change) => Some(&change.business_account_id),
            Self::TemplateComponentsUpdated(change) => Some(&change.business_account_id),
            Self::AccountUpdated(change) => Some(&change.business_account_id),
            Self::BusinessCapabilityUpdated(change) => Some(&change.business_account_id),
            Self::PhoneNumberQualityUpdated(change) => Some(&change.business_account_id),
            Self::FlowUpdated(change) => Some(&change.business_account_id),
            _ => None,
        };
        if let Some(account) = account
            && !crate::whatsapp_connections()
                .await?
                .accepts_account(account)
        {
            return Err(Error::WrongBusinessAccount.into());
        }
        match self {
            Self::TemplateStatusUpdated(event) => {
                metrics::counter!("whatsapp.templates.status_updates").increment(1);
                event.dispatch().await
            }
            Self::TemplateQualityUpdated(event) => event.dispatch().await,
            Self::TemplateCategoryUpdated(event) => event.dispatch().await,
            Self::TemplateComponentsUpdated(event) => event.dispatch().await,
            Self::AccountUpdated(event) => event.dispatch().await,
            Self::BusinessCapabilityUpdated(event) => event.dispatch().await,
            Self::PhoneNumberQualityUpdated(event) => event.dispatch().await,
            Self::FlowUpdated(event) => event.dispatch().await,

            Self::Received(event) => {
                if event.message.order().is_some() {
                    metrics::counter!("whatsapp.orders.received").increment(1);
                }
                event.dispatch().await
            }
            Self::Sent(event) => event.dispatch().await,
            Self::Delivered(event) => event.dispatch().await,
            Self::Read(event) => event.dispatch().await,
            Self::Failed(event) => event.dispatch().await,
            Self::UnknownMessage(event) => event.dispatch().await,
            Self::UnknownWebhook(event) => event.dispatch().await,
        }
    }
}

/// A size-limited, HMAC-authenticated webhook batch.
pub struct VerifiedWebhook {
    events: Vec<NormalizedEvent>,
}

impl VerifiedWebhook {
    /// Verifies Meta's signature header against the original request bytes, then decodes the batch.
    ///
    /// Use this when an application supplies its own webhook route or acknowledgement strategy.
    /// A custom route must apply its own streaming body limit before collecting bytes.
    pub fn from_signed_body(
        app_secret: &str,
        signature_header: &str,
        body: &[u8],
    ) -> Result<Self, Error> {
        if body.len() > MAX_BODY_BYTES {
            return Err(Error::WebhookBodyTooLarge);
        }
        Signature::parse(signature_header)?.verify(app_secret, body)?;
        Self::parse_authenticated(body, usize::MAX)
    }

    /// Returns the decoded events for application-specific processing.
    pub fn into_events(self) -> impl Iterator<Item = WebhookEvent> {
        self.events.into_iter().map(NormalizedEvent::decode)
    }

    /// Dispatches the batch in traversal order and stops on the first listener error.
    ///
    /// If Meta replays a batch, earlier successfully dispatched events can run again.
    /// Use idempotent listeners or deduplicate events in durable application storage.
    pub async fn dispatch(self) -> laravel::Result<()> {
        for event in self.into_events() {
            event.dispatch().await?;
        }
        Ok(())
    }

    #[cfg(any(feature = "queue", feature = "delivery-tracking"))]
    pub(crate) fn into_normalized(self) -> Vec<NormalizedEvent> {
        self.events
    }

    pub(super) fn parse_authenticated(body: &[u8], event_limit: usize) -> Result<Self, Error> {
        let raw: Value = serde_json::from_slice(body).map_err(|_| Error::InvalidWebhookPayload)?;
        let object = raw
            .get("object")
            .and_then(Value::as_str)
            .filter(|object| !object.is_empty())
            .ok_or(Error::InvalidWebhookPayload)?;
        let entries = raw
            .get("entry")
            .and_then(Value::as_array)
            .ok_or(Error::InvalidWebhookPayload)?;
        let mut events = Vec::new();
        if object != "whatsapp_business_account" {
            events.push(normalize_unknown(
                object.to_owned(),
                None,
                metadata(None, &Value::Null),
                raw,
            ));
            return Ok(Self { events });
        }

        for entry in entries {
            let account = read::<BusinessAccountId>(entry.get("id"));
            let Some(changes) = entry.get("changes").and_then(Value::as_array) else {
                check_event_capacity(events.len(), 1, event_limit)?;
                events.push(normalize_unknown(
                    object.to_owned(),
                    None,
                    metadata(account, &Value::Null),
                    entry.clone(),
                ));
                continue;
            };
            for change in changes {
                decode_change(
                    object,
                    account.clone(),
                    entry["time"].as_u64(),
                    change,
                    &mut events,
                    event_limit,
                )?;
            }
        }
        Ok(Self { events })
    }
}

fn read<T: for<'de> Deserialize<'de>>(value: Option<&Value>) -> Option<T> {
    serde_json::from_value(value?.clone()).ok()
}

fn metadata(business_account_id: Option<BusinessAccountId>, value: &Value) -> WebhookMetadata {
    WebhookMetadata {
        business_account_id,
        phone_number_id: read::<PhoneNumberId>(value.get("phone_number_id")),
        display_phone_number: read(value.get("display_phone_number")),
    }
}

fn normalize_unknown(
    object: String,
    field: Option<String>,
    metadata: WebhookMetadata,
    raw: Value,
) -> NormalizedEvent {
    NormalizedEvent {
        object,
        field,
        metadata,
        contacts: Arc::default(),
        time: None,
        kind: EventKind::Unknown,
        raw,
    }
}

pub(super) fn unknown(
    object: String,
    field: Option<String>,
    metadata: WebhookMetadata,
    raw: Value,
) -> WebhookEvent {
    WebhookEvent::UnknownWebhook(UnknownWebhookReceived {
        object,
        field,
        metadata,
        raw,
    })
}

fn decode_change(
    object: &str,
    account: Option<BusinessAccountId>,
    time: Option<u64>,
    change: &Value,
    events: &mut Vec<NormalizedEvent>,
    event_limit: usize,
) -> Result<(), Error> {
    let field = change.get("field").and_then(Value::as_str);
    let value = &change["value"];
    let metadata = metadata(account, &value["metadata"]);
    let messages = value.get("messages").and_then(Value::as_array);
    let statuses = value.get("statuses").and_then(Value::as_array);
    if field != Some("messages") || messages.is_none() && statuses.is_none() {
        check_event_capacity(events.len(), 1, event_limit)?;
        let mut normalized = normalize_unknown(
            object.to_owned(),
            field.map(str::to_owned),
            metadata,
            change.clone(),
        );
        if let (Some(account), Some(field)) = (&normalized.metadata.business_account_id, field)
            && super::management::decode(account, time, field, change).is_some()
        {
            normalized.time = time;
        }
        events.push(normalized);
        return Ok(());
    }
    let item_count = messages.map_or(0, Vec::len) + statuses.map_or(0, Vec::len);
    let retain_change = value.get("messages").is_some() && messages.is_none()
        || value.get("statuses").is_some() && statuses.is_none()
        || item_count == 0;
    check_event_capacity(
        events.len(),
        item_count + usize::from(retain_change),
        event_limit,
    )?;
    let contacts: Arc<[Contact]> = value
        .get("contacts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|contact| read(Some(contact)))
        .collect();

    for (kind, items) in [
        (EventKind::Message, messages),
        (EventKind::Status, statuses),
    ] {
        events.extend(items.into_iter().flatten().map(|raw| NormalizedEvent {
            object: object.to_owned(),
            field: Some("messages".to_owned()),
            metadata: metadata.clone(),
            contacts: Arc::clone(&contacts),
            time: None,
            kind,
            raw: raw.clone(),
        }));
    }

    if retain_change {
        events.push(normalize_unknown(
            object.to_owned(),
            Some("messages".to_owned()),
            metadata,
            change.clone(),
        ));
    }
    Ok(())
}

fn check_event_capacity(existing: usize, added: usize, limit: usize) -> Result<(), Error> {
    if existing.saturating_add(added) > limit {
        return Err(Error::WebhookProcessingLimit);
    }
    Ok(())
}

pub(super) fn decode_message(
    metadata: WebhookMetadata,
    contacts: Arc<[Contact]>,
    raw: Value,
) -> WebhookEvent {
    let message_type = raw.get("type").and_then(Value::as_str);
    if message_type.is_some()
        && raw.get("group_id").is_none()
        && let Ok(mut message) = IncomingMessage::from_raw(raw.clone())
        && message.sender().is_some()
    {
        if let Some(phone) = &metadata.phone_number_id {
            message.bind_media(phone);
        }
        if let Some(account) = &metadata.business_account_id {
            message.bind_catalog(account);
        }
        return WebhookEvent::Received(MessageReceived {
            metadata,
            contacts,
            message,
        });
    }
    WebhookEvent::UnknownMessage(UnknownMessageReceived {
        metadata,
        contacts,
        message_type: message_type.map(str::to_owned),
        raw,
    })
}

pub(super) fn decode_status(
    object: &str,
    metadata: WebhookMetadata,
    contacts: Arc<[Contact]>,
    raw: Value,
) -> WebhookEvent {
    if let Some(status) = read::<StatusUpdate>(Some(&raw)) {
        match raw.get("status").and_then(Value::as_str) {
            Some("sent") => {
                return WebhookEvent::Sent(MessageSent {
                    metadata,
                    contacts,
                    status,
                });
            }
            Some("delivered") => {
                return WebhookEvent::Delivered(MessageDelivered {
                    metadata,
                    contacts,
                    status,
                });
            }
            Some("read") => {
                return WebhookEvent::Read(MessageRead {
                    metadata,
                    contacts,
                    status,
                });
            }
            Some("failed") => {
                return WebhookEvent::Failed(MessageFailed {
                    metadata,
                    contacts,
                    status,
                });
            }
            _ => {}
        }
    }
    unknown(
        object.to_owned(),
        Some("messages".to_owned()),
        metadata,
        raw,
    )
}
