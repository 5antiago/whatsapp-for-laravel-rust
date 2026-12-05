//! Webhook verification, Laravel route handlers, and authenticated event processing.

mod handlers;
pub(crate) mod incoming;
mod payload;
mod signature;

pub use handlers::{receive, verify};
pub use payload::{VerifiedWebhook, WebhookEvent};

/// Largest webhook body accepted by the package, in bytes.
pub const MAX_BODY_BYTES: usize = 3_000_000;
