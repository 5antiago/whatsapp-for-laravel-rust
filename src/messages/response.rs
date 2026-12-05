use serde::Deserialize;

use crate::{MessageId, WhatsAppId};

/// Successful acceptance by the messages endpoint. Delivery is reported by webhooks.
#[derive(Deserialize)]
pub struct SendResponse {
    /// Messaging product returned by Meta, when present.
    pub messaging_product: Option<String>,
    /// Contacts resolved by Meta.
    #[serde(default)]
    pub contacts: Vec<WhatsAppContact>,
    /// Message records accepted by Meta.
    pub messages: Vec<AcceptedMessage>,
}

impl std::fmt::Debug for SendResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SendResponse")
            .field("contacts", &self.contacts.len())
            .field("messages", &self.messages)
            .finish_non_exhaustive()
    }
}

/// One accepted outgoing message.
#[derive(Deserialize)]
pub struct AcceptedMessage {
    /// Meta identifier for subsequent delivery status notifications.
    pub id: MessageId,
    /// Optional API acceptance status, such as `held_for_quality_assessment`.
    pub message_status: Option<String>,
}

impl std::fmt::Debug for AcceptedMessage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AcceptedMessage")
            .finish_non_exhaustive()
    }
}

/// A contact from Meta's acceptance response.
#[derive(Deserialize)]
pub struct WhatsAppContact {
    /// Original recipient input, when returned.
    pub input: Option<String>,
    /// Resolved WhatsApp ID, when available.
    pub wa_id: Option<WhatsAppId>,
    /// Resolved business-scoped user ID, when returned.
    pub user_id: Option<WhatsAppId>,
    /// Resolved parent business-scoped user ID, when returned.
    pub parent_user_id: Option<WhatsAppId>,
}

impl std::fmt::Debug for WhatsAppContact {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WhatsAppContact")
            .finish_non_exhaustive()
    }
}

/// Confirmation of a submitted read receipt.
#[derive(Debug, Deserialize)]
pub struct ReadResponse {
    /// Whether Meta acknowledged setting the read status.
    pub success: bool,
}
