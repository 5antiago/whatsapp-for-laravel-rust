use std::fmt;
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
    /// A Meta upload identifier usable in a template media header.
    MediaId,
    digits,
    "media ID must contain decimal digits"
);
identifier!(
    /// An opaque WhatsApp user identifier from a response or webhook.
    WhatsAppId,
    opaque_id,
    "WhatsApp user ID must be a nonempty opaque identifier"
);
