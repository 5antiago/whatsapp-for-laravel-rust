use serde::Serialize;
use url::Url;

use super::validate_text;
use crate::{Error, MediaId, PhoneNumberId};

/// Source of a message or template attachment.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum MediaSource {
    /// An uploaded Meta media ID.
    Id {
        /// Existing media identifier.
        id: MediaId,
    },
    /// An HTTP(S) URL Meta can fetch.
    Link {
        /// Attachment URL.
        link: String,
    },
}

impl From<MediaId> for MediaSource {
    fn from(id: MediaId) -> Self {
        Self::Id { id }
    }
}

impl From<&MediaId> for MediaSource {
    fn from(id: &MediaId) -> Self {
        id.clone().into()
    }
}

impl MediaSource {
    /// Uses a remote HTTP(S) URL that Meta can fetch.
    pub fn url(link: impl Into<String>) -> Self {
        Self::Link { link: link.into() }
    }

    pub(super) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        match self {
            Self::Id { id } => id.check_owner(phone),
            Self::Link { link }
                if Url::parse(link).is_ok_and(|url| {
                    matches!(url.scheme(), "http" | "https")
                        && url.host().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                }) =>
            {
                Ok(())
            }
            Self::Link { .. } => Err(Error::InvalidMessage(
                "media links must be HTTP(S) URLs without credentials",
            )),
        }
    }
}

#[derive(Clone, Serialize)]
struct CaptionedMedia {
    #[serde(flatten)]
    source: MediaSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    caption: Option<String>,
}

impl CaptionedMedia {
    fn new(source: MediaSource) -> Self {
        Self {
            source,
            caption: None,
        }
    }

    fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        self.source.validate(phone)?;
        if let Some(caption) = &self.caption {
            validate_text(
                caption,
                1024,
                "media caption must contain 1 to 1024 characters",
            )?;
        }
        Ok(())
    }
}

/// An image with an optional caption.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct ImageMessage(CaptionedMedia);

impl ImageMessage {
    pub(super) fn new(source: MediaSource) -> Self {
        Self(CaptionedMedia::new(source))
    }

    /// Sets the optional caption of up to 1024 characters.
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.0.caption = Some(caption.into());
        self
    }

    pub(super) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        self.0.validate(phone)
    }
}

/// A video with an optional caption.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct VideoMessage(CaptionedMedia);

impl VideoMessage {
    pub(super) fn new(source: MediaSource) -> Self {
        Self(CaptionedMedia::new(source))
    }

    /// Sets the optional caption of up to 1024 characters.
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.0.caption = Some(caption.into());
        self
    }

    pub(super) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        self.0.validate(phone)
    }
}

/// An audio or voice message.
#[derive(Clone, Serialize)]
pub struct AudioMessage {
    #[serde(flatten)]
    source: MediaSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<bool>,
}

impl AudioMessage {
    pub(super) fn new(source: MediaSource) -> Self {
        Self {
            source,
            voice: None,
        }
    }

    /// Requests voice message presentation on Graph versions that support it.
    ///
    /// Use mono Ogg audio encoded with Opus for a voice message.
    pub fn voice(mut self, enabled: bool) -> Self {
        self.voice = Some(enabled);
        self
    }

    pub(super) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        self.source.validate(phone)
    }
}

/// A document with an optional filename and caption.
#[derive(Clone, Serialize)]
pub struct DocumentMessage {
    #[serde(flatten)]
    media: CaptionedMedia,
    #[serde(skip_serializing_if = "Option::is_none")]
    filename: Option<String>,
}

impl DocumentMessage {
    pub(super) fn new(source: MediaSource) -> Self {
        Self {
            media: CaptionedMedia::new(source),
            filename: None,
        }
    }

    /// Sets the optional caption of up to 1024 characters.
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.media.caption = Some(caption.into());
        self
    }

    /// Sets the displayed filename. Include the extension for the matching file icon.
    pub fn filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }

    pub(super) fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        self.media.validate(phone)?;
        if self.filename.as_ref().is_some_and(|filename| {
            filename.trim().is_empty() || filename.chars().any(char::is_control)
        }) {
            return Err(Error::InvalidMessage(
                "document filename must be nonempty and contain no control characters",
            ));
        }
        Ok(())
    }
}
