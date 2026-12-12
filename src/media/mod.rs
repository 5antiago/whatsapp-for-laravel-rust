//! Authenticated WhatsApp media uploads and bounded downloads.

mod download;
mod transport;
mod upload;

use std::fmt;

use laravel::axum::body::Bytes;
use laravel::http::Method;
use serde::{Deserialize, Deserializer};
use url::Url;

use self::transport::Request;
use crate::client::Transport;
use crate::connection::Connection;
use crate::{Error, MediaId, PhoneNumberId};

const DEFAULT_DOWNLOAD_LIMIT: u64 = 100 * 1024 * 1024;

/// Media operations bound to one client and its credentials.
pub struct Media<'a> {
    connection: &'a Connection,
    transport: &'a Transport,
    download_limit: u64,
}

impl<'a> Media<'a> {
    pub(crate) fn new(connection: &'a Connection, transport: &'a Transport) -> Self {
        Self {
            connection,
            transport,
            download_limit: DEFAULT_DOWNLOAD_LIMIT,
        }
    }

    /// Sets the byte limit for downloads through this handle. The default is 100 MiB.
    pub fn with_download_limit(mut self, bytes: u64) -> Self {
        self.download_limit = bytes;
        self
    }

    /// The business phone number used for media operations.
    pub fn phone_number_id(&self) -> &PhoneNumberId {
        &self.connection.phone_number_id
    }

    /// Retrieves metadata and the temporary URL for a media ID owned by this phone.
    pub async fn retrieve(&self, id: &MediaId) -> Result<MediaMetadata, Error> {
        id.check_owner(self.phone_number_id())?;
        let mut response: MetadataResponse = self
            .json(Method::GET, &self.resource(id), Request::Empty)
            .await
            .map_err(|source| MediaOperation::Retrieve.failed(source))?;
        if response.id != *id
            || response
                .messaging_product
                .as_deref()
                .is_some_and(|product| product != "whatsapp")
        {
            return Err(MediaOperation::Retrieve.failed(Error::UnexpectedReadResponse));
        }
        let url = Url::parse(&response.url)
            .ok()
            .filter(|url| {
                url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
                    && self.connection.allows_download(url)
            })
            .ok_or_else(|| MediaOperation::Retrieve.failed(Error::UnsafeMediaUrl))?;
        response.id.bind_to(self.phone_number_id());
        Ok(MediaMetadata {
            id: response.id,
            url: TemporaryMediaUrl(url),
            mime_type: response.mime_type,
            file_size: response.file_size,
            sha256: response.sha256,
            messaging_product: response.messaging_product,
        })
    }

    /// Deletes a media resource owned by this phone. Sent messages remain in recipients' chats.
    pub async fn delete(&self, id: &MediaId) -> Result<DeletedMedia, Error> {
        id.check_owner(self.phone_number_id())?;
        let response: DeletedMedia = self
            .json(Method::DELETE, &self.resource(id), Request::Empty)
            .await
            .map_err(|source| MediaOperation::Delete.failed(source))?;
        if !response.success {
            return Err(MediaOperation::Delete.failed(Error::Deserialization));
        }
        Ok(response)
    }

    fn resource(&self, id: &MediaId) -> Url {
        let mut url = self.connection.endpoint(&[id.as_str()]);
        url.query_pairs_mut()
            .append_pair("phone_number_id", self.phone_number_id().as_str());
        url
    }
}

/// The operation associated with a media error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MediaOperation {
    /// Upload a file or bytes.
    Upload,
    /// Resolve a media ID.
    Retrieve,
    /// Receive binary media content.
    Download,
    /// Delete a media resource.
    Delete,
}

impl MediaOperation {
    fn failed(self, source: Error) -> Error {
        tracing::debug!(target: "whatsapp", event = "media.failed", operation = %self);
        Error::Media {
            operation: self,
            source: Box::new(source),
        }
    }
}

impl fmt::Display for MediaOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Upload => "upload",
            Self::Retrieve => "metadata retrieval",
            Self::Download => "download",
            Self::Delete => "deletion",
        })
    }
}

/// Confirmation that Meta accepted an upload.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct UploadedMedia {
    /// ID to use in a send or a subsequent media request.
    pub id: MediaId,
}

/// A successful deletion response.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct DeletedMedia {
    /// Meta confirmed that the asset was deleted.
    pub success: bool,
}

/// Metadata supplied by Meta for a media resource.
#[derive(Clone)]
#[non_exhaustive]
pub struct MediaMetadata {
    /// Resolved media ID.
    pub id: MediaId,
    /// Short-lived authenticated URL. Treat it as sensitive.
    pub url: TemporaryMediaUrl,
    /// MIME type reported by Meta.
    pub mime_type: Option<String>,
    /// Number of bytes reported by Meta.
    pub file_size: Option<u64>,
    /// SHA-256 digest supplied by Meta, when available.
    pub sha256: Option<String>,
    /// Messaging product reported by Meta.
    pub messaging_product: Option<String>,
}

/// A media URL valid for up to five minutes. Its debug representation hides the URL.
#[derive(Clone)]
pub struct TemporaryMediaUrl(Url);

impl TemporaryMediaUrl {
    /// Returns the sensitive URL for explicit application use. Downloads require authentication.
    pub fn as_url(&self) -> &Url {
        &self.0
    }
}

impl fmt::Debug for TemporaryMediaUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TemporaryMediaUrl([redacted])")
    }
}

/// Verified download metadata and untrusted binary content.
#[non_exhaustive]
pub struct DownloadedMedia {
    /// Metadata used to verify the download.
    pub metadata: MediaMetadata,
    /// Raw media bytes. Interpret them only after your application's checks.
    pub bytes: Bytes,
}

#[derive(Deserialize)]
struct MetadataResponse {
    id: MediaId,
    url: String,
    mime_type: Option<String>,
    #[serde(default, deserialize_with = "file_size")]
    file_size: Option<u64>,
    sha256: Option<String>,
    messaging_product: Option<String>,
}

fn file_size<'de, D: Deserializer<'de>>(input: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Size {
        Number(u64),
        String(String),
    }
    match Option::<Size>::deserialize(input)? {
        None => Ok(None),
        Some(Size::Number(number)) => Ok(Some(number)),
        Some(Size::String(text)) => text
            .parse()
            .map(Some)
            .map_err(|_| serde::de::Error::custom("invalid media file size")),
    }
}
