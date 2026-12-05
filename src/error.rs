use std::fmt;

use serde::Deserialize;
use serde_json::Value;

/// An error raised by configuration, messaging, or webhook processing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Environment or connection settings are missing or invalid.
    #[error("invalid WhatsApp configuration: {0}")]
    InvalidConfiguration(&'static str),

    /// A Laravel operation lost or was called outside its application scope.
    #[error("a Laravel application scope is required for this WhatsApp operation")]
    ApplicationScope,

    /// The message, recipient, or identifier failed local validation.
    #[error("invalid WhatsApp message: {0}")]
    InvalidMessage(&'static str),

    /// An event belongs to another business phone number.
    #[error("select the WhatsApp client for the receiving phone number")]
    WrongPhoneNumber,

    /// The HTTP client could not prepare the request.
    #[error("could not prepare the WhatsApp HTTP request")]
    Request,

    /// The connection failed without a conclusive API response.
    #[error("WhatsApp HTTP connection failed; the operation outcome is unknown")]
    Network,

    /// The deadline elapsed without a conclusive API response.
    #[error("WhatsApp HTTP request timed out; the operation outcome is unknown")]
    Timeout,

    /// A request could not be serialized.
    #[error("could not serialize the WhatsApp request")]
    Serialization,

    /// A successful HTTP response could not confirm the operation.
    #[error("could not interpret the WhatsApp response; the operation outcome is unknown")]
    Deserialization,

    /// Meta rejected a request or returned an unexpected non-success status.
    #[error("{0}")]
    Api(Box<MetaError>),

    /// The webhook signature was missing, malformed, or did not match.
    #[cfg(feature = "webhooks")]
    #[error("invalid WhatsApp webhook signature")]
    InvalidSignature,

    /// The webhook exceeded the maximum accepted body size.
    #[cfg(feature = "webhooks")]
    #[error("WhatsApp webhook body exceeds the size limit")]
    WebhookBodyTooLarge,

    /// The signed body did not contain a valid webhook envelope.
    #[cfg(feature = "webhooks")]
    #[error("invalid WhatsApp webhook envelope")]
    InvalidWebhookPayload,
}

impl Error {
    /// Returns the structured response when Meta returned an HTTP error.
    pub fn meta_error(&self) -> Option<&MetaError> {
        match self {
            Self::Api(error) => Some(error),
            _ => None,
        }
    }

    /// Whether the HTTP status or Meta code indicates invalid credentials.
    pub fn is_authentication_failure(&self) -> bool {
        self.meta_error()
            .is_some_and(|error| error.status == 401 || error.code == Some(190))
    }

    /// Whether Meta reported missing permissions for this operation.
    pub fn is_authorization_failure(&self) -> bool {
        !self.is_authentication_failure()
            && self.meta_error().is_some_and(|error| {
                error.status == 403 || matches!(error.code, Some(10 | 200 | 131005))
            })
    }

    /// Whether the response indicates a throttle, without implying that a retry is safe.
    pub fn is_rate_limited(&self) -> bool {
        self.meta_error().is_some_and(|error| {
            error.status == 429
                || matches!(
                    error.code,
                    Some(4 | 17 | 32 | 613 | 130429 | 131048 | 131056)
                )
        })
    }

    /// Whether an operation may have reached Meta without a trustworthy outcome.
    pub fn is_outcome_unknown(&self) -> bool {
        matches!(self, Self::Network | Self::Timeout | Self::Deserialization)
            || self
                .meta_error()
                .is_some_and(|error| (500..600).contains(&error.status))
    }
}

/// Structured Graph API error information. Formatting omits remote text and details.
pub struct MetaError {
    /// HTTP response status.
    pub status: u16,
    /// Graph or WhatsApp error code.
    pub code: Option<u32>,
    /// Optional Graph error subcode.
    pub subcode: Option<u32>,
    /// Graph error type, when supplied.
    pub error_type: Option<String>,
    /// Message returned by Meta with the configured bearer token removed.
    /// The text can still contain customer data.
    pub message: Option<String>,
    /// Endpoint-specific details with the configured bearer token removed.
    /// The data can still contain customer data.
    pub details: Option<Value>,
    /// Redacted trace identifier for correlation with Meta.
    pub trace_id: Option<String>,
    /// Raw Retry-After header, with credentials redacted.
    pub retry_after: Option<String>,
    /// Meta's transient flag, which provides no idempotency guarantee.
    pub is_transient: Option<bool>,
}

impl fmt::Display for MetaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "WhatsApp API returned HTTP {}", self.status)?;
        if let Some(code) = self.code {
            write!(formatter, " (Meta code {code})")?;
        }
        Ok(())
    }
}

impl fmt::Debug for MetaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MetaError")
            .field("status", &self.status)
            .field("code", &self.code)
            .field("subcode", &self.subcode)
            .field("is_transient", &self.is_transient)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
pub(crate) struct FailureEnvelope {
    pub(crate) error: Failure,
}

#[derive(Default, Deserialize)]
pub(crate) struct Failure {
    pub(crate) code: Option<u32>,
    #[serde(rename = "error_subcode")]
    pub(crate) subcode: Option<u32>,
    #[serde(rename = "type")]
    pub(crate) error_type: Option<String>,
    pub(crate) message: Option<String>,
    #[serde(rename = "error_data")]
    pub(crate) details: Option<Value>,
    #[serde(rename = "fbtrace_id")]
    pub(crate) trace_id: Option<String>,
    pub(crate) is_transient: Option<bool>,
}

pub(crate) fn redact(value: &str, secrets: &[&str]) -> String {
    if secrets
        .iter()
        .any(|secret| !secret.is_empty() && value.contains(secret))
    {
        return "[redacted]".to_owned();
    }
    value.to_owned()
}

pub(crate) fn redact_value(value: Value, secrets: &[&str]) -> Value {
    match value {
        Value::String(value) => Value::String(redact(&value, secrets)),
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|value| redact_value(value, secrets))
                .collect(),
        ),
        Value::Object(values) => Value::Object(
            values
                .into_iter()
                .map(|(key, value)| (redact(&key, secrets), redact_value(value, secrets)))
                .collect(),
        ),
        value => value,
    }
}
