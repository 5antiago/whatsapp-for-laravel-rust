mod response;
mod template;

use serde::Serialize;

use crate::{Error, MessageId, WhatsAppId};

pub use response::{AcceptedMessage, ReadResponse, SendResponse, WhatsAppContact};
pub use template::{ButtonParameter, MediaSource, TemplateMessage, TemplateParameter};

/// A WhatsApp message that can be sent by the client.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Message {
    /// A free-form message sent during the customer service window.
    Text {
        /// Text payload.
        text: TextMessage,
    },
    /// An approved Meta template populated with runtime parameters.
    Template {
        /// Template payload.
        template: TemplateMessage,
    },
}

impl Message {
    /// Builds a text message with URL preview disabled by default.
    pub fn text(body: impl Into<String>) -> TextMessage {
        TextMessage {
            body: body.into(),
            preview_url: false,
        }
    }

    /// Builds a template message for the specified approved template and language.
    pub fn template(name: impl Into<String>, language: impl Into<String>) -> TemplateMessage {
        TemplateMessage::new(name.into(), language.into())
    }

    /// Whether this message uses the given template name.
    pub fn is_template(&self, name: &str) -> bool {
        matches!(self, Self::Template { template } if template.name() == name)
    }

    /// Returns the text payload when this is a text message.
    pub fn as_text(&self) -> Option<&TextMessage> {
        match self {
            Self::Text { text } => Some(text),
            Self::Template { .. } => None,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        match self {
            Self::Text { text }
                if text.body.trim().is_empty() || text.body.chars().count() > 4096 =>
            {
                Err(Error::InvalidMessage(
                    "text body must contain 1 to 4096 characters",
                ))
            }
            Self::Text { .. } => Ok(()),
            Self::Template { template } => template.validate(),
        }
    }
}

/// A free-form text body with optional link previews.
#[derive(Clone, Serialize)]
pub struct TextMessage {
    body: String,
    preview_url: bool,
}

impl TextMessage {
    /// Requests a link preview when the message includes an eligible URL.
    pub fn preview_url(mut self, enabled: bool) -> Self {
        self.preview_url = enabled;
        self
    }

    /// Returns the text to be sent.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Whether link previews are requested.
    pub fn has_url_preview(&self) -> bool {
        self.preview_url
    }
}

impl From<TextMessage> for Message {
    fn from(text: TextMessage) -> Self {
        Self::Text { text }
    }
}

impl From<TemplateMessage> for Message {
    fn from(template: TemplateMessage) -> Self {
        Self::Template { template }
    }
}

#[derive(Serialize)]
pub(crate) struct SendRequest<'a> {
    pub(crate) messaging_product: &'static str,
    pub(crate) recipient_type: &'static str,
    #[serde(flatten)]
    pub(crate) address: Address<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) context: Option<ReplyContext<'a>>,
    #[serde(flatten)]
    pub(crate) message: &'a Message,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Address<'a> {
    To(&'a WhatsAppId),
    Recipient(&'a WhatsAppId),
}

#[derive(Serialize)]
pub(crate) struct ReplyContext<'a> {
    pub(crate) message_id: &'a MessageId,
}

#[derive(Serialize)]
pub(crate) struct ReadRequest<'a> {
    pub(crate) messaging_product: &'static str,
    pub(crate) status: &'static str,
    pub(crate) message_id: &'a MessageId,
}
