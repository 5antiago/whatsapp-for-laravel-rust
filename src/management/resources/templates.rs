use super::{Graph, List, check_text, web_url};
use crate::{Error, FlowId, TemplateId, UploadHandle};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// WABA template submissions and Graph template nodes.
pub struct Templates<'a>(pub(super) Graph<'a>);

/// A provider resource. Approval and quality codes remain open to new values.
#[derive(Deserialize)]
pub struct TemplateResource {
    /// Template node ID.
    pub id: TemplateId,
    /// Registered name.
    pub name: Option<String>,
    /// Locale of this variant.
    pub language: Option<String>,
    /// Review or lifecycle state.
    pub status: Option<String>,
    /// Assigned category.
    pub category: Option<String>,
    /// Provider quality information.
    pub quality_score: Option<Value>,
    /// Rejection reason if available.
    pub rejected_reason: Option<String>,
    /// Provider components including examples. Treat as sensitive.
    pub components: Option<Vec<Value>>,
}

const FIELDS: &str = "id,name,language,status,category,quality_score,rejected_reason,components";

impl<'a> Templates<'a> {
    fn path(&self) -> Result<String, Error> {
        Ok(format!("{}/message_templates", self.0.waba()?))
    }
    /// List templates on this WABA.
    pub fn list(&self) -> Result<List<'a, TemplateResource>, Error> {
        Ok(self
            .0
            .list::<TemplateResource>(&self.path()?)
            .bind(|item, account| item.id.bind(account))
            .param("fields", FIELDS))
    }
    /// Inspect a trusted template ID. The token determines access to this direct node.
    pub async fn get(&self, id: &TemplateId) -> Result<TemplateResource, Error> {
        id.check_account(self.0.account())?;
        let resource: TemplateResource = self.0.get(id.as_str(), &[("fields", FIELDS)]).await?;
        if &resource.id != id {
            return Err(Error::UnexpectedReadResponse);
        }
        Ok(TemplateResource {
            id: id.clone(),
            ..resource
        })
    }
    /// Submit a new language variant for review.
    pub async fn create(&self, definition: TemplateDefinition) -> Result<TemplateResource, Error> {
        let path = self.path()?;
        let owner = self.0.account();
        definition.check_account(owner)?;
        let mut resource: TemplateResource = self.0.post(&path, definition.payload()?).await?;
        if let Some(account) = owner {
            resource.id.bind(account);
        }
        Ok(resource)
    }
    /// Replace components of a trusted template node. Meta decides edit eligibility.
    /// The original name, language and category are never changed.
    pub async fn update(
        &self,
        id: &TemplateId,
        definition: TemplateDefinition,
    ) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        definition.check_account(self.0.account())?;
        let mut body = definition.payload()?;
        if let Some(fields) = body.as_object_mut() {
            fields.retain(|key, _| matches!(key.as_str(), "components" | "parameter_format"));
        }
        self.0.update(id.as_str(), body).await
    }
    /// Delete a single language variant by ID and matching template name.
    pub async fn delete_variant(&self, id: &TemplateId, name: &str) -> Result<(), Error> {
        id.check_account(self.0.account())?;
        validate_name(name)?;
        self.0
            .delete(&self.path()?, &[("name", name), ("hsm_id", id.as_str())])
            .await
    }
    /// Delete **all** language variants under this name on this WABA.
    pub async fn delete_all_languages(&self, name: &str) -> Result<(), Error> {
        validate_name(name)?;
        self.0.delete(&self.path()?, &[("name", name)]).await
    }
}

impl List<'_, TemplateResource> {
    /// Match a registered template name.
    pub fn name(self, name: &str) -> Self {
        self.param("name", name)
    }
    /// Match a language code.
    pub fn language(self, language: &str) -> Self {
        self.param("language", &json!([language]).to_string())
    }
    /// Match a review status code.
    pub fn status(self, status: &str) -> Self {
        self.param("status", &json!([status]).to_string())
    }
    /// Match a template category.
    pub fn category(self, category: TemplateCategory) -> Self {
        self.param("category", &json!([category]).to_string())
    }
}

/// Category requested at submission.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TemplateCategory {
    /// Transactional information.
    Utility,
    /// Promotional content.
    Marketing,
    /// Use the authentication constructor for copy-code templates.
    Authentication,
}

/// A template header example.
pub enum TemplateHeader {
    /// Text with at most one example.
    Text(TemplateText),
    /// Uploaded image handle.
    Image(UploadHandle),
    /// Uploaded video handle.
    Video(UploadHandle),
    /// Uploaded document handle.
    Document(UploadHandle),
}

