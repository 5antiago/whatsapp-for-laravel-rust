//! Business operations on the selected connection. No mutation is retried.
mod flows;
#[cfg(feature = "flow-endpoint")]
mod keys;
mod pagination;
mod resources;
#[cfg(feature = "flow-endpoint")]
pub use keys::RegisteredKey;
mod transport;

pub use flows::*;
pub use pagination::{Cursor, List, Page};
pub use resources::*;

use crate::{ApplicationId, Error, UploadHandle, WhatsAppClient};
use laravel::http::Method;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use transport::Body;

#[derive(Clone, Copy)]
struct Graph<'a>(&'a WhatsAppClient);

#[derive(Deserialize)]
struct Confirmation {
    success: bool,
}
impl Confirmation {
    fn check(self) -> Result<(), Error> {
        if self.success {
            Ok(())
        } else {
            Err(Error::ManagementRejected)
        }
    }
}

impl<'a> Graph<'a> {
    fn account(self) -> Option<&'a crate::BusinessAccountId> {
        self.0.business_account_id()
    }
    fn waba(self) -> Result<&'a str, Error> {
        self.account()
            .map(|id| id.as_str())
            .ok_or(Error::InvalidConfiguration(
                "set WHATSAPP_BUSINESS_ACCOUNT_ID or ConnectionConfig::business_account_id",
            ))
    }
    fn phone(self) -> &'a str {
        self.0.phone_number_id().as_str()
    }
    async fn get<T: DeserializeOwned>(
        self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, Error> {
        self.request(Method::GET, path, query, Body::Empty).await
    }
    async fn post<T: DeserializeOwned>(self, path: &str, body: Value) -> Result<T, Error> {
        self.request(Method::POST, path, &[], Body::Json(body))
            .await
    }
    async fn delete(self, path: &str, query: &[(&str, &str)]) -> Result<(), Error> {
        self.request::<Confirmation>(Method::DELETE, path, query, Body::Empty)
            .await?
            .check()
    }
    async fn update(self, path: &str, body: Value) -> Result<(), Error> {
        self.post::<Confirmation>(path, body).await?.check()
    }
    async fn update_query(self, path: &str, query: &[(&str, &str)]) -> Result<(), Error> {
        self.request::<Confirmation>(Method::POST, path, query, Body::Empty)
            .await?
            .check()
    }
}

impl WhatsAppClient {
    /// Starts a new app upload session and writes a single bounded file at offset zero.
    /// Use the returned handle for a profile or template example.
    pub async fn upload_handle(
        &self,
        app: &ApplicationId,
        filename: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadHandle, Error> {
        let max = match mime {
            "image/jpeg" | "image/png" => 5,
            "application/pdf" | "video/mp4" => 16,
            _ => return Err(Error::InvalidManagement("unsupported upload MIME type")),
        };
        if bytes.is_empty()
            || bytes.len() > max * 1024 * 1024
            || filename.is_empty()
            || filename.len() > 255
            || filename.contains(['/', '\\'])
            || filename.chars().any(char::is_control)
        {
            return Err(Error::InvalidManagement(
                "invalid upload filename or byte length",
            ));
        }
        #[derive(Deserialize)]
        struct Session {
            id: String,
        }
        #[derive(Deserialize)]
        struct Uploaded {
            h: UploadHandle,
        }
        let graph = Graph(self);
        let session: Session = graph
            .request(
                Method::POST,
                &format!("{}/uploads", app.as_str()),
                &[
                    ("file_name", filename),
                    ("file_type", mime),
                    ("file_length", &bytes.len().to_string()),
                ],
                Body::Empty,
            )
            .await?;
        let (path, query) = match session.id.split_once('?') {
            Some((path, suffix)) => {
                let Some(sig) = suffix.strip_prefix("sig=") else {
                    return Err(Error::Deserialization);
                };
                if sig.is_empty()
                    || sig.len() > 4096
                    || !sig
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_=+".contains(&b))
                {
                    return Err(Error::Deserialization);
                }
                (path, vec![("sig", sig)])
            }
            None => (session.id.as_str(), vec![]),
        };
        let Some(id) = path.strip_prefix("upload:") else {
            return Err(Error::Deserialization);
        };
        if id.is_empty()
            || id.len() > 4096
            || !id
                .bytes()
                .all(|c| c.is_ascii_graphic() && !matches!(c, b'/' | b'\\' | b'#'))
        {
            return Err(Error::Deserialization);
        }
        let result: Uploaded = graph
            .request(Method::POST, path, &query, Body::Binary(bytes))
            .await?;
        Ok(result.h)
    }
}
