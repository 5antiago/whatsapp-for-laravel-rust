use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Error;

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn opaque_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && value.bytes().all(|byte| byte.is_ascii_graphic())
}

pub(crate) fn recipient_number(value: &str) -> bool {
    let value = value.strip_prefix('+').unwrap_or(value);
    digits(value) && value.len() <= 15 && !value.starts_with('0')
}

pub(crate) fn scoped_user_id(value: &str) -> bool {
    value.split_once('.').is_some_and(|(country, user)| {
        let user = user.strip_prefix("ENT.").unwrap_or(user);
        country.len() == 2
            && country.bytes().all(|byte| byte.is_ascii_uppercase())
            && !user.is_empty()
            && user.len() <= 128
            && user.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

macro_rules! identifier {
    ($(#[$meta:meta])* $name:ident, $validate:expr, $message:literal) => {
        $(#[$meta])*
        #[derive(Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(String);

        impl $name {
            /// Validates and owns the identifier.
            pub fn new(value: impl Into<String>) -> Result<Self, Error> {
                Self::try_from(value.into())
            }

            /// Borrows the original identifier.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = Error;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                if !($validate)(&value) {
                    return Err(Error::InvalidMessage($message));
                }
                Ok(Self(value))
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::new(value)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($name), "([redacted])"))
            }
        }
    };
}

identifier!(
    /// Non-sensitive application correlation data sent to Meta's status callbacks.
    CorrelationId,
    |value: &str| (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| { b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':') }),
    "correlation ID must contain 1-128 ASCII letters, digits, dots, hyphens, underscores, or colons"
);

identifier!(
    /// A Meta business phone number ID, the identifier used in the Graph endpoint path.
    PhoneNumberId,
    digits,
    "phone number ID must contain decimal digits"
);
identifier!(
    /// A Meta WhatsApp Business Account ID.
    BusinessAccountId,
    digits,
    "business account ID must contain decimal digits"
);
identifier!(
    /// An opaque WhatsApp message identifier.
    MessageId,
    opaque_id,
    "message ID must be a nonempty opaque identifier"
);
identifier!(
    MediaIdentifier,
    digits,
    "media ID must contain decimal digits"
);

/// A Meta media identifier. IDs from uploads and verified webhooks also retain their phone owner.
///
/// Serde represents the ID as the Graph API's string. Store the owner separately if you need
/// to preserve it across a serialization round trip. Equality and hashing use the ID string.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MediaId {
    value: MediaIdentifier,
    #[serde(skip)]
    owner: Option<PhoneNumberId>,
}

impl MediaId {
    /// Validates and owns an ID string with no known phone owner.
    pub fn new(value: impl Into<String>) -> Result<Self, Error> {
        Ok(Self {
            value: MediaIdentifier::new(value)?,
            owner: None,
        })
    }

    /// Borrows the original identifier.
    pub fn as_str(&self) -> &str {
        self.value.as_str()
    }

    /// Returns the associated business phone number when it is known.
    pub fn owner_phone_number_id(&self) -> Option<&PhoneNumberId> {
        self.owner.as_ref()
    }

    #[cfg(any(feature = "media", feature = "webhooks"))]
    pub(crate) fn bind_to(&mut self, phone: &PhoneNumberId) {
        self.owner = Some(phone.clone());
    }

    pub(crate) fn check_owner(&self, phone: &PhoneNumberId) -> Result<(), Error> {
        if self
            .owner_phone_number_id()
            .is_some_and(|owner| owner != phone)
        {
            return Err(Error::WrongPhoneNumber);
        }
        Ok(())
    }
}

impl PartialEq for MediaId {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for MediaId {}

impl Hash for MediaId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl TryFrom<String> for MediaId {
    type Error = Error;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl AsRef<str> for MediaId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for MediaId {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl fmt::Debug for MediaId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MediaId([redacted])")
    }
}
identifier!(
    /// An opaque WhatsApp user identifier from a response or webhook.
    WhatsAppId,
    opaque_id,
    "WhatsApp user ID must be a nonempty opaque identifier"
);
identifier!(
    BusinessNode,
    digits,
    "business resource ID must contain decimal digits"
);

macro_rules! account_node {
    ($name:ident, $doc:literal) => {
        #[doc=$doc]
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name {
            value: BusinessNode,
            #[serde(skip)]
            owner: Option<BusinessAccountId>,
        }
        impl $name {
            /// Parse a trusted ID without owner information.
            pub fn new(value: impl Into<String>) -> Result<Self, Error> {
                Ok(Self {
                    value: BusinessNode::new(value)?,
                    owner: None,
                })
            }
            /// Graph node ID without its local account binding.
            pub fn as_str(&self) -> &str {
                self.value.as_str()
            }
            /// The originating WABA when known. Persist it separately across serialization.
            pub fn owner(&self) -> Option<&BusinessAccountId> {
                self.owner.as_ref()
            }
            #[cfg(any(feature = "management", feature = "webhooks"))]
            pub(crate) fn bind(&mut self, account: &BusinessAccountId) {
                self.owner = Some(account.clone());
            }
            /// Reject a known owner mismatch before making a request.
            pub fn check_account(&self, account: Option<&BusinessAccountId>) -> Result<(), Error> {
                if self.owner.is_some() && self.owner() != account {
                    return Err(Error::WrongBusinessAccount);
                }
                Ok(())
            }
        }
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.value == other.value
            }
        }
        impl Eq for $name {}
        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.value.hash(state)
            }
        }
    };
}
account_node!(FlowId, "A WhatsApp Flow ID. Equality uses the Graph ID.");
account_node!(
    CatalogId,
    "A commerce catalog ID. Equality uses the Graph ID."
);
account_node!(
    TemplateId,
    "A template resource ID. Equality uses the Graph ID."
);
identifier!(
    /// A merchant product identifier.
    ProductRetailerId,
    |s: &str| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control),
    "invalid merchant product identifier"
);
identifier!(
    /// A Meta Business Portfolio identifier.
    BusinessPortfolioId,
    digits,
    "invalid Meta Business Portfolio identifier"
);
identifier!(
    /// A Meta application identifier.
    ApplicationId,
    digits,
    "invalid Meta application identifier"
);
identifier!(
    /// A resumable upload handle identifier.
    UploadHandle,
    |s: &str| !s.is_empty() && s.len() <= 8192 && s.bytes().all(|b| b.is_ascii_graphic()),
    "invalid resumable upload handle identifier"
);