/// A button submitted for approval, separate from send-time parameters.
pub enum TemplateButton {
    /// Button label.
    QuickReply(String),
    /// Label and static HTTP(S) target.
    Url(String, String),
    /// Label and international phone number.
    Phone(String, String),
    /// Label, Flow and initial screen.
    Navigate(String, FlowId, String),
    /// Label and dynamic Flow.
    DataExchange(String, FlowId),
    /// Marketing catalog CTA.
    Catalog,
    /// Marketing multi-product CTA.
    Products,
}

impl TemplateButton {
    fn payload(&self) -> Result<Value, Error> {
        let label = match self {
            Self::QuickReply(t)
            | Self::Url(t, _)
            | Self::Phone(t, _)
            | Self::Navigate(t, _, _)
            | Self::DataExchange(t, _) => t,
            Self::Catalog => return Ok(json!({"type":"CATALOG","text":"View catalog"})),
            Self::Products => return Ok(json!({"type":"MPM","text":"View items"})),
        };
        check_text(label, 25, "invalid button label")?;
        Ok(match self {
            Self::QuickReply(text) => json!({"type":"QUICK_REPLY","text":text}),
            Self::Url(text, url)
                if web_url(url) && !url.contains(['{', '}']) && url.len() <= 2000 =>
            {
                json!({"type":"URL","text":text,"url":url})
            }
            Self::Phone(text, phone) if crate::types::recipient_number(phone) => {
                json!({"type":"PHONE_NUMBER","text":text,"phone_number":phone})
            }
            Self::Navigate(text, id, screen) if !screen.trim().is_empty() => {
                json!({"type":"FLOW","text":text,"flow_id":id,"flow_action":"navigate","navigate_screen":screen})
            }
            Self::DataExchange(text, id) => {
                json!({"type":"FLOW","text":text,"flow_id":id,"flow_action":"data_exchange"})
            }
            _ => return Err(Error::InvalidManagement("invalid template button target")),
        })
    }
}

fn validate_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > 512
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(Error::InvalidManagement(
            "template names require 1-512 lowercase ASCII letters, digits or underscores",
        ));
    }
    Ok(())
}

/// Template text and examples in placeholder order. Names are parsed from the text.
pub struct TemplateText {
    text: String,
    examples: Vec<String>,
}
impl TemplateText {
    /// Supply example values in first-appearance order.
    pub fn new(
        text: impl Into<String>,
        examples: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            text: text.into(),
            examples: examples.into_iter().map(Into::into).collect(),
        }
    }

    fn component(&self, header: bool, format: &mut Option<&'static str>) -> Result<Value, Error> {
        check_text(
            &self.text,
            if header { 60 } else { 1024 },
            "empty or oversized template text",
        )?;
        let mut component = json!({"type":if header{"HEADER"}else{"BODY"},"text":self.text});
        if header {
            component["format"] = json!("TEXT");
        }
        let invalid = || Error::InvalidManagement("invalid template placeholders or examples");
        let mut rest = self.text.as_str();
        let mut names = Vec::new();
        while let Some((prefix, after)) = rest.split_once("{{") {
            let (key, tail) = after.split_once("}}").ok_or_else(invalid)?;
            if prefix.contains(['{', '}'])
                || key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
            {
                return Err(invalid());
            }
            let positional = key.bytes().all(|b| b.is_ascii_digit());
            let kind = if positional { "POSITIONAL" } else { "NAMED" };
            if *format.get_or_insert(kind) != kind {
                return Err(invalid());
            }
            if !names.contains(&key) {
                if positional && key != (names.len() + 1).to_string() {
                    return Err(invalid());
                }
                names.push(key);
            }
            rest = tail;
        }
        if rest.contains(['{', '}'])
            || names.len() != self.examples.len()
            || (header && names.len() > 1)
            || self.examples.iter().any(|v| v.trim().is_empty())
        {
            return Err(invalid());
        }
        if !names.is_empty() {
            component["example"] = if *format == Some("NAMED") {
                let values: Vec<_> = names
                    .into_iter()
                    .zip(&self.examples)
                    .map(|(name, example)| json!({"param_name":name,"example":example}))
                    .collect();
                if header {
                    json!({"header_text_named_params":values})
                } else {
                    json!({"body_text_named_params":values})
                }
            } else if header {
                json!({"header_text":self.examples})
            } else {
                json!({"body_text":[self.examples]})
            };
        }
        Ok(component)
    }
}

