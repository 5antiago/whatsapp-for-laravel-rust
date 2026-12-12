use std::collections::{HashMap, hash_map::Entry};
use std::fmt;
use std::sync::Arc;

use crate::client::ConfiguredClient;
use crate::{Error, PhoneNumberId, WhatsAppClient, WhatsAppConfig, WhatsAppConnectionsConfig};

const DEFAULT_CONNECTION: &str = "default";

/// The immutable set of WhatsApp connections configured for a Laravel application.
///
/// Resolve this from Laravel with [`crate::whatsapp_connections`] or with
/// `laravel::container::Inject<WhatsAppConnections>`.
#[derive(Clone)]
pub struct WhatsAppConnections(Arc<Connections>);

struct Connections {
    default: Option<Arc<str>>,
    by_name: HashMap<Arc<str>, ConfiguredClient>,
    by_phone: HashMap<PhoneNumberId, Arc<str>>,
}

impl fmt::Debug for WhatsAppConnections {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WhatsAppConnections")
            .finish_non_exhaustive()
    }
}

impl WhatsAppConnections {
    pub(crate) fn build(
        legacy: &WhatsAppConfig,
        named: &WhatsAppConnectionsConfig,
    ) -> Result<Self, Error> {
        let mut by_name = HashMap::new();
        let mut by_phone = HashMap::new();

        let default: Arc<str> = Arc::from(named.default.as_deref().unwrap_or(DEFAULT_CONNECTION));
        if named.connections.is_empty() && named.default.is_none() {
            if !legacy.webhook_enabled || legacy.has_outbound_settings() {
                let client = WhatsAppClient::configured(legacy.connection()?)?;
                by_phone.insert(client.phone_number_id().clone(), Arc::clone(&default));
                by_name.insert(Arc::clone(&default), client);
            } else {
                return Ok(Self(Arc::new(Connections {
                    default: None,
                    by_name,
                    by_phone,
                })));
            }
        }

        for (name, config) in &named.connections {
            if name.trim().is_empty() {
                return Err(Error::InvalidConfiguration(
                    "WhatsApp connection names must contain a non-whitespace character",
                ));
            }
            let name: Arc<str> = Arc::from(name.as_str());
            let Entry::Vacant(named_client) = by_name.entry(name.clone()) else {
                return Err(Error::DuplicateConnectionName);
            };
            let client = WhatsAppClient::configured(config.clone())?;
            let Entry::Vacant(phone) = by_phone.entry(client.phone_number_id().clone()) else {
                return Err(Error::AmbiguousConnection);
            };
            phone.insert(name);
            named_client.insert(client);
        }

        if !by_name.contains_key(default.as_ref()) {
            return Err(Error::MissingDefaultConnection);
        }
        Ok(Self(Arc::new(Connections {
            default: Some(default),
            by_name,
            by_phone,
        })))
    }

    pub(crate) fn len(&self) -> usize {
        self.0.by_name.len()
    }

    #[cfg(feature = "webhooks")]
    pub(crate) fn accepts_account(&self, account: &crate::BusinessAccountId) -> bool {
        let mut configured = false;
        for client in self.0.by_name.values() {
            if let Some(id) = client.business_account_id() {
                configured = true;
                if account == id {
                    return true;
                }
            }
        }
        !configured
    }

    /// Returns the configured default client, or an error for a webhook-only application.
    pub fn default_connection(&self) -> Result<WhatsAppClient, Error> {
        self.connection(
            self.0
                .default
                .as_deref()
                .ok_or(Error::MissingDefaultConnection)?,
        )
    }

    /// Looks up an explicitly named connection. Names are case-sensitive.
    pub fn connection(&self, name: &str) -> Result<WhatsAppClient, Error> {
        let (name, client) = self
            .0
            .by_name
            .get_key_value(name)
            .ok_or(Error::UnknownConnection)?;
        Ok(client.member(Arc::clone(name), self.clone()))
    }

    /// Looks up the connection for the given receiving business phone number ID.
    pub fn for_phone_number(&self, id: &PhoneNumberId) -> Result<WhatsAppClient, Error> {
        let name = self.0.by_phone.get(id).ok_or(Error::UnknownPhoneNumber)?;
        self.connection(name)
    }
}
