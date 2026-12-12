use std::fmt;
use std::time::Duration;

use url::{Host, Url};

use crate::{BusinessAccountId, Error, PhoneNumberId};

const GRAPH_BASE_URL: &str = "https://graph.facebook.com";

/// Settings for one outbound connection. Validated when used to build a client.
#[derive(Clone)]
pub struct ConnectionConfig {
    #[cfg(feature = "management")]
    management_token: Option<String>,
    access_token: String,
    phone_number_id: String,
    api_version: String,
    business_account_id: Option<String>,
    timeout: Duration,
    base_url: String,
    rate_limit_per_minute: Option<u32>,
}

impl ConnectionConfig {
    /// Uses Meta's HTTPS endpoint and a default timeout of 30 seconds.
    pub fn new(
        access_token: impl Into<String>,
        phone_number_id: impl AsRef<str>,
        api_version: impl Into<String>,
    ) -> Self {
        Self {
            #[cfg(feature = "management")]
            management_token: None,
            access_token: access_token.into(),
            phone_number_id: phone_number_id.as_ref().to_owned(),
            api_version: api_version.into(),
            business_account_id: None,
            timeout: Duration::from_secs(30),
            base_url: GRAPH_BASE_URL.to_owned(),
            rate_limit_per_minute: None,
        }
    }

    /// Select a dedicated credential for management requests on this connection.
    #[cfg(feature = "management")]
    pub fn management_token(mut self, token: impl Into<String>) -> Self {
        self.management_token = Some(token.into());
        self
    }

    /// Associates an optional business account with this connection.
    pub fn business_account_id(mut self, id: impl AsRef<str>) -> Self {
        self.business_account_id = Some(id.as_ref().to_owned());
        self
    }

    /// Sets a positive outbound HTTP timeout.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides the destination for controlled tests or an explicitly trusted HTTPS endpoint.
    ///
    /// Plain HTTP is restricted to loopback hosts.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Overrides the application's per-minute send budget. Zero disables it for this phone.
    ///
    /// A positive budget requires Laravel's rate limiter and a cache store with compare-and-swap.
    pub fn rate_limit_per_minute(mut self, attempts: u32) -> Self {
        self.rate_limit_per_minute = Some(attempts);
        self
    }

    pub(crate) fn validate(self) -> Result<Connection, Error> {
        if self.access_token.is_empty()
            || !self
                .access_token
                .bytes()
                .all(|byte| byte.is_ascii_graphic())
        {
            return Err(Error::InvalidConfiguration(
                "WHATSAPP_ACCESS_TOKEN must be a nonempty bearer token without whitespace",
            ));
        }
        let phone_number_id = PhoneNumberId::new(self.phone_number_id).map_err(|_| {
            Error::InvalidConfiguration("WHATSAPP_PHONE_NUMBER_ID must contain decimal digits")
        })?;
        let business_account_id = self
            .business_account_id
            .map(BusinessAccountId::new)
            .transpose()
            .map_err(|_| {
                Error::InvalidConfiguration(
                    "WHATSAPP_BUSINESS_ACCOUNT_ID must contain decimal digits",
                )
            })?;
        if !valid_version(&self.api_version) {
            return Err(Error::InvalidConfiguration(
                "WHATSAPP_API_VERSION must use the Graph version format, for example v27.0",
            ));
        }
        if self.timeout.is_zero() || self.timeout > Duration::from_secs(u64::from(u32::MAX)) {
            return Err(Error::InvalidConfiguration(
                "WHATSAPP_TIMEOUT must be greater than zero and at most 4294967295 seconds",
            ));
        }

        let invalid_url = || {
            Error::InvalidConfiguration(
                "the Graph base URL must use HTTPS (or HTTP on loopback) without credentials, query, or fragment",
            )
        };
        let mut endpoint = Url::parse(&self.base_url).map_err(|_| invalid_url())?;
        let loopback = match endpoint.host() {
            Some(Host::Domain("localhost")) => true,
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            _ => false,
        };
        if endpoint.host().is_none()
            || !(endpoint.scheme() == "https" || endpoint.scheme() == "http" && loopback)
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(invalid_url());
        }
        endpoint
            .path_segments_mut()
            .map_err(|_| invalid_url())?
            .pop_if_empty()
            .push(&self.api_version);

        #[cfg(feature = "management")]
        if self
            .management_token
            .as_ref()
            .is_some_and(|t| t.is_empty() || !t.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(Error::InvalidConfiguration("invalid management token"));
        }
        Ok(Connection {
            #[cfg(feature = "management")]
            management_token: self.management_token,
            access_token: self.access_token,
            phone_number_id,
            business_account_id,
            timeout: self.timeout,
            graph: endpoint,
            rate_limit_per_minute: self.rate_limit_per_minute,
        })
    }
}

impl fmt::Debug for ConnectionConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectionConfig")
            .finish_non_exhaustive()
    }
}

fn valid_version(version: &str) -> bool {
    version
        .strip_prefix('v')
        .and_then(|version| version.split_once('.'))
        .is_some_and(|(major, minor)| {
            major.parse::<u16>().is_ok_and(|version| version > 0)
                && !major.starts_with('0')
                && major.bytes().all(|byte| byte.is_ascii_digit())
                && !minor.is_empty()
                && minor.bytes().all(|byte| byte.is_ascii_digit())
        })
}

pub(crate) struct Connection {
    #[cfg(feature = "management")]
    pub(crate) management_token: Option<String>,
    pub(crate) access_token: String,
    pub(crate) phone_number_id: PhoneNumberId,
    pub(crate) business_account_id: Option<BusinessAccountId>,
    pub(crate) timeout: Duration,
    graph: Url,
    pub(crate) rate_limit_per_minute: Option<u32>,
}

impl Connection {
    pub(crate) fn secrets(&self) -> [&str; 2] {
        #[cfg(feature = "management")]
        let extra = self.management_token.as_deref().unwrap_or("");
        #[cfg(not(feature = "management"))]
        let extra = "";
        [&self.access_token, extra]
    }

    pub(crate) fn endpoint(&self, segments: &[&str]) -> Url {
        let mut url = self.graph.clone();
        url.path_segments_mut()
            .expect("validated Graph URL is hierarchical")
            .extend(segments.iter().copied());
        url
    }

    #[cfg(feature = "media")]
    pub(crate) fn allows_download(&self, url: &Url) -> bool {
        self.graph.scheme() == "http" && self.graph.origin() == url.origin()
            || url.scheme() == "https"
                && url.port_or_known_default() == Some(443)
                && url.host_str() == Some("lookaside.fbsbx.com")
                && matches!(
                    url.path(),
                    "/whatsapp_business/attachments" | "/whatsapp_business/attachments/"
                )
    }
}
