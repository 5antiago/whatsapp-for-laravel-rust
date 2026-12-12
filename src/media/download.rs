use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use base64::Engine;
use laravel::http::Method;
use laravel::stream::TryStreamExt;
use sha2::{Digest, Sha256};
use tempfile::TempPath;
use tokio::fs::File;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use super::transport::Request;
use super::upload::validate_size;
use super::{DownloadedMedia, Media, MediaMetadata, MediaOperation};
use crate::{Error, MediaId};

impl Media<'_> {
    /// Resolves and downloads media into memory, up to this handle's byte limit.
    ///
    /// Checks the reported byte count and SHA-256 when available. Use
    /// [`download_to`](Self::download_to) to avoid retaining the whole file in memory.
    pub async fn download(&self, id: &MediaId) -> Result<DownloadedMedia, Error> {
        let mut bytes = Vec::new();
        let metadata = self.download_into(id, &mut bytes).await?;
        Ok(DownloadedMedia {
            metadata,
            bytes: bytes.into(),
        })
    }

    /// Downloads to a new file in an existing directory chosen by the caller.
    ///
    /// Writes to a temporary file in that directory. Publishes it only after verification
    /// and never replaces an existing path. Use a directory that your application controls.
    pub async fn download_to(
        &self,
        id: &MediaId,
        destination: impl AsRef<Path>,
    ) -> Result<MediaMetadata, Error> {
        let destination =
            std::path::absolute(destination).map_err(|_| Error::UnsafeMediaDestination)?;
        let (mut file, staged) = StagedFile::create(&destination).await?;
        let result = async {
            let metadata = self.download_into(id, &mut file).await?;
            file.sync_all().await.map_err(|_| Error::MediaOutput)?;
            Ok(metadata)
        }
        .await;
        drop(file);
        match result {
            Ok(metadata) => {
                staged.publish(destination).await?;
                Ok(metadata)
            }
            Err(error) => {
                staged.discard().await;
                Err(error)
            }
        }
    }

    async fn download_into<W: AsyncWrite + Unpin>(
        &self,
        id: &MediaId,
        writer: &mut W,
    ) -> Result<MediaMetadata, Error> {
        for refreshed in [false, true] {
            let metadata = self.retrieve(id).await?;
            let copied = tokio::time::timeout(
                self.connection.timeout,
                self.copy(&metadata, writer, refreshed),
            )
            .await
            .unwrap_or(Err(Error::Timeout))
            .map_err(|source| MediaOperation::Download.failed(source))?;
            if copied {
                return Ok(metadata);
            }
        }
        unreachable!("the refreshed download returns a result or an error")
    }

    async fn copy<W: AsyncWrite + Unpin>(
        &self,
        metadata: &MediaMetadata,
        writer: &mut W,
        refreshed: bool,
    ) -> Result<bool, Error> {
        let limit = self.download_limit;
        if let Some(size) = metadata.file_size {
            validate_size(size, limit)?;
        }
        let mut digest = metadata
            .sha256
            .as_deref()
            .map(|expected| Ok::<_, Error>((Sha256::new(), decode_sha256(expected)?)))
            .transpose()?;
        let url = metadata.url.as_url();
        let [token, extra] = self.connection.secrets();
        let secrets = [token, extra, url.as_str()];
        let mut response = self.open(Method::GET, url, Request::Empty, "*/*").await?;
        match response.status {
            200 => {}
            300..=399 => return Err(Error::UnsafeMediaUrl),
            404 if !refreshed => return Ok(false),
            404 => {
                return Err(Error::ExpiredMediaUrl {
                    source: Box::new(response.api_error(&secrets).await),
                });
            }
            _ => return Err(response.api_error(&secrets).await),
        }
        let length = response
            .headers
            .get("content-length")
            .map(|header| {
                header
                    .to_str()
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .ok_or(Error::MediaIntegrity)
            })
            .transpose()?;
        if let Some(size) = length {
            validate_size(size, limit)?;
        }
        let mut written = 0;
        while let Some(chunk) = response.body.try_next().await? {
            if chunk.len() as u64 > limit - written {
                return Err(Error::MediaSize { limit });
            }
            written += chunk.len() as u64;
            if metadata.file_size.is_some_and(|size| written > size) {
                return Err(Error::MediaIntegrity);
            }
            if let Some((hash, _)) = &mut digest {
                hash.update(&chunk);
            }
            writer
                .write_all(&chunk)
                .await
                .map_err(|_| Error::MediaOutput)?;
        }
        validate_size(written, limit)?;
        if length.is_some_and(|size| size != written)
            || metadata.file_size.is_some_and(|size| size != written)
            || digest.is_some_and(|(hash, expected)| hash.finalize()[..] != expected)
        {
            return Err(Error::MediaIntegrity);
        }
        Ok(true)
    }
}

fn decode_sha256(value: &str) -> Result<[u8; 32], Error> {
    let mut bytes = [0; 32];
    if value.len() == 64 {
        hex::decode_to_slice(value, &mut bytes).map_err(|_| Error::MediaIntegrity)?;
        return Ok(bytes);
    }
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
    STANDARD
        .decode(value)
        .or_else(|_| STANDARD_NO_PAD.decode(value))
        .map_err(|_| Error::MediaIntegrity)?
        .try_into()
        .map_err(|_| Error::MediaIntegrity)
}

struct StagedFile(Option<TempPath>);

impl StagedFile {
    async fn create(destination: &Path) -> Result<(File, Self), Error> {
        let valid_name = destination
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| !name.contains(':') && !name.chars().any(char::is_control));
        if !valid_name {
            return Err(Error::UnsafeMediaDestination);
        }
        match tokio::fs::symlink_metadata(destination).await {
            Ok(_) => return Err(Error::UnsafeMediaDestination),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(Error::MediaOutput),
        }
        let parent = destination
            .parent()
            .ok_or(Error::UnsafeMediaDestination)?
            .to_owned();
        let (file, path) = tokio::task::spawn_blocking(move || {
            tempfile::Builder::new()
                .prefix(".whatsapp-media-")
                .tempfile_in(parent)
                .map(tempfile::NamedTempFile::into_parts)
        })
        .await
        .map_err(|_| Error::MediaOutput)?
        .map_err(|_| Error::MediaOutput)?;
        Ok((File::from_std(file), Self(Some(path))))
    }

    async fn publish(mut self, destination: PathBuf) -> Result<(), Error> {
        let path = self.0.take().expect("staged path is available");
        tokio::task::spawn_blocking(move || {
            path.persist_noclobber(destination).map_err(|failure| {
                if failure.error.kind() == ErrorKind::AlreadyExists {
                    Error::UnsafeMediaDestination
                } else {
                    Error::MediaOutput
                }
            })
        })
        .await
        .map_err(|_| Error::MediaOutput)?
    }

    async fn discard(mut self) {
        let path = self.0.take();
        let _ = tokio::task::spawn_blocking(move || drop(path)).await;
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            // Cancellation skips discard. Move the unlink to the blocking pool as well.
            tokio::task::spawn_blocking(move || drop(path));
        }
    }
}
