//! Typed WhatsApp Cloud API messaging, commerce, Flows and verified webhooks for Laravel Rust.
//!
//! Enable `management` for account and phone operations or `flow-endpoint`
//! for synchronous encrypted data exchange. Outbound builders need neither feature.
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

#[cfg(all(doctest, feature = "media", feature = "testing", feature = "webhooks"))]
#[doc = include_str!("../README.md")]
mod readme_examples {}

#[cfg(feature = "flow-endpoint")]
pub mod flow_endpoint;
#[cfg(feature = "management")]
pub mod management;
pub use messages::{
    CatalogMessage, FlowMessage, ProductListMessage, ProductMessage, ProductSection,
};
pub use types::{
    ApplicationId, BusinessPortfolioId, CatalogId, FlowId, ProductRetailerId, TemplateId,
    UploadHandle,
};
mod client;
mod config;
mod connection;
mod connections;
mod diagnostics;
mod error;
#[cfg(feature = "durable-inbox")]
mod inbox;
mod messages;
mod provider;
#[cfg(feature = "queue")]
mod queue;
#[cfg(feature = "queue")]
pub use queue::SendQueueOptions;
#[cfg(any(feature = "queue", feature = "notifications"))]
mod prepared_message;
mod reliability;
#[cfg(any(feature = "durable-inbox", feature = "delivery-tracking"))]
mod storage;
mod types;

#[cfg(feature = "webhooks")]
pub mod events;
#[cfg(feature = "media")]
pub mod media;
#[cfg(feature = "notifications")]
pub mod notifications;
#[cfg(feature = "testing")]
pub mod testing;
#[cfg(feature = "webhooks")]
pub mod webhooks;

pub use client::{Recipient, WhatsAppClient};
#[cfg(feature = "delivery-tracking")]
pub use client::{TrackedSend, TrackingOutcome};
#[cfg(feature = "delivery-tracking")]
pub mod deliveries;
pub use config::{WhatsAppConfig, WhatsAppConnectionsConfig};
pub use connection::ConnectionConfig;
pub use connections::WhatsAppConnections;
pub use error::{Error, MetaError};
pub use messages::{
    AcceptedMessage, AudioMessage, ButtonHeader, ButtonMessage, ButtonParameter, Contact,
    ContactAddress, ContactEmail, ContactName, ContactOrganization, ContactPhone, ContactUrl,
    DocumentMessage, ImageMessage, InteractiveMessage, ListMessage, ListSection, LocationMessage,
    MediaSource, Message, ReactionMessage, ReadResponse, SendResponse, TemplateMessage,
    TemplateParameter, TextMessage, VideoMessage, WhatsAppContact,
};
pub use provider::{WhatsAppServiceProvider, whatsapp, whatsapp_connections};
pub use types::{BusinessAccountId, CorrelationId, MediaId, MessageId, PhoneNumberId, WhatsAppId};

pub use reliability::{WebhookProcessingMode, WhatsAppReliabilityConfig};
