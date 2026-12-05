use serde::{Serialize, Serializer};

use crate::{Error, MessageId};

/// Coordinates and optional labels for a shared location.
#[derive(Clone, Serialize)]
pub struct LocationMessage {
    latitude: f64,
    longitude: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
}

impl LocationMessage {
    pub(super) fn new(latitude: f64, longitude: f64) -> Self {
        Self {
            latitude,
            longitude,
            name: None,
            address: None,
        }
    }

    /// Sets the location name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the human-readable address.
    pub fn address(mut self, address: impl Into<String>) -> Self {
        self.address = Some(address.into());
        self
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if !(-90.0..=90.0).contains(&self.latitude) || !(-180.0..=180.0).contains(&self.longitude) {
            return Err(Error::InvalidMessage(
                "latitude and longitude must be finite and within ±90 and ±180 degrees",
            ));
        }
        Ok(())
    }
}

/// An operation that adds a reaction to a message or removes a previous reaction.
#[derive(Clone, Serialize)]
pub struct ReactionMessage {
    message_id: MessageId,
    emoji: ReactionEmoji,
}

#[derive(Clone)]
enum ReactionEmoji {
    Set(String),
    Remove,
}

impl Serialize for ReactionEmoji {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Set(emoji) => emoji,
            Self::Remove => "",
        })
    }
}

impl ReactionMessage {
    pub(super) fn new(message_id: MessageId, emoji: String) -> Self {
        Self {
            message_id,
            emoji: ReactionEmoji::Set(emoji),
        }
    }

    pub(super) fn remove(message_id: MessageId) -> Self {
        Self {
            message_id,
            emoji: ReactionEmoji::Remove,
        }
    }

    /// Returns the message being reacted to.
    pub fn message_id(&self) -> &MessageId {
        &self.message_id
    }

    /// Returns the emoji, or `None` for an explicit removal.
    pub fn emoji(&self) -> Option<&str> {
        match &self.emoji {
            ReactionEmoji::Set(emoji) => Some(emoji),
            ReactionEmoji::Remove => None,
        }
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if self
            .emoji()
            .is_some_and(|emoji| emojis::get(emoji).is_none())
        {
            return Err(Error::InvalidMessage(
                "a reaction requires a single Unicode emoji",
            ));
        }
        Ok(())
    }
}
