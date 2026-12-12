mod contact;
mod interactive;
mod location_reaction;
mod media;
mod response;
mod template;

use serde::Serialize;

use crate::{Error, MessageId, PhoneNumberId, WhatsAppId};

pub use contact::{
    Contact, ContactAddress, ContactEmail, ContactName, ContactOrganization, ContactPhone,
    ContactUrl,
};
pub use interactive::{
    ButtonHeader, ButtonMessage, CatalogMessage, FlowMessage, InteractiveMessage, ListMessage,
    ListSection, ProductListMessage, ProductMessage, ProductSection,
};
pub use location_reaction::{LocationMessage, ReactionMessage};
pub use media::{AudioMessage, DocumentMessage, ImageMessage, MediaSource, VideoMessage};
pub use response::{AcceptedMessage, ReadResponse, SendResponse, WhatsAppContact};
pub use template::{ButtonParameter, TemplateMessage, TemplateParameter};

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
    /// An image by uploaded media ID or remote URL.
    Image {
        /// Image payload.
        image: ImageMessage,
    },
    /// A video by uploaded media ID or remote URL.
    Video {
        /// Video payload.
        video: VideoMessage,
    },
    /// An audio or voice message.
    Audio {
        /// Audio payload.
        audio: AudioMessage,
    },
    /// A document by uploaded media ID or remote URL.
    Document {
        /// Document payload.
        document: DocumentMessage,
    },
    /// A static or animated WebP sticker.
    Sticker {
        /// Sticker source.
        sticker: MediaSource,
    },
    /// A shared location.
    Location {
        /// Location payload.
        location: LocationMessage,
    },
    /// One or more shared contact cards.
    Contacts {
        /// Contact cards.
        #[serde(serialize_with = "contact::serialize_outbound")]
        contacts: Vec<Contact>,
    },
    /// A reaction to a previously received message.
    Reaction {
        /// Reaction payload.
        reaction: ReactionMessage,
    },
    /// Reply buttons, a list, a location request, commerce, or a Flow invitation.
    Interactive {
        /// Interactive payload.
        interactive: InteractiveMessage,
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

    /// Builds an image message using an uploaded media ID or a [`MediaSource`].
    pub fn image(source: impl Into<MediaSource>) -> ImageMessage {
        ImageMessage::new(source.into())
    }

    /// Builds an image message from a remote URL.
    pub fn image_url(url: impl Into<String>) -> ImageMessage {
        Self::image(MediaSource::url(url))
    }

    /// Builds a video message using an uploaded media ID or a [`MediaSource`].
    pub fn video(source: impl Into<MediaSource>) -> VideoMessage {
        VideoMessage::new(source.into())
    }

    /// Builds a video message from a remote URL.
    pub fn video_url(url: impl Into<String>) -> VideoMessage {
        Self::video(MediaSource::url(url))
    }

    /// Builds an audio message using an uploaded media ID or a [`MediaSource`].
    pub fn audio(source: impl Into<MediaSource>) -> AudioMessage {
        AudioMessage::new(source.into())
    }

    /// Builds an audio message from a remote URL.
    pub fn audio_url(url: impl Into<String>) -> AudioMessage {
        Self::audio(MediaSource::url(url))
    }

    /// Builds a document message using an uploaded media ID or a [`MediaSource`].
    pub fn document(source: impl Into<MediaSource>) -> DocumentMessage {
        DocumentMessage::new(source.into())
    }

    /// Builds a document message from a remote URL.
    pub fn document_url(url: impl Into<String>) -> DocumentMessage {
        Self::document(MediaSource::url(url))
    }

    /// Builds a static or animated WebP sticker message.
    ///
    /// Meta checks the format and size when resolving the attachment.
    pub fn sticker(source: impl Into<MediaSource>) -> Self {
        Self::Sticker {
            sticker: source.into(),
        }
    }

    /// Builds a WebP sticker message from a remote URL.
    pub fn sticker_url(url: impl Into<String>) -> Self {
        Self::sticker(MediaSource::url(url))
    }

    /// Builds a location message from latitude and longitude in degrees.
    pub fn location(latitude: f64, longitude: f64) -> LocationMessage {
        LocationMessage::new(latitude, longitude)
    }

    /// Builds a message sharing one to 257 contact cards.
    pub fn contacts(contacts: impl IntoIterator<Item = Contact>) -> Self {
        Self::Contacts {
            contacts: contacts.into_iter().collect(),
        }
    }

    /// Adds a single Unicode emoji reaction to a received message.
    ///
    /// Meta checks that the target is in the chat, is at most 30 days old, and
    /// is neither deleted nor itself a reaction.
    pub fn reaction(message_id: MessageId, emoji: impl Into<String>) -> ReactionMessage {
        ReactionMessage::new(message_id, emoji.into())
    }

    /// Removes this business phone number's reaction to the given message.
    pub fn remove_reaction(message_id: MessageId) -> ReactionMessage {
        ReactionMessage::remove(message_id)
    }

    /// Builds an interactive message with reply buttons.
    pub fn buttons(body: impl Into<String>) -> ButtonMessage {
        ButtonMessage::new(body.into())
    }

    /// Builds an interactive list message.
    pub fn list(body: impl Into<String>, button_label: impl Into<String>) -> ListMessage {
        ListMessage::new(body.into(), button_label.into())
    }

    /// Builds an interactive message asking the user to share their location.
    pub fn request_location(body: impl Into<String>) -> Self {
        Self::Interactive {
            interactive: InteractiveMessage::request_location(body.into()),
        }
    }

    /// Whether this is an image message.
    pub fn is_image(&self) -> bool {
        matches!(self, Self::Image { .. })
    }

    /// Whether this message uses the given template name.
    pub fn is_template(&self, name: &str) -> bool {
        matches!(self, Self::Template { template } if template.name() == name)
    }

    /// Returns the text payload when this is a text message.
    pub fn as_text(&self) -> Option<&TextMessage> {
        match self {
            Self::Text { text } => Some(text),
            _ => None,
        }
    }

    pub(crate) fn validate(
        &self,
        phone: &PhoneNumberId,
        account: Option<&crate::BusinessAccountId>,
    ) -> Result<(), Error> {
        match self {
            Self::Text { text }
                if text.body.trim().is_empty() || text.body.chars().count() > 4096 =>
            {
                Err(Error::InvalidMessage(
                    "text body must contain 1 to 4096 characters",
                ))
            }
            Self::Text { .. } => Ok(()),
            Self::Template { template } => template.validate(phone),
            Self::Image { image } => image.validate(phone),
            Self::Video { video } => video.validate(phone),
            Self::Audio { audio } => audio.validate(phone),
            Self::Document { document } => document.validate(phone),
            Self::Sticker { sticker } => sticker.validate(phone),
            Self::Location { location } => location.validate(),
            Self::Contacts { contacts } => {
                if !(1..=257).contains(&contacts.len()) {
                    return Err(Error::InvalidMessage(
                        "a contacts message must contain 1 to 257 cards",
                    ));
                }
                contacts.iter().try_for_each(Contact::validate)
            }
            Self::Reaction { reaction } => reaction.validate(),
            Self::Interactive { interactive } => interactive.validate(phone, account),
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

impl From<ImageMessage> for Message {
    fn from(image: ImageMessage) -> Self {
        Self::Image { image }
    }
}

impl From<VideoMessage> for Message {
    fn from(video: VideoMessage) -> Self {
        Self::Video { video }
    }
}

impl From<AudioMessage> for Message {
    fn from(audio: AudioMessage) -> Self {
        Self::Audio { audio }
    }
}

impl From<DocumentMessage> for Message {
    fn from(document: DocumentMessage) -> Self {
        Self::Document { document }
    }
}

impl From<LocationMessage> for Message {
    fn from(location: LocationMessage) -> Self {
        Self::Location { location }
    }
}

impl From<ReactionMessage> for Message {
    fn from(reaction: ReactionMessage) -> Self {
        Self::Reaction { reaction }
    }
}

impl From<ButtonMessage> for Message {
    fn from(buttons: ButtonMessage) -> Self {
        Self::Interactive {
            interactive: buttons.into(),
        }
    }
}

impl From<ListMessage> for Message {
    fn from(list: ListMessage) -> Self {
        Self::Interactive {
            interactive: list.into(),
        }
    }
}

fn validate_text(text: &str, max: usize, error: &'static str) -> Result<(), Error> {
    if text.trim().is_empty() || text.chars().count() > max {
        return Err(Error::InvalidMessage(error));
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct SendRequest<'a, M> {
    pub(crate) messaging_product: &'static str,
    pub(crate) recipient_type: &'static str,
    #[serde(flatten)]
    pub(crate) address: Address<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) context: Option<ReplyContext<'a>>,
    #[serde(flatten)]
    pub(crate) message: &'a M,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) biz_opaque_callback_data: Option<&'a crate::CorrelationId>,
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
