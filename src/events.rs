//! Native Laravel events emitted for authenticated WhatsApp webhooks.

use std::sync::Arc;

use laravel::event::Event;
use serde::Deserialize;
use serde_json::Value;

use crate::{
    BusinessAccountId, Error, MessageId, PhoneNumberId, Recipient, WhatsAppClient, WhatsAppId,
};

/// Account and receiving number metadata supplied in a webhook change.
#[derive(Clone)]
pub struct WebhookMetadata {
    /// The account ID reported for the entry, when present and valid.
    pub business_account_id: Option<BusinessAccountId>,
    /// The Meta business phone number ID reported for the change.
    pub phone_number_id: Option<PhoneNumberId>,
    /// The display number reported for the change.
    pub display_phone_number: Option<String>,
}

/// Contact information supplied with a webhook change.
#[derive(Clone, Deserialize)]
pub struct Contact {
    /// The contact's WhatsApp number, when available.
    pub wa_id: Option<WhatsAppId>,
    /// The contact's business-scoped user ID, when available.
    pub user_id: Option<WhatsAppId>,
    /// The contact's parent business-scoped ID, when available.
    pub parent_user_id: Option<WhatsAppId>,
    /// The profile disclosed by Meta.
    pub profile: Option<ContactProfile>,
}

/// Profile details disclosed for a contact.
#[derive(Clone, Deserialize)]
pub struct ContactProfile {
    /// The user's display name.
    pub name: Option<String>,
    /// The user's WhatsApp username.
    pub username: Option<String>,
}

/// The message quoted by an incoming message.
#[derive(Clone, Deserialize)]
pub struct IncomingReply {
    /// The identifier of the original message.
    pub id: Option<MessageId>,
    /// The WhatsApp ID of the original sender.
    pub from: Option<WhatsAppId>,
}

/// An incoming individual text message.
#[derive(Clone, Deserialize)]
pub struct IncomingMessage {
    /// Identifier which can be used to reply or mark the message as read.
    pub id: MessageId,
    /// WhatsApp sender number, when available.
    pub from: Option<WhatsAppId>,
    /// Business-scoped sender ID, when available.
    pub from_user_id: Option<WhatsAppId>,
    /// Parent business-scoped sender ID, when available.
    pub from_parent_user_id: Option<WhatsAppId>,
    /// Unix time in seconds encoded as a string by Meta.
    pub timestamp: String,
    /// Reply context when this message quotes another message.
    pub context: Option<IncomingReply>,
    text: IncomingText,
}

#[derive(Clone, Deserialize)]
struct IncomingText {
    body: String,
}

impl IncomingMessage {
    /// Returns the text content as received.
    pub fn text(&self) -> &str {
        &self.text.body
    }
}

/// A received individual WhatsApp text message.
#[derive(Clone, Event)]
pub struct MessageReceived {
    /// Metadata of the receiving account and business phone.
    pub metadata: WebhookMetadata,
    /// Contacts included in the same change.
    pub contacts: Arc<[Contact]>,
    /// The incoming message.
    pub message: IncomingMessage,
}

impl MessageReceived {
    /// Begins a contextual reply using the same business phone number as the incoming event.
    ///
    /// Give this method a client selected for the event's receiving number. The sender's
    /// international number is preferred when available, with the sender's scoped ID as fallback.
    pub fn reply(&self, client: &WhatsAppClient) -> Result<Recipient, Error> {
        if self.metadata.phone_number_id.as_ref() != Some(client.phone_number_id()) {
            return Err(Error::WrongPhoneNumber);
        }
        let sender = self
            .message
            .from
            .as_ref()
            .or(self.message.from_user_id.as_ref())
            .or(self.message.from_parent_user_id.as_ref())
            .ok_or(Error::InvalidMessage(
                "the incoming message has no reply address",
            ))?;
        Ok(client.to(sender).reply_to(&self.message.id))
    }
}

/// A delivery status record supplied by Meta.
#[derive(Clone, Deserialize)]
pub struct StatusUpdate {
    /// The original outgoing message ID.
    pub id: MessageId,
    /// Unix time in seconds encoded as a string by Meta.
    pub timestamp: String,
    /// The recipient WhatsApp number or group ID, when available.
    pub recipient_id: Option<WhatsAppId>,
    /// The business-scoped recipient ID, when available.
    pub recipient_user_id: Option<WhatsAppId>,
    /// The parent business-scoped recipient ID, when available.
    pub recipient_parent_user_id: Option<WhatsAppId>,
    /// Error details returned for a failed delivery.
    #[serde(default)]
    pub errors: Vec<DeliveryError>,
    /// Optional Meta pricing and conversation metadata.
    pub pricing: Option<Value>,
    /// Optional conversation metadata, depending on Graph version and message type.
    pub conversation: Option<Value>,
}

/// An error included in a failed delivery record.
#[derive(Clone, Deserialize)]
pub struct DeliveryError {
    /// Meta error code.
    pub code: u32,
    /// Brief title included by Meta.
    pub title: Option<String>,
    /// Optional descriptive message.
    pub message: Option<String>,
    /// Endpoint-specific details for the delivery failure.
    pub error_data: Option<Value>,
    /// Meta's documentation URL, when present.
    pub href: Option<String>,
}

macro_rules! status_event {
    ($(#[$meta:meta])* $event:ident) => {
        $(#[$meta])*
        #[derive(Clone, Event)]
        pub struct $event {
            /// Business phone and account for the message.
            pub metadata: WebhookMetadata,
            /// Contacts included in the same change.
            pub contacts: Arc<[Contact]>,
            /// The status record reported by Meta.
            pub status: StatusUpdate,
        }
    };
}

status_event!(
    /// Meta reported that the outgoing message was sent.
    MessageSent
);
status_event!(
    /// Meta reported delivery to a recipient device.
    MessageDelivered
);
status_event!(
    /// Meta reported that the recipient read the outgoing message.
    MessageRead
);
status_event!(
    /// Meta reported that the outgoing message could not be sent or delivered.
    MessageFailed
);

/// An unsupported incoming message, or one whose fields could not be interpreted.
#[derive(Clone, Event)]
pub struct UnknownMessageReceived {
    /// The account and phone metadata for this message.
    pub metadata: WebhookMetadata,
    /// Contacts included in the same change.
    pub contacts: Arc<[Contact]>,
    /// Meta's message type if available.
    pub message_type: Option<String>,
    /// The original message object with any unknown fields preserved.
    pub raw: Value,
}

/// An unsupported webhook object, change, delivery status, or other item.
#[derive(Clone, Event)]
pub struct UnknownWebhookReceived {
    /// The envelope object type.
    pub object: String,
    /// The triggering change field, when available.
    pub field: Option<String>,
    /// The account and phone metadata available for the item.
    pub metadata: WebhookMetadata,
    /// The original object, entry, change, or status item.
    pub raw: Value,
}
