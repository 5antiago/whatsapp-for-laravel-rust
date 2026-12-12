use std::path::PathBuf;

use laravel::axum::body::Bytes;
use laravel::context::Context;
use laravel::http::client::{Attachment, reqwest};
use laravel::http::{HeaderMap, Method};
use laravel::stream::{StreamExt, TryStreamExt};
use serde::de::DeserializeOwned;
use tokio::fs::File;
use url::Url;

use super::Media;
use crate::Error;
use crate::client::{laravel_error, standalone_error};

const JSON_LIMIT: usize = 128 * 1024;

pub(super) enum Request {
    Empty,
    Upload(Upload),
}

pub(super) struct Upload {
    pub(super) filename: String,
    pub(super) mime: &'static str,
    pub(super) source: UploadSource,
}

pub(super) enum UploadSource {
    Bytes(Bytes),
    File {
        path: PathBuf,
        file: File,
        length: u64,
    },
}

type Body = laravel::stream::BoxStream<'static, Result<Bytes, Error>>;

pub(super) struct Response {
    pub(super) status: u16,
    pub(super) headers: HeaderMap,
    pub(super) body: Body,
}

impl Media<'_> {
    pub(super) async fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        url: &Url,
        request: Request,
    ) -> Result<T, Error> {
        tokio::time::timeout(self.connection.timeout, async {
            let read = method == Method::GET;
            let mut response = self.open(method, url, request, "application/json").await?;
            if !(200..300).contains(&response.status) {
                return Err(response.api_error(&self.connection.secrets()).await);
            }
            let body = response.bounded_body().await.map_err(|error| match error {
                Error::Deserialization if read => Error::UnexpectedReadResponse,
                other => other,
            })?;
            if read {
                Error::read_response(&body)
            } else {
                serde_json::from_slice(&body).map_err(|_| Error::Deserialization)
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    pub(super) async fn open(
        &self,
        method: Method,
        url: &Url,
        request: Request,
        accept: &'static str,
    ) -> Result<Response, Error> {
        let token = &self.connection.access_token;
        if Context::current().is_some() {
            let pending = self
                .transport
                .laravel
                .request(method, url.as_str())
                .token(token)
                .header("accept", accept);
            let pending = match request {
                Request::Empty => pending,
                Request::Upload(upload) => {
                    let attachment = match upload.source {
                        UploadSource::Bytes(bytes) => Attachment::from_data(bytes, upload.filename),
                        UploadSource::File { path, .. } => {
                            Attachment::from_path(path).named(upload.filename)
                        }
                    };
                    pending
                        .form([("messaging_product", "whatsapp"), ("type", upload.mime)])
                        .attach("file", attachment.mime(upload.mime))
                }
            };
            let response = pending.stream().await.map_err(laravel_error)?;
            return Ok(Response {
                status: response.status().as_u16(),
                headers: response.headers().clone(),
                body: response.chunks().map_err(laravel_error).boxed(),
            });
        }

        let pending = self
            .transport
            .standalone(self.connection)?
            .request(method, url.clone())
            .bearer_auth(token)
            .header("accept", accept);
        let pending = match request {
            Request::Empty => pending,
            Request::Upload(upload) => {
                let part = match upload.source {
                    UploadSource::Bytes(bytes) => {
                        let length = bytes.len() as u64;
                        reqwest::multipart::Part::stream_with_length(bytes, length)
                    }
                    UploadSource::File { file, length, .. } => {
                        reqwest::multipart::Part::stream_with_length(file, length)
                    }
                };
                let part = part
                    .file_name(upload.filename)
                    .mime_str(upload.mime)
                    .map_err(|_| Error::UnsupportedMediaType)?;
                pending.multipart(
                    reqwest::multipart::Form::new()
                        .text("messaging_product", "whatsapp")
                        .text("type", upload.mime)
                        .part("file", part),
                )
            }
        };
        let response = pending.send().await.map_err(standalone_error)?;
        Ok(Response {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            body: response.bytes_stream().map_err(standalone_error).boxed(),
        })
    }
}

impl Response {
    async fn bounded_body(&mut self) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        while let Some(chunk) = self.body.try_next().await? {
            if chunk.len() > JSON_LIMIT - bytes.len() {
                return Err(Error::Deserialization);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    pub(super) async fn api_error(mut self, secrets: &[&str]) -> Error {
        let body = self.bounded_body().await.unwrap_or_default();
        let retry_after = self
            .headers
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        Error::api(self.status, &body, retry_after, secrets)
    }
}
