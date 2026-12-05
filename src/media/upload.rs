use std::path::Path;

use laravel::axum::body::Bytes;
use laravel::http::Method;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::transport::{Request, Upload, UploadSource};
use super::{Media, MediaOperation, UploadedMedia};
use crate::Error;

impl Media<'_> {
    /// Streams a local file as multipart data. The extension determines its MIME type.
    ///
    /// Relative paths use the process working directory. Keep the file unchanged until
    /// the request finishes. Laravel's test fake records the file contents in memory.
    pub async fn upload_file(&self, path: impl AsRef<Path>) -> Result<UploadedMedia, Error> {
        self.upload_path(path.as_ref(), false).await
    }

    /// Streams a local WebP sticker after checking its static or animated size limit.
    pub async fn upload_sticker_file(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<UploadedMedia, Error> {
        self.upload_path(path.as_ref(), true).await
    }

    /// Uploads in-memory bytes with an explicit filename and media MIME type.
    pub async fn upload_bytes(
        &self,
        bytes: impl Into<Bytes>,
        filename: impl Into<String>,
        mime: &str,
    ) -> Result<UploadedMedia, Error> {
        self.upload_data(bytes.into(), filename.into(), mime, false)
            .await
    }

    /// Uploads a WebP sticker after checking its static or animated size limit.
    pub async fn upload_sticker_bytes(
        &self,
        bytes: impl Into<Bytes>,
        filename: impl Into<String>,
    ) -> Result<UploadedMedia, Error> {
        self.upload_data(bytes.into(), filename.into(), "image/webp", true)
            .await
    }

    async fn upload_data(
        &self,
        bytes: Bytes,
        filename: String,
        mime: &str,
        sticker: bool,
    ) -> Result<UploadedMedia, Error> {
        let format = format_for_mime(mime)?;
        validate_filename(&filename)?;
        format.validate(bytes.len() as u64, &bytes, sticker)?;
        self.upload(Upload {
            filename,
            mime: format.mime,
            source: UploadSource::Bytes(bytes),
        })
        .await
    }

    async fn upload_path(&self, path: &Path, sticker: bool) -> Result<UploadedMedia, Error> {
        let path = std::path::absolute(path).map_err(|_| Error::MediaInput)?;
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::MediaInput)?;
        validate_filename(filename)?;
        let format = format_for_extension(&path)?;
        if sticker && format.mime != "image/webp" {
            return Err(Error::UnsupportedMediaType);
        }
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|_| Error::MediaInput)?;
        if !metadata.is_file() {
            return Err(Error::MediaInput);
        }
        validate_size(metadata.len(), format.limit)?;
        let mut file = File::open(&path).await.map_err(|_| Error::MediaInput)?;
        let metadata = file.metadata().await.map_err(|_| Error::MediaInput)?;
        if !metadata.is_file() {
            return Err(Error::MediaInput);
        }
        let length = metadata.len();
        let mut header = Vec::new();
        if format.mime == "image/webp" {
            (&mut file)
                .take(21)
                .read_to_end(&mut header)
                .await
                .map_err(|_| Error::MediaInput)?;
            file.rewind().await.map_err(|_| Error::MediaInput)?;
        }
        format.validate(length, &header, sticker)?;
        self.upload(Upload {
            filename: filename.to_owned(),
            mime: format.mime,
            source: UploadSource::File { path, file, length },
        })
        .await
    }

    async fn upload(&self, upload: Upload) -> Result<UploadedMedia, Error> {
        let url = self
            .connection
            .endpoint(&[self.phone_number_id().as_str(), "media"]);
        let mut uploaded: UploadedMedia = self
            .json(Method::POST, &url, Request::Upload(upload))
            .await
            .map_err(|source| MediaOperation::Upload.failed(source))?;
        uploaded.id.bind_to(self.phone_number_id());
        Ok(uploaded)
    }
}

