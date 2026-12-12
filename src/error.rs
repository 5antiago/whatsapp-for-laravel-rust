use std::fmt;

use serde::Deserialize;
use serde_json::Value;

/// An error raised by configuration, messaging, or webhook processing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Invalid management input. The request has not been sent.
    #[cfg(feature = "management")]
    #[error("invalid WhatsApp management request: {0}")]
    InvalidManagement(&'static str),
    /// Meta explicitly returned success=false.
    #[cfg(feature = "management")]
    #[error("WhatsApp management operation rejected")]
    ManagementRejected,
    /// Invalid page size, missing continuation, repeated cursor or exhausted budget.
    #[cfg(feature = "management")]
    #[error("invalid WhatsApp pagination or collection limit")]
    Pagination,
    /// Environment or connection settings are missing or invalid.
    #[error("invalid WhatsApp configuration: {0}")]
    InvalidConfiguration(&'static str),

    /// The requested connection name is absent from the application's configuration.
    #[error("unknown WhatsApp connection name; check the named connections configuration")]
    UnknownConnection,

    /// More than one connection uses the same configured name.
    #[error("duplicate WhatsApp connection name; configure a unique name for each connection")]
    DuplicateConnectionName,

    /// No default is configured, or the configured default is not registered.
    #[error("no default WhatsApp connection; configure one or select a named connection")]
    MissingDefaultConnection,

    /// No configured connection covers the requested receiving phone number.
    #[error("no WhatsApp connection for the receiving phone number")]
    UnknownPhoneNumber,

    /// More than one configured connection uses the same business phone number.
    #[error(
        "ambiguous WhatsApp phone number mapping; configure one connection per phone number ID"
    )]
    AmbiguousConnection,

    /// A Laravel operation lost or was called outside its application scope.
    #[error("a Laravel application scope is required for this WhatsApp operation")]
    ApplicationScope,

    /// The message, recipient, or identifier failed local validation.
    #[error("invalid WhatsApp message: {0}")]
    InvalidMessage(&'static str),

    /// An event or media ID belongs to another business phone number.
    #[error("select the WhatsApp client for the event or media's business phone number")]
    WrongPhoneNumber,

    /// The event lacks the client's configured business account ID.
    #[error("select the WhatsApp client for the receiving business account")]
    WrongBusinessAccount,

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

    /// A successful GET returned no content.
    #[error("WhatsApp GET returned an empty response")]
    EmptyReadResponse,

    /// A successful GET returned malformed JSON.
    #[error("WhatsApp GET returned invalid JSON")]
    InvalidReadJson,

    /// A successful GET returned an unusable response.
    #[error("WhatsApp GET returned an unexpected response format")]
    UnexpectedReadResponse,

    /// A successful HTTP response could not confirm a write.
    #[error("could not interpret the WhatsApp response; the operation outcome is unknown")]
    Deserialization,

    /// Meta rejected a request or returned an unexpected non-success status.
    #[error("{0}")]
    Api(Box<MetaError>),

    /// A media request failed at the indicated operation.
    #[cfg(feature = "media")]
    #[error("WhatsApp media {operation} failed: {source}")]
    Media {
        /// Operation that failed.
        operation: crate::media::MediaOperation,
        /// Redacted failure.
        #[source]
        source: Box<Error>,
    },

    /// The media MIME type or file format is unsupported.
    #[cfg(feature = "media")]
    #[error("unsupported WhatsApp media format")]
    UnsupportedMediaType,

    /// An upload or download exceeded the applicable limit or was empty.
    #[cfg(feature = "media")]
    #[error("WhatsApp media is empty or exceeds the {limit}-byte limit")]
    MediaSize {
        /// Maximum allowed byte count.
        limit: u64,
    },

    /// The remote download URL or response redirect failed the destination policy.
    #[cfg(feature = "media")]
    #[error("WhatsApp media download requires a trusted HTTPS destination without redirects")]
    UnsafeMediaUrl,

    /// Meta reported that binary content was unavailable after one URL refresh.
    #[cfg(feature = "media")]
    #[error("WhatsApp media is unavailable after refreshing an expired or missing download URL")]
    ExpiredMediaUrl {
        /// Final HTTP response from the content endpoint.
        #[source]
        source: Box<Error>,
    },

    /// The downloaded bytes did not match the advertised length or checksum.
    #[cfg(feature = "media")]
    #[error("WhatsApp media did not match its expected length or SHA-256 checksum")]
    MediaIntegrity,

    /// The destination is invalid or already exists.
    #[cfg(feature = "media")]
    #[error("choose a valid media destination that does not already exist")]
    UnsafeMediaDestination,

    /// A caller-provided upload file could not be read or was invalid.
    #[cfg(feature = "media")]
    #[error("WhatsApp media upload requires a readable regular file and a valid filename")]
    MediaInput,

    /// The destination file could not be prepared, written, or published.
    #[cfg(feature = "media")]
    #[error("could not write the WhatsApp media destination")]
    MediaOutput,

    /// The local Laravel rate limiter rejected a send before it contacted Meta.
    #[error("the configured WhatsApp send limit was reached")]
    LocalRateLimited {
        /// Earliest suggested retry delay in seconds.
        retry_after_seconds: u64,
    },

    /// Laravel could not complete the optional read-only queue check.
    #[error("WhatsApp queue probe failed; check the configured Laravel backend")]
    OperationalQueueProbe,

    /// Laravel could not encrypt or decrypt a captured webhook payload.
    #[error(
        "WhatsApp webhook payload encryption failed; check Laravel APP_KEY and APP_PREVIOUS_KEYS"
    )]
    WebhookEncryption,

    /// A local send budget was configured, but its cache did not accept the check.
    #[error("the Laravel cache could not enforce the configured WhatsApp send limit")]
    RateLimiterUnavailable,

    /// An enabled reliability operation could not use the configured database.
    #[cfg(any(feature = "durable-inbox", feature = "delivery-tracking"))]
    #[error("WhatsApp persistence is unavailable; check the database and WhatsApp migrations")]
    Persistence,

    /// Laravel did not accept a WhatsApp job.
    #[cfg(feature = "queue")]
    #[error("WhatsApp could not submit a job; check the configured Laravel queue")]
    QueueUnavailable,

    /// A queued message did not fit the payload limit or application encryption was unavailable.
    #[cfg(feature = "queue")]
    #[error(
        "could not encode or decrypt the WhatsApp job; check its size and the Laravel application keys"
    )]
    QueuePayload,

    /// A verified event could not be processed by the worker.
    #[cfg(all(feature = "webhooks", feature = "queue"))]
    #[error("WhatsApp webhook event processing failed")]
    WebhookProcessingFailed,

    /// The normalized events exceed the processing mode's bounded payload budget.
    #[cfg(feature = "webhooks")]
    #[error("WhatsApp webhook exceeds the configured processing mode's payload budget")]
    WebhookProcessingLimit,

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
    #[cfg(any(feature = "management", feature = "media"))]
    pub(crate) fn read_response<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Self> {
        if bytes.trim_ascii().is_empty() {
            return Err(Self::EmptyReadResponse);
        }
        serde_json::from_slice(bytes).map_err(|error| {
            if error.is_data() && serde_json::from_slice::<serde::de::IgnoredAny>(bytes).is_ok() {
                Self::UnexpectedReadResponse
            } else {
                Self::InvalidReadJson
            }
        })
    }

    pub(crate) fn api(
        status: u16,
        body: &[u8],
        retry_after: Option<String>,
        secrets: &[&str],
    ) -> Self {
        let remote = serde_json::from_slice::<FailureEnvelope>(body)
            .map(|body| body.error)
            .unwrap_or_default();
        let redact = |value: String| redact(&value, secrets);
        Self::Api(Box::new(MetaError {
            status,
            code: remote.code,
            subcode: remote.subcode,
            error_type: remote.error_type.map(redact),
            message: remote.message.map(redact),
            details: remote.details.map(|data| redact_value(data, secrets)),
            trace_id: remote.trace_id.map(redact),
            retry_after: retry_after.map(redact),
            is_transient: remote.is_transient,
        }))
    }

    /// Returns the structured response when Meta returned an HTTP error.
    pub fn meta_error(&self) -> Option<&MetaError> {
        match self {
            Self::Api(error) => Some(error),
            #[cfg(feature = "media")]
            Self::Media { source, .. } | Self::ExpiredMediaUrl { source } => source.meta_error(),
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
        matches!(self, Self::LocalRateLimited { .. })
            || self.meta_error().is_some_and(|error| {
                error.status == 429
                    || matches!(
                        error.code,
                        Some(4 | 17 | 32 | 613 | 130429 | 131048 | 131056)
                    )
            })
    }

    /// Whether an operation may have reached Meta without a trustworthy outcome.
    pub fn is_outcome_unknown(&self) -> bool {
        #[cfg(feature = "media")]
        if let Self::Media { operation, source } = self {
            return matches!(
                operation,
                crate::media::MediaOperation::Upload | crate::media::MediaOperation::Delete
            ) && source.is_outcome_unknown();
        }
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
