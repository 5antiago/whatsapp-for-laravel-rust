use super::{Body, Graph, List};
use crate::{Error, FlowId, WhatsAppClient};
use laravel::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use tokio::io::AsyncReadExt;

const MAX_JSON: usize = 1024 * 1024;
const INVALID: Error =
    Error::InvalidManagement("expected Flow JSON up to 1 MiB with version and nonempty screens");

/// Application-defined Flow JSON, independent of Graph and data API versions.
pub struct FlowDefinition(Vec<u8>);
impl FlowDefinition {
    /// Serializes a JSON value or an application structure.
    pub fn new(value: &impl Serialize) -> Result<Self, Error> {
        let bytes = serde_json::to_vec(value).map_err(|_| Error::Serialization)?;
        Self::parse(bytes)
    }
    /// Reads a bounded UTF-8 JSON document.
    pub async fn from_file(path: impl AsRef<Path>) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|_| Error::InvalidManagement("cannot open Flow definition"))?;
        file.take(MAX_JSON as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| INVALID)?;
        Self::parse(bytes)
    }
    fn parse(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > MAX_JSON {
            return Err(INVALID);
        }
        let doc: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        if doc["version"].as_str().is_none_or(|v| v.trim().is_empty())
            || doc["screens"]
                .as_array()
                .is_none_or(|s| s.is_empty() || !s.iter().all(Value::is_object))
        {
            return Err(INVALID);
        }
        Ok(Self(bytes))
    }
}

/// Use case submitted when creating a draft.
#[derive(Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FlowCategory {
    /// Register a user.
    SignUp,
    /// Authenticate a user.
    SignIn,
    /// Schedule an appointment.
    AppointmentBooking,
    /// Collect leads.
    LeadGeneration,
    /// Contact a business.
    ContactUs,
    /// Request support.
    CustomerSupport,
    /// Collect feedback.
    Survey,
    /// Another use case.
    Other,
}

/// State observed at Meta. Only Meta can authorize a transition.
#[derive(Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FlowStatus {
    /// Editable.
    Draft,
    /// Live.
    Published,
    /// Retired.
    Deprecated,
    /// Unhealthy endpoint.
    Blocked,
    /// Limited availability.
    Throttled,
    /// Unrecognized state.
    #[serde(other)]
    Unknown,
}

/// Flow details. Treat validation and health information as sensitive.
#[derive(Deserialize)]
pub struct Flow {
    /// Graph object ID.
    pub id: FlowId,
    /// Display name.
    pub name: String,
    /// Server lifecycle state.
    pub status: FlowStatus,
    /// Categories returned by Meta.
    pub categories: Option<Vec<String>>,
    /// Detailed provider findings including pointers and positions.
    pub validation_errors: Option<Vec<Value>>,
    /// Delivery health by entity.
    pub health_status: Option<Value>,
    /// Flow JSON version.
    pub json_version: Option<String>,
    /// Endpoint protocol version.
    pub data_api_version: Option<String>,
    /// Application endpoint when configured.
    pub endpoint_uri: Option<String>,
}

/// Uploaded definition validation. Inspect errors even when success is true.
#[derive(Deserialize)]
pub struct FlowValidation {
    /// Whether the upload succeeded.
    pub success: bool,
    /// Findings as returned by the compiler.
    #[serde(default)]
    pub validation_errors: Vec<Value>,
}

/// Asset metadata. URLs are untrusted and never followed.
#[derive(Deserialize)]
pub struct FlowAsset {
    /// Filename.
    pub name: String,
    /// Provider format.
    pub asset_type: String,
    /// Sensitive, short-lived URL.
    pub download_url: String,
}