/// Template submitted for approval. Meta performs policy and lifecycle checks.
pub struct TemplateDefinition {
    name: String,
    language: String,
    category: TemplateCategory,
    body: TemplateText,
    header: Option<TemplateHeader>,
    footer: Option<String>,
    buttons: Vec<TemplateButton>,
    otp: Option<(String, u8)>,
}
impl TemplateDefinition {
    /// Start a utility or marketing template.
    pub fn new(
        name: impl Into<String>,
        language: impl Into<String>,
        category: TemplateCategory,
        body: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            language: language.into(),
            category,
            body: TemplateText::new(body, Vec::<String>::new()),
            header: None,
            footer: None,
            buttons: Vec::new(),
            otp: None,
        }
    }
    /// Create an authentication template with a copy-code button and expiry in minutes.
    pub fn authentication(
        name: impl Into<String>,
        language: impl Into<String>,
        label: impl Into<String>,
        minutes: u8,
    ) -> Self {
        let mut template = Self::new(name, language, TemplateCategory::Authentication, "");
        template.otp = Some((label.into(), minutes));
        template
    }
    /// Replace body samples in first-appearance order.
    pub fn examples(mut self, values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.body.examples = values.into_iter().map(Into::into).collect();
        self
    }
    /// Replace the header.
    pub fn header(mut self, value: TemplateHeader) -> Self {
        self.header = Some(value);
        self
    }
    /// Replace the static footer.
    pub fn footer(mut self, value: impl Into<String>) -> Self {
        self.footer = Some(value.into());
        self
    }
    /// Append a submission button.
    pub fn button(mut self, value: TemplateButton) -> Self {
        self.buttons.push(value);
        self
    }

    fn check_account(&self, account: Option<&crate::BusinessAccountId>) -> Result<(), Error> {
        for button in &self.buttons {
            if let TemplateButton::Navigate(_, id, _) | TemplateButton::DataExchange(_, id) = button
            {
                id.check_account(account)?;
            }
        }
        Ok(())
    }
    /// Validate and serialize the submission, including sensitive examples and handles.
    pub fn payload(&self) -> Result<Value, Error> {
        validate_name(&self.name)?;
        if self.language.is_empty()
            || self.language.len() > 16
            || !self
                .language
                .split('_')
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            return Err(Error::InvalidManagement("invalid template language code"));
        }
        let mut result =
            json!({"name":self.name,"language":self.language,"category":self.category});
        if self.category == TemplateCategory::Authentication {
            let Some((label, minutes)) = &self.otp else {
                return Err(Error::InvalidManagement(
                    "use TemplateDefinition::authentication for OTP templates",
                ));
            };
            if self.header.is_some()
                || self.footer.is_some()
                || !self.buttons.is_empty()
                || !self.body.examples.is_empty()
                || !(1..=90).contains(minutes)
            {
                return Err(Error::InvalidManagement(
                    "invalid authentication template or code expiry",
                ));
            }
            check_text(label, 25, "invalid copy-code label")?;
            result["components"] = json!([
                {"type":"BODY","add_security_recommendation":true},
                {"type":"FOOTER","code_expiration_minutes":minutes},
                {"type":"BUTTONS","buttons":[{"type":"OTP","otp_type":"COPY_CODE","text":label}]}
            ]);
            return Ok(result);
        }
        let mut components = Vec::new();
        let mut format = None;
        if let Some(header) = &self.header {
            let media = |kind: &str, handle: &UploadHandle| json!({"type":"HEADER","format":kind,"example":{"header_handle":[handle]}});
            components.push(match header {
                TemplateHeader::Text(text) => text.component(true, &mut format)?,
                TemplateHeader::Image(h) => media("IMAGE", h),
                TemplateHeader::Document(h) => media("DOCUMENT", h),
                TemplateHeader::Video(h) => media("VIDEO", h),
            });
        }
        components.push(self.body.component(false, &mut format)?);
        if let Some(format) = format {
            result["parameter_format"] = json!(format)
        }
        if let Some(text) = &self.footer {
            check_text(text, 60, "invalid footer")?;
            if text.contains(['{', '}']) {
                return Err(Error::InvalidManagement("template footer must be static"));
            }
            components.push(json!({"type":"FOOTER","text":text}));
        }
        if !self.buttons.is_empty() {
            let flags = self.buttons.iter();
            if self.buttons.len() > 10
                || flags
                    .clone()
                    .filter(|b| matches!(b, TemplateButton::Url(..)))
                    .count()
                    > 2
                || flags
                    .clone()
                    .filter(|b| matches!(b, TemplateButton::Phone(..)))
                    .count()
                    > 1
                || flags
                    .clone()
                    .any(|b| matches!(b, TemplateButton::Catalog | TemplateButton::Products))
                    && (self.buttons.len() != 1 || self.category != TemplateCategory::Marketing)
            {
                return Err(Error::InvalidManagement(
                    "invalid template button count or category",
                ));
            }
            let buttons = flags
                .map(TemplateButton::payload)
                .collect::<Result<Vec<_>, _>>()?;
            components.push(json!({"type":"BUTTONS","buttons":buttons}));
        }
        result["components"] = Value::Array(components);
        Ok(result)
    }
}
