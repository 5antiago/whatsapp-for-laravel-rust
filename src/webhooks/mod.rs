//! Webhook verification, Laravel route handlers, and authenticated event processing.

mod dispatch;
mod handlers;
pub(crate) mod incoming;
pub(crate) mod normalized;
mod payload;
#[cfg(feature = "queue")]
pub(crate) mod queued;
mod signature;

pub use handlers::{receive, verify};
pub use payload::{VerifiedWebhook, WebhookEvent};

/// Largest webhook body accepted by the package, in bytes.
pub const MAX_BODY_BYTES: usize = 3_000_000;

const MAX_ASYNC_EVENTS: usize = 1_000;