/// Flow operations on this connection.
pub struct Flows<'a>(Graph<'a>);
impl WhatsAppClient {
    /// Access the WhatsApp Flows management interface.
    pub fn flows(&self) -> Flows<'_> {
        Flows(Graph(self))
    }
}
impl<'a> Flows<'a> {
    /// List drafts and live or retired resources on the configured account.
    pub fn list(&self) -> Result<List<'a, Flow>, Error> {
        Ok(self
            .0
            .list::<Flow>(&format!("{}/flows", self.0.waba()?))
            .bind(|item, account| item.id.bind(account)))
    }
    /// Create an unpublished draft.
    pub async fn create(&self, name: &str, category: FlowCategory) -> Result<FlowId, Error> {
        #[derive(Deserialize)]
        struct Created {
            id: FlowId,
        }
        if name.trim().is_empty() {
            return Err(Error::InvalidManagement("missing Flow name"));
        }
        let mut created: Created = self
            .0
            .post(
                &format!("{}/flows", self.0.waba()?),
                json!({"name":name,"categories":[category]}),
            )
            .await?;
        if let Some(account) = self.0.account() {
            created.id.bind(account);
        }
        Ok(created.id)
    }
    /// Retrieve detailed validation and health information.
    pub async fn get(&self, id: &FlowId) -> Result<Flow, Error> {
        id.check_account(self.0.account())?;
        let fields = "id,name,status,categories,validation_errors,health_status,json_version,data_api_version,endpoint_uri";
        let flow: Flow = self.0.get(id.as_str(), &[("fields", fields)]).await?;
        if &flow.id != id {
            return Err(Error::UnexpectedReadResponse);
        }
        Ok(Flow {
            id: id.clone(),
            ..flow
        })
    }
    /// Return a temporary preview link without invalidating existing links.
    pub async fn preview(&self, id: &FlowId) -> Result<String, Error> {
        id.check_account(self.0.account())?;
        let result: Value = self
            .0
            .get(id.as_str(), &[("fields", "preview.invalidate(false)")])
            .await?;
        result["preview"]["preview_url"]
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::UnexpectedReadResponse)
    }
    /// Update a draft name without changing categories.
    pub async fn rename(&self, id: &FlowId, name: &str) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        if name.trim().is_empty() {
            return Err(Error::InvalidManagement("missing Flow name"));
        }
        self.0.update(id.as_str(), json!({"name":name})).await
    }
    /// Assign a trusted HTTPS data exchange URL to an editable Flow.
    /// The application must control this public route.
    pub async fn set_endpoint(&self, id: &FlowId, url: &str) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        let valid = url::Url::parse(url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
                && u.fragment().is_none()
        });
        if !valid {
            return Err(Error::InvalidManagement(
                "expected an HTTPS Flow endpoint without credentials or fragments",
            ));
        }
        self.0
            .update(id.as_str(), json!({"endpoint_uri":url}))
            .await
    }
    /// Replace the definition of an editable draft.
    pub async fn upload_json(
        &self,
        id: &FlowId,
        definition: FlowDefinition,
    ) -> Result<FlowValidation, Error> {
        id.check_account(self.0.account())?;
        let result: FlowValidation = self
            .0
            .request(
                Method::POST,
                &format!("{}/assets", id.as_str()),
                &[],
                Body::Definition(definition.0),
            )
            .await?;
        if !result.validation_errors.is_empty() || !result.success {
            metrics::counter!("whatsapp.flows.validation_failures").increment(1);
        }
        Ok(result)
    }
    /// List attached files without downloading them.
    pub fn assets(&self, id: &FlowId) -> Result<List<'a, FlowAsset>, Error> {
        id.check_account(self.0.account())?;
        Ok(self.0.list(&format!("{}/assets", id.as_str())))
    }
    /// Irreversibly publish a draft.
    pub async fn publish(&self, id: &FlowId) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        self.0
            .update(&format!("{}/publish", id.as_str()), json!({}))
            .await
    }
    /// Permanently retire a published Flow.
    pub async fn deprecate(&self, id: &FlowId) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        self.0
            .update(&format!("{}/deprecate", id.as_str()), json!({}))
            .await
    }
    /// Permanently delete a draft. Meta rejects published resources.
    pub async fn delete_draft(&self, id: &FlowId) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        self.0.delete(id.as_str(), &[]).await
    }
}
