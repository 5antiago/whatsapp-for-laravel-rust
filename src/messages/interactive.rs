mod business;
pub use business::{
    CatalogMessage, FlowMessage, ProductListMessage, ProductMessage, ProductSection,
};
use std::collections::HashSet;

use serde::Serialize;

use super::{MediaSource, validate_text};
use crate::{Error, PhoneNumberId};

/// The payload of an interactive WhatsApp message.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct InteractiveMessage(InteractiveKind);

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum InteractiveKind {
    Product(ProductMessage),
    ProductList(ProductListMessage),
    CatalogMessage(CatalogMessage),
    Flow(FlowMessage),
    Button(ButtonMessage),
    List(ListMessage),
    LocationRequestMessage {
        body: Text,
        action: RequestLocationAction,
    },
}

#[derive(Clone, Serialize)]
struct RequestLocationAction {
    name: &'static str,
}

impl InteractiveMessage {
    pub(super) fn request_location(body: String) -> Self {
        Self(InteractiveKind::LocationRequestMessage {
            body: Text { text: body },
            action: RequestLocationAction {
                name: "send_location",
            },
        })
    }

    pub(super) fn validate(
        &self,
        phone: &PhoneNumberId,
        account: Option<&crate::BusinessAccountId>,
    ) -> Result<(), Error> {
        match &self.0 {
            InteractiveKind::Product(message) => message.validate(account),
            InteractiveKind::ProductList(message) => message.validate(account),
            InteractiveKind::CatalogMessage(message) => message.validate(),
            InteractiveKind::Flow(message) => message.validate(phone, account),
            InteractiveKind::Button(buttons) => buttons.validate(phone),
            InteractiveKind::List(list) => list.validate(),
            InteractiveKind::LocationRequestMessage { body, .. } => validate_text(
                &body.text,
                1024,
                "location request body must contain 1 to 1024 characters",
            ),
        }
    }
}

impl From<ButtonMessage> for InteractiveMessage {
    fn from(buttons: ButtonMessage) -> Self {
        Self(InteractiveKind::Button(buttons))
    }
}

impl From<ListMessage> for InteractiveMessage {
    fn from(list: ListMessage) -> Self {
        Self(InteractiveKind::List(list))
    }
}

#[derive(Clone, Serialize)]
struct Text {
    text: String,
}

/// A header for an interactive reply-button message.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ButtonHeader {
    /// Text of up to 60 characters.
    Text {
        /// Header text.
        text: String,
    },
    /// Image header.
    Image {
        /// Image source.
        image: MediaSource,
    },
    /// Video header.
    Video {
        /// Video source.
        video: MediaSource,
    },
    /// Document header.
    Document {
        /// Document source.
        document: MediaSource,
    },
}

impl ButtonHeader {
    /// Builds a header from an image ID or URL.
    pub fn image(source: impl Into<MediaSource>) -> Self {
        Self::Image {
            image: source.into(),
        }
    }

    /// Builds a header from a video ID or URL.
    pub fn video(source: impl Into<MediaSource>) -> Self {
        Self::Video {
            video: source.into(),
        }
    }

    /// Builds a header from a document ID or URL.
    pub fn document(source: impl Into<MediaSource>) -> Self {
        Self::Document {
            document: source.into(),
        }
    }

    fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        match self {
            Self::Text { text } => validate_header(text),
            Self::Image { image } => image.validate(phone),
            Self::Video { video } => video.validate(phone),
            Self::Document { document } => document.validate(phone),
        }
    }
}

impl From<String> for ButtonHeader {
    fn from(text: String) -> Self {
        Self::Text { text }
    }
}

impl From<&str> for ButtonHeader {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// A service message with one to three interactive reply buttons.
#[derive(Clone, Serialize)]
pub struct ButtonMessage {
    body: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<ButtonHeader>,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: ButtonAction,
}

#[derive(Clone, Serialize)]
struct ButtonAction {
    buttons: Vec<ReplyButton>,
}

#[derive(Clone, Serialize)]
struct ReplyButton {
    #[serde(rename = "type")]
    kind: &'static str,
    reply: ButtonChoice,
}

#[derive(Clone, Serialize)]
struct ButtonChoice {
    id: String,
    title: String,
}

impl ButtonMessage {
    pub(super) fn new(body: String) -> Self {
        Self {
            body: Text { text: body },
            header: None,
            footer: None,
            action: ButtonAction {
                buttons: Vec::new(),
            },
        }
    }

    /// Sets a text, image, video, or document header.
    pub fn header(mut self, header: impl Into<ButtonHeader>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// Sets the optional footer of up to 60 characters.
    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.footer = Some(Text { text: text.into() });
        self
    }

    /// Appends a button with a unique ID and title.
    ///
    /// Treat IDs returned by webhooks as untrusted input.
    pub fn button(mut self, id: impl Into<String>, title: impl Into<String>) -> Self {
        self.action.buttons.push(ReplyButton {
            kind: "reply",
            reply: ButtonChoice {
                id: id.into(),
                title: title.into(),
            },
        });
        self
    }

