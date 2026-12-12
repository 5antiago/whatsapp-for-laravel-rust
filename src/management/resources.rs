use super::{Graph, List};
use crate::{BusinessAccountId, CatalogId, Error, PhoneNumberId, WhatsAppClient};
use serde::Deserialize;
use serde_json::Value;

mod profile;
mod templates;
pub use profile::*;
pub use templates::*;

impl WhatsAppClient {
    /// Inspect the configured WhatsApp Business Account.
    pub fn business(&self) -> Business<'_> {
        Business(Graph(self))
    }
    /// Inspect the selected phone or list phones on its configured account.
    pub fn phone_numbers(&self) -> PhoneNumbers<'_> {
        PhoneNumbers(Graph(self))
    }
    /// Manage the selected phone's business profile.
    pub fn profile(&self) -> Profile<'_> {
        Profile(Graph(self))
    }
    /// Manage templates independently of sending approved messages.
    pub fn templates(&self) -> Templates<'_> {
        Templates(Graph(self))
    }
    /// Inspect linked catalogs and manage the phone's commerce settings.
    pub fn commerce(&self) -> Commerce<'_> {
        Commerce(Graph(self))
    }
}

/// Read-only WABA operations.
pub struct Business<'a>(Graph<'a>);

/// Fields can be absent when Meta does not expose them to this application.
#[derive(Deserialize)]
pub struct BusinessAccount {
    /// WhatsApp Business Account identifier.
    pub id: BusinessAccountId,
    /// Account display name.
    pub name: Option<String>,
    /// Account status as reported by Meta.
    pub status: Option<String>,
    /// Meta timezone identifier.
    pub timezone_id: Option<String>,
    /// Verification status of the owning business.
    pub business_verification_status: Option<String>,
    /// Relationship to the owning business.
    pub ownership_type: Option<String>,
    /// Business-wide messaging tier.
    pub whatsapp_business_manager_messaging_limit: Option<String>,
    /// Send capability and provider diagnostics.
    pub health_status: Option<Value>,
}

/// An application subscribed to the WABA's webhooks.
#[derive(Deserialize)]
pub struct Subscription {
    /// Application metadata, which can contain sensitive URLs.
    pub whatsapp_business_api_data: Option<Value>,
    /// Optional callback override. Treat as sensitive.
    pub override_callback_uri: Option<String>,
}

impl<'a> Business<'a> {
    /// Fetch account information without changing any settings.
    pub async fn get(&self) -> Result<BusinessAccount, Error> {
        let id = self.0.waba()?;
        let fields = "id,name,status,timezone_id,business_verification_status,ownership_type,whatsapp_business_manager_messaging_limit,health_status";
        let account: BusinessAccount = self.0.get(id, &[("fields", fields)]).await?;
        if account.id.as_str() != id {
            return Err(Error::WrongBusinessAccount);
        }
        Ok(account)
    }
    /// List subscribed applications without modifying subscriptions.
    pub fn subscriptions(&self) -> Result<List<'a, Subscription>, Error> {
        Ok(self.0.list(&format!("{}/subscribed_apps", self.0.waba()?)))
    }
}

/// Phone number inspection.
pub struct PhoneNumbers<'a>(Graph<'a>);

/// Business phone information. Provider codes remain open to new values.
#[derive(Deserialize)]
pub struct BusinessPhone {
    /// Graph phone number identifier.
    pub id: PhoneNumberId,
    /// Display name.
    pub verified_name: Option<String>,
    /// Formatted phone number.
    pub display_phone_number: Option<String>,
    /// Current verification status.
    pub code_verification_status: Option<String>,
    /// Quality rating reported by Meta.
    pub quality_rating: Option<String>,
    /// Whether the number is live or a sandbox number.
    pub account_mode: Option<String>,
    /// Status returned by the WABA phone list.
    pub status: Option<String>,
    /// Display name certification state on the phone node.
    pub name_status: Option<String>,
    /// Messaging tier as returned on the account edge.
    pub messaging_limit_tier: Option<String>,
    /// Official business designation when disclosed.
    pub is_official_business_account: Option<bool>,
    /// Hosting platform. The WABA edge calls this host_platform.
    #[serde(alias = "host_platform")]
    pub platform_type: Option<String>,
    /// Provider-reported throughput.
    pub throughput: Option<Throughput>,
}

/// Phone-specific throughput information.
#[derive(Deserialize)]
pub struct Throughput {
    /// The current tier, without a hardcoded capacity.
    pub level: Option<String>,
}

/// Account mode for the WABA phone list. Unknown response codes remain readable.
#[derive(serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AccountMode {
    /// Production number.
    Live,
    /// Test number.
    Sandbox,
}

