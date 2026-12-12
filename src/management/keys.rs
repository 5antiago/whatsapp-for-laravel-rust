use super::{Body, Confirmation, Graph};
use crate::{Error, WhatsAppClient, flow_endpoint::FlowEndpoint};
use laravel::http::Method;
use serde::Deserialize;

/// Key advertised for the selected phone.
#[derive(Deserialize)]
pub struct RegisteredKey {
    /// Public PEM.
    pub business_public_key: String,
    /// Meta signature status, for example VALID or MISMATCH.
    pub business_public_key_signature_status: String,
}
impl WhatsAppClient {
    /// Explicitly replace this phone's encryption key with the endpoint's public half.
    pub async fn register_flow_key(&self, endpoint: &FlowEndpoint) -> Result<(), Error> {
        Graph(self)
            .request::<Confirmation>(
                Method::POST,
                &format!(
                    "{}/whatsapp_business_encryption",
                    self.phone_number_id().as_str()
                ),
                &[],
                Body::PublicKey(endpoint.public_key().to_owned()),
            )
            .await?
            .check()
    }
    /// Read the selected phone's advertised public key and signature status.
    pub async fn flow_key(&self) -> Result<RegisteredKey, Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Reply {
            Single(RegisteredKey),
            Collection { data: [RegisteredKey; 1] },
        }
        match Graph(self)
            .get(
                &format!(
                    "{}/whatsapp_business_encryption",
                    self.phone_number_id().as_str()
                ),
                &[],
            )
            .await?
        {
            Reply::Single(key) | Reply::Collection { data: [key] } => Ok(key),
        }
    }
}
