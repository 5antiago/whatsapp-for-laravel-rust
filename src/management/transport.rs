use super::Graph;
use crate::{
    Error,
    client::{laravel_error, standalone_error},
};
use laravel::{
    context::Context,
    http::{
        Method,
        client::{Attachment, reqwest},
    },
    stream::{StreamExt, TryStreamExt},
};
use serde::de::DeserializeOwned;
use std::time::Instant;

pub(super) enum Body {
    Empty,
    Json(serde_json::Value),
    #[cfg(feature = "flow-endpoint")]
    PublicKey(String),
    Binary(Vec<u8>),
    Definition(Vec<u8>),
}

impl Graph<'_> {
    pub(super) async fn request<T: DeserializeOwned>(
        self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Body,
    ) -> Result<T, Error> {
        let connection = &self.0.connection;
        let transport = &self.0.transport;
        let token = connection
            .management_token
            .as_ref()
            .unwrap_or(&connection.access_token);
        let auth = if matches!(body, Body::Binary(_)) {
            format!("OAuth {token}")
        } else {
            format!("Bearer {token}")
        };
        let mut url = connection.endpoint(&path.split('/').collect::<Vec<_>>());
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let start = Instant::now();
        let verb = method.as_str().to_owned();
        let read = method == Method::GET;
        let result = tokio::time::timeout(connection.timeout, async {
            let (status, headers, mut chunks) = if Context::current().is_some() {
                let pending = transport
                    .laravel
                    .request(method, url.as_str())
                    .header("authorization", auth)
                    .accept_json();
                let pending = match body {
                    Body::Empty => pending,
                    #[cfg(feature = "flow-endpoint")]
                    Body::PublicKey(key) => pending.form([("business_public_key", key)]),
                    Body::Json(data) => pending.body(data.to_string(), "application/json"),
                    Body::Binary(bytes) => pending
                        .header("file_offset", "0")
                        .body(bytes, "application/octet-stream"),
                    Body::Definition(bytes) => pending
                        .form([("name", "flow.json"), ("asset_type", "FLOW_JSON")])
                        .attach(
                            "file",
                            Attachment::from_data(bytes, "flow.json").mime("application/json"),
                        ),
                };
                let response = pending.stream().await.map_err(laravel_error)?;
                (
                    response.status(),
                    response.headers().clone(),
                    response.chunks().map_err(laravel_error).boxed(),
                )
            } else {
                let pending = transport
                    .standalone(connection)?
                    .request(method, url)
                    .header("authorization", auth)
                    .header("accept", "application/json");
                let pending = match body {
                    Body::Empty => pending,
                    #[cfg(feature = "flow-endpoint")]
                    Body::PublicKey(key) => pending
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(
                            url::form_urlencoded::Serializer::new(String::new())
                                .append_pair("business_public_key", &key)
                                .finish(),
                        ),
                    Body::Json(data) => pending
                        .header("content-type", "application/json")
                        .body(data.to_string()),
                    Body::Binary(bytes) => pending
                        .header("file_offset", "0")
                        .header("content-type", "application/octet-stream")
                        .body(bytes),
                    Body::Definition(bytes) => {
                        let part = reqwest::multipart::Part::bytes(bytes)
                            .file_name("flow.json")
                            .mime_str("application/json")
                            .map_err(|_| Error::Request)?;
                        pending.multipart(
                            reqwest::multipart::Form::new()
                                .text("name", "flow.json")
                                .text("asset_type", "FLOW_JSON")
                                .part("file", part),
                        )
                    }
                };
                let response = pending.send().await.map_err(standalone_error)?;
                (
                    response.status(),
                    response.headers().clone(),
                    response.bytes_stream().map_err(standalone_error).boxed(),
                )
            };
            let mut bytes = Vec::new();
            while let Some(chunk) = chunks.try_next().await? {
                if chunk.len() > 2 * 1024 * 1024 - bytes.len() {
                    return Err(if read {
                        Error::UnexpectedReadResponse
                    } else {
                        Error::Deserialization
                    });
                }
                bytes.extend_from_slice(&chunk);
            }
            if !status.is_success() {
                let retry = headers
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                return Err(Error::api(
                    status.as_u16(),
                    &bytes,
                    retry,
                    &[token, &connection.access_token],
                ));
            }
            if read {
                Error::read_response(&bytes)
            } else {
                serde_json::from_slice(&bytes).map_err(|_| Error::Deserialization)
            }
        })
        .await
        .unwrap_or(Err(Error::Timeout));
        metrics::histogram!("whatsapp.management.duration_seconds","method"=>verb)
            .record(start.elapsed().as_secs_f64());
        if result.is_err() {
            metrics::counter!("whatsapp.management.failures").increment(1);
        }
        result
    }
}
