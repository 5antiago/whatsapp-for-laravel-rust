//! Laravel's notification channel for validated WhatsApp messages.
use laravel::notification;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::prepared_message::PreparedMessage;
use crate::{CorrelationId, Error, Message, WhatsAppClient, WhatsAppId};

/// A native package channel for `#[via(WhatsAppChannel)]` notification methods.
#[derive(Clone, Copy)]
pub struct WhatsAppChannel;

/// A validated message and its connection identity for a Laravel notification.
#[derive(Clone)]
pub struct WhatsAppNotification {
    message: PreparedMessage,
    correlation: Option<CorrelationId>,
}

impl WhatsAppNotification {
    /// Validates the message for an application-managed business phone.
    pub fn new(client: &WhatsAppClient, message: impl Into<Message>) -> Result<Self, Error> {
        Ok(Self {
            message: PreparedMessage::new(client, message.into())?,
            correlation: None,
        })
    }

    /// Adds a non-sensitive application correlation value.
    pub fn correlation_id(mut self, id: CorrelationId) -> Self {
        self.correlation = Some(id);
        self
    }

    /// Queues this notification through the package's single-attempt Laravel job.
    ///
    /// Resolve the recipient via `Receives<WhatsAppChannel>::route` or supply it explicitly.
    #[cfg(feature = "queue")]
    pub async fn queue_to(
        self,
        recipient: WhatsAppId,
        options: crate::SendQueueOptions,
    ) -> Result<laravel::queue::JobId, Error> {
        let recipient = crate::client::valid_recipient(recipient.as_str().to_owned())?;
        crate::queue::enqueue(self.message, recipient, None, self.correlation, options).await
    }
}

// Laravel Rust 0.2's built-in delivery job allows up to three attempts, including on
// transport failures. Reject that job before it is queued while keeping the channel usable with send().
impl Serialize for WhatsAppNotification {
    fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom(
            "queue WhatsApp notifications with WhatsAppNotification::queue_to",
        ))
    }
}

impl<'de> Deserialize<'de> for WhatsAppNotification {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom(
            "queue WhatsApp notifications with WhatsAppNotification::queue_to",
        ))
    }
}

#[notification::channel(name = "whatsapp.message")]
impl WhatsAppChannel {
    async fn send(route: WhatsAppId, message: WhatsAppNotification) -> laravel::Result<()> {
        message
            .message
            .send(route, None, message.correlation)
            .await?;
        Ok(())
    }
}
