use laravel::axum::{body::to_bytes, extract::Request};
use laravel::config::Section;
use laravel::http::{IntoResponse, Response, StatusCode};
use serde::Deserialize;

use super::signature::{Signature, token_matches};
use super::{MAX_BODY_BYTES, VerifiedWebhook};
use crate::WhatsAppConfig;

#[derive(Deserialize)]
struct Challenge {
    #[serde(rename = "hub.mode")]
    mode: String,
    #[serde(rename = "hub.verify_token")]
    token: String,
    #[serde(rename = "hub.challenge")]
    challenge: String,
}

/// Laravel GET handler for Meta's subscription challenge.
pub async fn verify(config: Section<WhatsAppConfig>, request: Request) -> Response {
    let Some(expected) = config
        .verify_token
        .as_deref()
        .filter(|token| !token.trim().is_empty())
    else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(query) =
        serde_urlencoded::from_str::<Challenge>(request.uri().query().unwrap_or_default())
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if query.mode != "subscribe" || !token_matches(&query.token, expected) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if query.challenge.is_empty()
        || query.challenge.len() > 64
        || !query.challenge.bytes().all(|byte| byte.is_ascii_digit())
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    query.challenge.into_response()
}

/// Laravel POST handler that verifies exact request bytes before processing the webhook.
///
/// Acknowledgement follows the configured webhook processing mode. Delivery retries can
/// repeat application listener side effects.
#[tracing::instrument(target = "whatsapp", name = "whatsapp.webhook", skip_all)]
pub async fn receive(config: Section<WhatsAppConfig>, request: Request) -> StatusCode {
    let started = std::time::Instant::now();
    metrics::counter!("whatsapp.webhooks.received").increment(1);
    let status = receive_verified(config, request).await;
    metrics::histogram!("whatsapp.webhooks.duration_seconds")
        .record(started.elapsed().as_secs_f64());
    if !status.is_success() {
        metrics::counter!("whatsapp.webhooks.rejected").increment(1);
        tracing::warn!(target: "whatsapp", event = "webhook.rejected", status = status.as_u16());
    }
    status
}

async fn receive_verified(config: Section<WhatsAppConfig>, request: Request) -> StatusCode {
    let Some(secret) = config
        .app_secret
        .as_deref()
        .filter(|secret| !secret.trim().is_empty())
    else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    let all = request.headers().get_all("x-hub-signature-256");
    let mut values = all.iter();
    let signature = values
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|header| Signature::parse(header).ok());
    let (Some(signature), None) = (signature, values.next()) else {
        return StatusCode::UNAUTHORIZED;
    };

    let Ok(body) = to_bytes(request.into_body(), MAX_BODY_BYTES).await else {
        return StatusCode::PAYLOAD_TOO_LARGE;
    };
    if signature.verify(secret, &body).is_err() {
        return StatusCode::UNAUTHORIZED;
    }
    let settings = crate::reliability::settings();
    let limit = match settings.processing_mode() {
        Ok(crate::WebhookProcessingMode::Inline) => usize::MAX,
        Ok(_) => super::MAX_ASYNC_EVENTS,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,
    };
    let webhook = match VerifiedWebhook::parse_authenticated(&body, limit) {
        Ok(webhook) => webhook,
        Err(crate::Error::WebhookProcessingLimit) => return StatusCode::PAYLOAD_TOO_LARGE,
        Err(_) => return StatusCode::BAD_REQUEST,
    };
    if let Err(error) = super::dispatch::accept(webhook, &settings).await {
        if matches!(
            error.downcast_ref::<crate::Error>(),
            Some(crate::Error::WebhookProcessingLimit)
        ) {
            return StatusCode::PAYLOAD_TOO_LARGE;
        }
        tracing::warn!(target: "whatsapp", event = "webhook.processing_failed");
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}
