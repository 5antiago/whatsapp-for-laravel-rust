//! Native Laravel events emitted for authenticated WhatsApp webhooks.

use std::sync::Arc;

use laravel::event::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    BusinessAccountId, Error, MessageId, PhoneNumberId, Recipient, WhatsAppClient,
    WhatsAppConnections, WhatsAppId,
};

pub use crate::webhooks::incoming::{
    ButtonReply, FlowResponse, Forwarding, IncomingAudio, IncomingCaptionedMedia, IncomingContent,
    IncomingDocument, IncomingLocation, IncomingMedia, IncomingMessage, IncomingOrder,
    IncomingReaction, IncomingReply, IncomingSticker, InteractiveReply, ListReply, OrderItem,
    ReferredProduct, TemplateQuickReply,
};

/// Account and receiving number metadata supplied in a webhook change.
#[derive(Clone, Deserialize, Serialize)]
pub struct WebhookMetadata {
    /// The account ID reported for the entry, when present and valid.
    pub business_account_id: Option<BusinessAccountId>,
    /// The Meta business phone number ID reported for the change.
    pub phone_number_id: Option<PhoneNumberId>,
    /// The display number reported for the change.
    pub display_phone_number: Option<String>,
}

/// Contact information supplied with a webhook change.
#[derive(Clone, Deserialize, Serialize)]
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
#[derive(Clone, Deserialize, Serialize)]
pub struct ContactProfile {
    /// The user's display name.
    pub name: Option<String>,
    /// The user's WhatsApp username.
    pub username: Option<String>,
}

/// A received individual WhatsApp message.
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
    /// A stable v1 key for this provider message on its receiving account and phone.
    ///
    /// Namespace it by application when your idempotency store is shared across applications.
    pub fn idempotency_key(&self) -> String {
        crate::webhooks::normalized::message_key(&self.metadata, &self.message.id)
    }

    /// Resolves the connection for the event's receiving phone number.
    ///
    /// If the connection specifies a business account, the event must match it.
    pub fn connection(&self, connections: &WhatsAppConnections) -> Result<WhatsAppClient, Error> {
        let phone_number = self
            .metadata
            .phone_number_id
            .as_ref()
            .ok_or(Error::WrongPhoneNumber)?;
        let client = connections.for_phone_number(phone_number)?;
        self.validate_connection(&client)?;
        Ok(client)
    }

    /// Begins a contextual reply using the same business phone number as the incoming event.
    ///
    /// If the client specifies a business account, the event must match it. The sender's
    /// international number is preferred when available, with the sender's scoped ID as fallback.
    pub fn reply(&self, client: &WhatsAppClient) -> Result<Recipient, Error> {
        self.validate_connection(client)?;
        let sender = self.message.sender().ok_or(Error::InvalidMessage(
            "the incoming message has no reply address",
        ))?;
        Ok(client.to(sender).reply_to(&self.message.id))
    }

    fn validate_connection(&self, client: &WhatsAppClient) -> Result<(), Error> {
        if self.metadata.phone_number_id.as_ref() != Some(client.phone_number_id()) {
            return Err(Error::WrongPhoneNumber);
        }
        if client
            .business_account_id()
            .is_some_and(|id| self.metadata.business_account_id.as_ref() != Some(id))
        {
            return Err(Error::WrongBusinessAccount);
        }
        Ok(())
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

macro_rules! management_event {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $field:ident : $ty:ty,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Event)]
        #[non_exhaustive]
        pub struct $name {
            /// WhatsApp Business Account that received the change.
            pub business_account_id: BusinessAccountId,
            /// Trigger time in Unix seconds, when provided.
            pub time: Option<u64>,
            /// Original change, including unmodeled fields. May contain sensitive data.
            pub raw: Value,
            $($(#[$doc])* pub $field: $ty,)*
        }
    };
}

management_event!(
    /// Approval, rejection or another template status transition.
    TemplateStatusUpdated {
        /// Template variant.
        template_id: crate::TemplateId,
        /// Provider event such as APPROVED or REJECTED.
        status: String,
        /// Rejection or status reason, if provided.
        reason: Option<String>,
        /// Template name.
        name: Option<String>,
        /// Template locale.
        language: Option<String>,
    }
);

management_event!(
    /// A template's quality changed.
    TemplateQualityUpdated {
        /// Template variant.
        template_id: crate::TemplateId,
        /// Previous score, if provided.
        previous_quality_score: Option<String>,
        /// Reported score.
        new_quality_score: String,
    }
);

management_event!(
    /// A template category changed or Meta scheduled a correction.
    TemplateCategoryUpdated {
        /// Template variant.
        template_id: crate::TemplateId,
        /// Category before the transition.
        previous_category: Option<String>,
        /// Current category, including when a correction is pending.
        new_category: String,
        /// Pending corrected category, if announced.
        correct_category: Option<String>,
    }
);

management_event!(
    /// Meta changed a template's content.
    TemplateComponentsUpdated {
        /// Template variant.
        template_id: crate::TemplateId,
        /// Updated body text, when supplied.
        body: Option<String>,
    }
);

management_event!(
    /// Meta reported a change to an account.
    AccountUpdated {
        /// Provider event name.
        event: String,
    }
);

management_event!(
    /// Account or portfolio limits changed.
    BusinessCapabilityUpdated {
        /// Maximum conversations per day across the business.
        max_daily_conversations_per_business: Option<u64>,
        /// Maximum phones on this account.
        max_phone_numbers_per_waba: Option<u64>,
        /// Maximum phones on the portfolio.
        max_phone_numbers_per_business: Option<u64>,
    }
);

management_event!(
    /// Meta reported a change to phone throughput or quality.
    PhoneNumberQualityUpdated {
        /// Provider event name.
        event: String,
        /// Display number. Never use this as a Graph phone ID.
        display_phone_number: String,
        /// Current limit tier, if reported.
        current_limit: Option<String>,
    }
);

management_event!(
    /// Lifecycle, health or version notification for a Flow.
    FlowUpdated {
        /// Affected Flow.
        flow_id: crate::FlowId,
        /// Provider event name.
        event: String,
        /// Previous lifecycle state, when present.
        old_status: Option<String>,
        /// Reported lifecycle state, when present.
        new_status: Option<String>,
        /// Alert state for endpoint health notifications.
        alert_state: Option<String>,
    }
);
