use std::fmt;
use std::time::Duration;

use crate::{ConnectionConfig, Error};

/// Application configuration registered in Laravel's typed configuration store.
///
/// A provider loads these defaults from the environment. Applications can override
/// them in `ApplicationBuilder::with_config`.
#[derive(Clone, laravel::config::Section)]
pub struct WhatsAppConfig {
    /// Bearer credential for the configured phone number.
    #[env("WHATSAPP_ACCESS_TOKEN")]
    pub access_token: Option<String>,
    /// Meta business phone number ID.
    #[env("WHATSAPP_PHONE_NUMBER_ID")]
    pub phone_number_id: Option<String>,
    /// Optional business account ID for account-specific operations.
    #[env("WHATSAPP_BUSINESS_ACCOUNT_ID")]
    pub business_account_id: Option<String>,
    /// Explicit Graph API version, such as `v27.0`.
    #[env("WHATSAPP_API_VERSION")]
    pub api_version: Option<String>,
    /// Outbound operation timeout in seconds.
    #[env("WHATSAPP_TIMEOUT", default = 30)]
    pub timeout_seconds: u32,
    /// Enable the subscription and event webhook routes.
    #[env("WHATSAPP_WEBHOOK_ENABLED", default = false)]
    pub webhook_enabled: bool,
    /// Absolute application path for both webhook routes.
    #[env("WHATSAPP_WEBHOOK_PATH", default = "/webhooks/whatsapp")]
    pub webhook_path: String,
    /// Meta App Secret used for webhook HMAC verification.
    #[env("WHATSAPP_APP_SECRET")]
    pub app_secret: Option<String>,
    /// Operator-chosen value for the Meta subscription challenge.
    #[env("WHATSAPP_VERIFY_TOKEN")]
    pub verify_token: Option<String>,
}

impl fmt::Debug for WhatsAppConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WhatsAppConfig")
            .field("webhook_enabled", &self.webhook_enabled)
            .field("timeout_seconds", &self.timeout_seconds)
            .finish_non_exhaustive()
    }
}

impl WhatsAppConfig {
    pub(crate) fn has_outbound_settings(&self) -> bool {
        self.access_token.is_some() || self.phone_number_id.is_some() || self.api_version.is_some()
    }

    pub(crate) fn connection(&self) -> Result<ConnectionConfig, Error> {
        let required = |value: &Option<String>, message| {
            value.clone().ok_or(Error::InvalidConfiguration(message))
        };
        let connection = ConnectionConfig::new(
            required(
                &self.access_token,
                "set WHATSAPP_ACCESS_TOKEN for outbound messaging",
            )?,
            required(
                &self.phone_number_id,
                "set WHATSAPP_PHONE_NUMBER_ID for outbound messaging",
            )?,
            required(
                &self.api_version,
                "set WHATSAPP_API_VERSION for outbound messaging",
            )?,
        )
        .timeout(Duration::from_secs(u64::from(self.timeout_seconds)));
        Ok(match &self.business_account_id {
            Some(id) => connection.business_account_id(id),
            None => connection,
        })
    }

    pub(crate) fn validate_webhook(&self) -> Result<(), Error> {
        if !self.webhook_enabled {
            return Ok(());
        }
        #[cfg(not(feature = "webhooks"))]
        return Err(Error::InvalidConfiguration(
            "WHATSAPP_WEBHOOK_ENABLED requires the webhooks Cargo feature",
        ));
        #[cfg(feature = "webhooks")]
        {
            if self
                .app_secret
                .as_ref()
                .is_none_or(|secret| secret.trim().is_empty())
            {
                return Err(Error::InvalidConfiguration(
                    "set WHATSAPP_APP_SECRET when webhooks are enabled",
                ));
            }
            if self
                .verify_token
                .as_ref()
                .is_none_or(|token| token.trim().is_empty())
            {
                return Err(Error::InvalidConfiguration(
                    "set WHATSAPP_VERIFY_TOKEN when webhooks are enabled",
                ));
            }
            if !valid_webhook_path(&self.webhook_path) {
                return Err(Error::InvalidConfiguration(
                    "WHATSAPP_WEBHOOK_PATH must be an absolute static path such as /webhooks/whatsapp",
                ));
            }
            Ok(())
        }
    }
}

/// Programmatic outbound settings for an application with named connections.
///
/// Install this section with `config.set(...)` in `ApplicationBuilder::with_config`.
/// Once a named connection is configured, this section supplies all outbound settings.
/// [`WhatsAppConfig`] still supplies webhook signing and verification settings.
#[derive(Clone, Default)]
pub struct WhatsAppConnectionsConfig {
    pub(crate) default: Option<String>,
    pub(crate) connections: Vec<(String, ConnectionConfig)>,
}

impl WhatsAppConnectionsConfig {
    /// Creates an empty section, which uses the legacy outbound configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connection by name. The provider validates names and settings at boot.
    pub fn with_connection(mut self, name: impl Into<String>, config: ConnectionConfig) -> Self {
        self.connections.push((name.into(), config));
        self
    }

    /// Selects the connection used by [`crate::whatsapp`] and `Inject<WhatsAppClient>`.
    ///
    /// If this builder is omitted, a connection named `default` is required.
    pub fn with_default(mut self, name: impl Into<String>) -> Self {
        self.default = Some(name.into());
        self
    }
}

#[cfg(feature = "webhooks")]
fn valid_webhook_path(path: &str) -> bool {
    path.strip_prefix('/').is_some_and(|path| {
        path.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && segment.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
                })
        })
    })
}