fn validate_filename(filename: &str) -> Result<(), Error> {
    if filename.trim().is_empty()
        || matches!(filename, "." | "..")
        || filename.len() > 255
        || filename.contains(['/', '\\', ':'])
        || filename.chars().any(char::is_control)
    {
        return Err(Error::MediaInput);
    }
    Ok(())
}

pub(super) fn validate_size(size: u64, limit: u64) -> Result<(), Error> {
    if size == 0 || size > limit {
        return Err(Error::MediaSize { limit });
    }
    Ok(())
}

struct Format {
    mime: &'static str,
    extensions: &'static [&'static str],
    limit: u64,
}

impl Format {
    const fn new(mime: &'static str, extensions: &'static [&'static str], mib: u64) -> Self {
        Self {
            mime,
            extensions,
            limit: mib * 1024 * 1024,
        }
    }

    fn validate(&self, bytes: u64, header: &[u8], sticker: bool) -> Result<(), Error> {
        let limit = if self.mime == "image/webp" {
            let animated = webp_animation(header)?;
            match (animated, sticker) {
                (true, _) => 500 * 1024,
                (false, true) => 100 * 1024,
                (false, false) => self.limit,
            }
        } else {
            self.limit
        };
        validate_size(bytes, limit)
    }
}

const FORMATS: &[Format] = &[
    Format::new("audio/aac", &["aac"], 16),
    Format::new("audio/amr", &["amr"], 16),
    Format::new("audio/mpeg", &["mp3"], 16),
    Format::new("audio/mp4", &["m4a"], 16),
    Format::new("audio/ogg; codecs=opus", &["ogg", "opus"], 16),
    Format::new("text/plain", &["txt"], 100),
    Format::new("application/vnd.ms-excel", &["xls"], 100),
    Format::new(
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        &["xlsx"],
        100,
    ),
    Format::new("application/msword", &["doc"], 100),
    Format::new(
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        &["docx"],
        100,
    ),
    Format::new("application/vnd.ms-powerpoint", &["ppt"], 100),
    Format::new(
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        &["pptx"],
        100,
    ),
    Format::new("application/pdf", &["pdf"], 100),
    Format::new("image/jpeg", &["jpg", "jpeg"], 5),
    Format::new("image/png", &["png"], 5),
    Format::new("image/webp", &["webp"], 5),
    Format::new("video/3gpp", &["3gp"], 16),
    Format::new("video/mp4", &["mp4"], 16),
];

fn format_for_extension(path: &Path) -> Result<&'static Format, Error> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .ok_or(Error::UnsupportedMediaType)?;
    FORMATS
        .iter()
        .find(|format| {
            format
                .extensions
                .iter()
                .any(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .ok_or(Error::UnsupportedMediaType)
}

fn format_for_mime(mime: &str) -> Result<&'static Format, Error> {
    let mime = mime.trim();
    FORMATS
        .iter()
        .find(|format| {
            format.mime.eq_ignore_ascii_case(mime)
                || format.mime == "audio/ogg; codecs=opus"
                    && mime.split_once(';').is_some_and(|(kind, params)| {
                        kind.trim().eq_ignore_ascii_case("audio/ogg")
                            && params.split_once('=').is_some_and(|(name, value)| {
                                name.trim().eq_ignore_ascii_case("codecs")
                                    && matches!(
                                        value.trim().to_ascii_lowercase().as_str(),
                                        "opus" | "\"opus\""
                                    )
                            })
                    })
        })
        .ok_or(Error::UnsupportedMediaType)
}

fn webp_animation(header: &[u8]) -> Result<bool, Error> {
    match header {
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            rest @ ..,
        ] => match rest {
            [b'V', b'P', b'8', b'X', _, _, _, _, flags, ..] => Ok(flags & 0x02 != 0),
            [b'V', b'P', b'8', b' ' | b'L', _, _, _, _, ..] => Ok(false),
            _ => Err(Error::UnsupportedMediaType),
        },
        _ => Err(Error::UnsupportedMediaType),
    }
}