    fn validate(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        validate_text(
            &self.body.text,
            1024,
            "button message body must contain 1 to 1024 characters",
        )?;
        if let Some(header) = &self.header {
            header.validate(phone)?;
        }
        validate_footer(self.footer.as_ref())?;
        if !(1..=3).contains(&self.action.buttons.len()) {
            return Err(Error::InvalidMessage(
                "a button message must contain 1 to 3 reply buttons",
            ));
        }
        let mut ids = HashSet::new();
        let mut titles = HashSet::new();
        for button in &self.action.buttons {
            let ButtonChoice { id, title } = &button.reply;
            validate_text(id, 256, "button ID must contain 1 to 256 characters")?;
            validate_text(title, 20, "button title must contain 1 to 20 characters")?;
            if id != id.trim() {
                return Err(Error::InvalidMessage(
                    "button IDs cannot start or end with whitespace",
                ));
            }
            if !ids.insert(id) || !titles.insert(title) {
                return Err(Error::InvalidMessage(
                    "button IDs and titles must each be unique",
                ));
            }
        }
        Ok(())
    }
}

/// A service message with a selectable list of up to ten rows.
#[derive(Clone, Serialize)]
pub struct ListMessage {
    body: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<ListHeader>,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Text>,
    action: ListAction,
}

#[derive(Clone, Serialize)]
struct ListHeader {
    #[serde(rename = "type")]
    kind: &'static str,
    text: String,
}

#[derive(Clone, Serialize)]
struct ListAction {
    button: String,
    sections: Vec<ListSection>,
}

impl ListMessage {
    pub(super) fn new(body: String, button: String) -> Self {
        Self {
            body: Text { text: body },
            header: None,
            footer: None,
            action: ListAction {
                button,
                sections: Vec::new(),
            },
        }
    }

    /// Sets the optional text header of up to 60 characters.
    pub fn header(mut self, text: impl Into<String>) -> Self {
        self.header = Some(ListHeader {
            kind: "text",
            text: text.into(),
        });
        self
    }

    /// Sets the optional footer of up to 60 characters.
    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.footer = Some(Text { text: text.into() });
        self
    }

    /// Appends a section. The complete list supports at most ten rows.
    pub fn section(mut self, section: ListSection) -> Self {
        self.action.sections.push(section);
        self
    }

    fn validate(&self) -> Result<(), Error> {
        validate_text(
            &self.body.text,
            4096,
            "list body must contain 1 to 4096 characters",
        )?;
        validate_text(
            &self.action.button,
            20,
            "list button label must contain 1 to 20 characters",
        )?;
        if let Some(header) = &self.header {
            validate_header(&header.text)?;
        }
        validate_footer(self.footer.as_ref())?;

        let sections = &self.action.sections;
        let total_rows: usize = sections.iter().map(|section| section.rows.len()).sum();
        if !(1..=10).contains(&sections.len()) || !(1..=10).contains(&total_rows) {
            return Err(Error::InvalidMessage(
                "a list must contain 1 to 10 sections and 1 to 10 rows in total",
            ));
        }
        let mut ids = HashSet::new();
        for section in sections {
            validate_text(
                &section.title,
                24,
                "list section title must contain 1 to 24 characters",
            )?;
            if section.rows.is_empty() {
                return Err(Error::InvalidMessage(
                    "each list section must contain at least one row",
                ));
            }
            for row in &section.rows {
                row.validate()?;
                if !ids.insert(&row.id) {
                    return Err(Error::InvalidMessage(
                        "list row IDs must be unique across all sections",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// A titled section of an interactive list.
#[derive(Clone, Serialize)]
pub struct ListSection {
    title: String,
    rows: Vec<ListRow>,
}

impl ListSection {
    /// Starts a list section with a title of up to 24 characters.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    /// Appends a row with a description.
    pub fn row(
        self,
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        self.push_row(id.into(), title.into(), Some(description.into()))
    }

    /// Appends a row without a description.
    pub fn row_without_description(self, id: impl Into<String>, title: impl Into<String>) -> Self {
        self.push_row(id.into(), title.into(), None)
    }

    fn push_row(mut self, id: String, title: String, description: Option<String>) -> Self {
        self.rows.push(ListRow {
            id,
            title,
            description,
        });
        self
    }
}

#[derive(Clone, Serialize)]
struct ListRow {
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

impl ListRow {
    fn validate(&self) -> Result<(), Error> {
        validate_text(
            &self.id,
            200,
            "list row ID must contain 1 to 200 characters",
        )?;
        validate_text(
            &self.title,
            24,
            "list row title must contain 1 to 24 characters",
        )?;
        if self
            .description
            .as_ref()
            .is_some_and(|description| description.chars().count() > 72)
        {
            return Err(Error::InvalidMessage(
                "list row description cannot exceed 72 characters",
            ));
        }
        Ok(())
    }
}

fn validate_header(text: &str) -> Result<(), Error> {
    validate_text(
        text,
        60,
        "interactive header must contain 1 to 60 characters",
    )
}

fn validate_footer(footer: Option<&Text>) -> Result<(), Error> {
    if let Some(footer) = footer {
        validate_text(
            &footer.text,
            60,
            "interactive footer must contain 1 to 60 characters",
        )?;
    }
    Ok(())
}