impl List<'_, BusinessPhone> {
    /// Restrict this account edge to one phone mode.
    pub fn account_mode(self, mode: AccountMode) -> Self {
        let filters = serde_json::json!([{"field":"account_mode","operator":"EQUAL","value":mode}]);
        self.param("filtering", &filters.to_string())
    }
}
const PHONE_LIST_FIELDS: &str = concat!(
    "id,verified_name,display_phone_number,code_verification_status,quality_rating,",
    "account_mode,host_platform,status,messaging_limit_tier,is_official_business_account"
);
const PHONE_FIELDS: &str = "id,verified_name,display_phone_number,code_verification_status,quality_rating,name_status,throughput";
impl<'a> PhoneNumbers<'a> {
    /// List phones on the configured WABA.
    pub fn list(&self) -> Result<List<'a, BusinessPhone>, Error> {
        Ok(self
            .0
            .list(&format!("{}/phone_numbers", self.0.waba()?))
            .param("fields", PHONE_LIST_FIELDS))
    }
    /// Inspect only the selected connection's phone. Use list for the WABA's other numbers.
    pub async fn get(&self) -> Result<BusinessPhone, Error> {
        let phone: BusinessPhone = self
            .0
            .get(self.0.phone(), &[("fields", PHONE_FIELDS)])
            .await?;
        if phone.id.as_str() != self.0.phone() {
            return Err(Error::WrongPhoneNumber);
        }
        Ok(phone)
    }
}

/// WhatsApp commerce operations.
pub struct Commerce<'a>(Graph<'a>);

/// A product catalog already connected to this WABA.
#[derive(Deserialize)]
pub struct Catalog {
    /// Linked catalog.
    pub id: CatalogId,
    /// Catalog name when visible.
    pub name: Option<String>,
}

/// Phone-scoped commerce flags.
#[derive(Deserialize)]
pub struct CommerceSettings {
    /// Whether customers can build a cart.
    pub is_cart_enabled: Option<bool>,
    /// Whether the linked catalog is visible.
    pub is_catalog_visible: Option<bool>,
}

#[derive(Deserialize)]
struct Records<T> {
    data: Vec<T>,
}
impl<T> Records<T> {
    fn one(mut self) -> Result<T, Error> {
        if self.data.len() != 1 {
            return Err(Error::Deserialization);
        }
        self.data.pop().ok_or(Error::Deserialization)
    }
}

impl<'a> Commerce<'a> {
    /// List linked catalogs. This never links or unlinks a catalog.
    pub fn catalogs(&self) -> Result<List<'a, Catalog>, Error> {
        Ok(self
            .0
            .list::<Catalog>(&format!("{}/product_catalogs", self.0.waba()?))
            .bind(|item, account| item.id.bind(account))
            .param("fields", "id,name"))
    }
    fn path(&self) -> String {
        format!("{}/whatsapp_commerce_settings", self.0.phone())
    }
    /// Read the selected phone's commerce settings where available.
    /// An empty data array leaves both flags unknown.
    pub async fn settings(&self) -> Result<CommerceSettings, Error> {
        let mut response: Value = self.0.get(&self.path(), &[]).await?;
        if response.get("error").is_some() {
            return Err(Error::UnexpectedReadResponse);
        }
        let Some(Value::Array(rows)) = response.get_mut("data") else {
            return Err(Error::UnexpectedReadResponse);
        };
        match rows.as_mut_slice() {
            [] => Ok(CommerceSettings {
                is_cart_enabled: None,
                is_catalog_visible: None,
            }),
            [row]
                if row.get("is_cart_enabled").is_some()
                    || row.get("is_catalog_visible").is_some()
                    || row.get("id").is_some_and(Value::is_string) =>
            {
                serde_json::from_value(row.take()).map_err(|_| Error::UnexpectedReadResponse)
            }
            _ => Err(Error::UnexpectedReadResponse),
        }
    }
    /// Set only the supplied commerce flags on the selected phone.
    pub async fn update_settings(&self, settings: CommerceSettings) -> Result<(), Error> {
        let mut query = Vec::new();
        for (name, flag) in [
            ("is_cart_enabled", settings.is_cart_enabled),
            ("is_catalog_visible", settings.is_catalog_visible),
        ] {
            if let Some(value) = flag {
                query.push((name, if value { "true" } else { "false" }));
            }
        }
        if query.is_empty() {
            return Err(Error::InvalidManagement(
                "specify at least one commerce setting",
            ));
        }
        self.0.update_query(&self.path(), &query).await
    }
}

fn check_text(value: &str, max: usize, error: &'static str) -> Result<(), Error> {
    if value.trim().is_empty() || value.chars().count() > max {
        return Err(Error::InvalidManagement(error));
    }
    Ok(())
}
fn web_url(value: &str) -> bool {
    (value.starts_with("https://") || value.starts_with("http://"))
        && url::Url::parse(value)
            .is_ok_and(|u| u.has_host() && u.username().is_empty() && u.password().is_none())
}
