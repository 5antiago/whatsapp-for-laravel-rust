use super::{Graph, Records, check_text, web_url};
use crate::{Error, UploadHandle};
use serde::Deserialize;
use serde_json::{Value, json};

/// Selected phone's business profile.
pub struct Profile<'a>(pub(super) Graph<'a>);

/// Business profile returned by Meta.
#[derive(Deserialize)]
pub struct BusinessProfile {
    /// Short public text.
    pub about: Option<String>,
    /// Business description.
    pub description: Option<String>,
    /// Street address.
    pub address: Option<String>,
    /// Contact email.
    pub email: Option<String>,
    /// Public websites.
    pub websites: Option<Vec<String>>,
    /// Industry category code.
    pub vertical: Option<String>,
    /// Remote picture URL, never fetched by this package.
    pub profile_picture_url: Option<String>,
}

/// Update only specified fields. Clearing a category requires an explicit call.
#[derive(Default)]
pub struct BusinessProfileUpdate {
    about: Option<String>,
    description: Option<String>,
    address: Option<String>,
    email: Option<String>,
    websites: Vec<String>,
    vertical: Option<Option<String>>,
    picture: Option<UploadHandle>,
}

impl BusinessProfileUpdate {
    /// Start with all fields omitted.
    pub fn new() -> Self {
        Self::default()
    }
    /// Replace the short public text.
    pub fn about(mut self, value: impl Into<String>) -> Self {
        self.about = Some(value.into());
        self
    }
    /// Replace the description.
    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.description = Some(value.into());
        self
    }
    /// Replace the address.
    pub fn address(mut self, value: impl Into<String>) -> Self {
        self.address = Some(value.into());
        self
    }
    /// Replace the contact email.
    pub fn email(mut self, value: impl Into<String>) -> Self {
        self.email = Some(value.into());
        self
    }
    /// Add one URL to the replacement list of up to two websites.
    pub fn website(mut self, value: impl Into<String>) -> Self {
        self.websites.push(value.into());
        self
    }
    /// Replace the industry category with a Meta vertical code.
    pub fn vertical(mut self, value: impl Into<String>) -> Self {
        self.vertical = Some(Some(value.into()));
        self
    }
    /// Clear the industry category.
    pub fn clear_vertical(mut self) -> Self {
        self.vertical = Some(None);
        self
    }
    /// Replace the picture with a resumable upload handle.
    pub fn picture(mut self, handle: UploadHandle) -> Self {
        self.picture = Some(handle);
        self
    }

    fn payload(self) -> Result<Value, Error> {
        let mut body = json!({});
        if let Some(email) = &self.email
            && (!email.split_once('@').is_some_and(|(user, host)| {
                !user.is_empty() && !host.is_empty() && !host.contains('@')
            }) || email.chars().any(char::is_whitespace))
        {
            return Err(Error::InvalidManagement("invalid profile email"));
        }
        for (key, value, max) in [
            ("about", self.about, 139),
            ("description", self.description, 512),
            ("email", self.email, 128),
            ("address", self.address, 256),
        ] {
            if let Some(value) = value {
                check_text(&value, max, "empty or oversized profile field")?;
                body[key] = Value::String(value);
            }
        }
        if let Some(vertical) = self.vertical {
            if let Some(value) = &vertical
                && value.trim().is_empty()
            {
                return Err(Error::InvalidManagement(
                    "use clear_vertical to remove a category",
                ));
            }
            body["vertical"] = Value::String(vertical.unwrap_or_default());
        }
        if !self.websites.is_empty() {
            if self.websites.len() > 2
                || self
                    .websites
                    .iter()
                    .any(|url| url.chars().count() > 256 || !web_url(url))
            {
                return Err(Error::InvalidManagement(
                    "provide up to two HTTP(S) websites of at most 256 characters each",
                ));
            }
            body["websites"] = json!(self.websites);
        }
        if let Some(handle) = self.picture {
            body["profile_picture_handle"] = json!(handle);
        }
        if body == json!({}) {
            return Err(Error::InvalidManagement("specify a profile field"));
        }
        body["messaging_product"] = json!("whatsapp");
        Ok(body)
    }
}

impl Profile<'_> {
    fn path(&self) -> String {
        format!("{}/whatsapp_business_profile", self.0.phone())
    }
    /// Read the profile for this phone.
    pub async fn get(&self) -> Result<BusinessProfile, Error> {
        self.0
            .get::<Records<BusinessProfile>>(
                &self.path(),
                &[(
                    "fields",
                    "about,address,description,email,profile_picture_url,websites,vertical",
                )],
            )
            .await?
            .one()
            .map_err(|_| Error::UnexpectedReadResponse)
    }
    /// Submit a partial update for this phone.
    pub async fn update(&self, update: BusinessProfileUpdate) -> Result<(), Error> {
        self.0.update(&self.path(), update.payload()?).await
    }
}
