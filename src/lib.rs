//! Typed WhatsApp Cloud API messaging and verified webhooks for Laravel Rust.
//!
//! ```no_run
//! use whatsapp_for_laravel_rust::{Message, WhatsAppServiceProvider, whatsapp};
//!
//! let app = laravel::Application::configure().with_providers(|providers| {
//!     providers.add(WhatsAppServiceProvider);
//! });
//!
//! async fn send_order_update() -> laravel::Result<()> {
//!     let client = whatsapp().await?;
//!     client.to("5492641234567")
//!         .send(Message::template("order_confirmed", "es_AR").body(["John", "ORD-1024"]))
//!         .await?;
//!     Ok(())
//! }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(all(doctest, feature = "testing", feature = "webhooks"))]
#[doc = include_str!("../README.md")]
mod readme_examples {}

mod client;
mod config;
mod connection;
mod error;
mod messages;
mod provider;
mod types;

#[cfg(feature = "webhooks")]
pub mod events;
#[cfg(feature = "testing")]
pub mod testing;
#[cfg(feature = "webhooks")]
pub mod webhooks;

pub use client::{Recipient, WhatsAppClient};
pub use config::WhatsAppConfig;
pub use connection::ConnectionConfig;
pub use error::{Error, MetaError};
pub use messages::{
    AcceptedMessage, ButtonParameter, MediaSource, Message, ReadResponse, SendResponse,
    TemplateMessage, TemplateParameter, TextMessage, WhatsAppContact,
};
pub use provider::{WhatsAppServiceProvider, whatsapp};
pub use types::{BusinessAccountId, MediaId, MessageId, PhoneNumberId, WhatsAppId};
