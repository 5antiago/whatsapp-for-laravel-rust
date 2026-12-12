//! Synchronous signed Flow data exchange. Bind one endpoint per trusted route.
use crate::{Error, webhooks::signature::Signature};
use aes_gcm::{
    AesGcm, KeyInit,
    aead::{Aead, consts::U16},
    aes::Aes128,
};
use aws_lc_rs::{
    encoding::{AsDer, PublicKeyX509Der},
    rsa::{OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, PrivateDecryptingKey},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use laravel::{
    axum::{body::to_bytes, extract::Request},
    http::{IntoResponse, Response, StatusCode},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

use sha2::{Digest, Sha256};
struct Decrypted {
    nonce_id: [u8; 32],
    cipher: Cipher,
    iv: [u8; 16],
    input: Zeroizing<Vec<u8>>,
}
type Cipher = AesGcm<Aes128, U16>;
const BAD: StatusCode = StatusCode::BAD_REQUEST;
const FAILURE: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;
const KEY_ERROR: Error =
    Error::InvalidConfiguration("expected a 2048-bit RSA private key in PKCS#8 DER");
const MAX: usize = 1024 * 1024;

/// A verified envelope still contains untrusted user input.
#[derive(Deserialize)]
pub struct FlowRequest {
    /// Data API protocol version.
    pub version: String,
    /// Navigation or health-check action.
    pub action: FlowAction,
    /// Source screen when present.
    pub screen: Option<String>,
    /// Opaque correlation token. Check authorization separately.
    pub flow_token: Option<String>,
    /// User-provided screen data or client error.
    #[serde(default)]
    pub data: Value,
}

/// Actions supported by data API 3.0.
#[derive(Deserialize, PartialEq, Eq)]
pub enum FlowAction {
    /// Service health.
    #[serde(rename = "ping")]
    Ping,
    /// Start a session.
    #[serde(rename = "INIT")]
    Init,
    /// Fetch dynamic data.
    #[serde(rename = "data_exchange")]
    DataExchange,
    /// Navigate backwards.
    #[serde(rename = "BACK")]
    Back,
}

#[derive(Deserialize)]
struct Envelope {
    encrypted_aes_key: String,
    initial_vector: String,
    encrypted_flow_data: String,
}

/// Application reply for a screen. Screen data must serialize to an object.
#[derive(Serialize)]
pub struct FlowResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    screen: Option<String>,
    data: Value,
}
impl FlowResponse {
    /// Return the next screen and application-defined data.
    pub fn screen(name: impl Into<String>, data: impl Serialize) -> Result<Self, HandlerError> {
        let name = name.into();
        let data = serde_json::to_value(data).map_err(|_| HandlerError)?;
        if name.trim().is_empty() || !data.is_object() {
            return Err(HandlerError);
        }
        Ok(Self {
            screen: Some(name),
            data,
        })
    }
}
/// Opaque application failure. Do not send exception details to the caller.
#[derive(Debug)]
pub struct HandlerError;

/// Immutable application keys. Share through the Laravel container or a route closure.
pub struct FlowEndpoint {
    secret: Zeroizing<String>,
    key: OaepPrivateDecryptingKey,
    public: String,
    limit: usize,
}

impl FlowEndpoint {
    /// Load private key bytes from trusted configuration. Consumes and wipes the input.
    pub fn new(secret: String, der: Vec<u8>) -> Result<Self, Error> {
        let der = Zeroizing::new(der);
        let secret = Zeroizing::new(secret);
        if secret.trim().is_empty() {
            return Err(Error::InvalidConfiguration("missing Flow app secret"));
        }
        let key = PrivateDecryptingKey::from_pkcs8(&der).map_err(|_| KEY_ERROR)?;
        if key.key_size_bits() != 2048 {
            return Err(KEY_ERROR);
        }
        let public: PublicKeyX509Der = key.public_key().as_der().map_err(|_| KEY_ERROR)?;
        let encoded = STANDARD.encode(public.as_ref());
        let mut pem = String::from("-----BEGIN PUBLIC KEY-----\n");
        for line in encoded.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(line).map_err(|_| KEY_ERROR)?);
            pem.push('\n');
        }
        pem.push_str("-----END PUBLIC KEY-----\n");
        Ok(Self {
            secret,
            key: OaepPrivateDecryptingKey::new(key).map_err(|_| KEY_ERROR)?,
            public: pem,
            limit: MAX,
        })
    }
    /// Public SPKI PEM for phone key registration.
    pub fn public_key(&self) -> &str {
        &self.public
    }
    /// Lower the maximum encoded request size, up to one MiB.
    pub fn limit(mut self, bytes: usize) -> Result<Self, Error> {
        if !(1..=MAX).contains(&bytes) {
            return Err(Error::InvalidConfiguration("invalid Flow request limit"));
        }
        self.limit = bytes;
        Ok(self)
    }
    /// Handle a Laravel request immediately. Health checks and error acknowledgements bypass the handler.
    /// The claim callback must atomically reserve the key/IV digest across all replicas and return false on replay.
    pub async fn respond<F, Fut, C, Claim>(
        &self,
        request: Request,
        claim: C,
        handler: F,
    ) -> Response
    where
        C: FnOnce([u8; 32]) -> Claim,
        Claim: Future<Output = Result<bool, HandlerError>>,
        F: FnOnce(FlowRequest) -> Fut,
        Fut: Future<Output = Result<FlowResponse, HandlerError>>,
    {
        let start = Instant::now();
        let result = tokio::time::timeout(
            Duration::from_secs(8),
            self.exchange(request, claim, handler),
        )
        .await
        .unwrap_or(Err(StatusCode::GATEWAY_TIMEOUT));
        metrics::histogram!("whatsapp.flow_endpoint.duration_seconds")
            .record(start.elapsed().as_secs_f64());
        match result {
            Ok(reply) => reply.into_response(),
            Err(status) => {
                metrics::counter!("whatsapp.flow_endpoint.errors").increment(1);
                status.into_response()
            }
        }
    }
    async fn exchange<F, Fut, C, Claim>(
        &self,
        request: Request,
        claim: C,
        handler: F,
    ) -> Result<String, StatusCode>
    where
        C: FnOnce([u8; 32]) -> Claim,
        Claim: Future<Output = Result<bool, HandlerError>>,
        F: FnOnce(FlowRequest) -> Fut,
        Fut: Future<Output = Result<FlowResponse, HandlerError>>,
    {
        let unsigned = StatusCode::from_u16(432).expect("valid protocol status");
        let signature = request
            .headers()
            .get("x-hub-signature-256")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| Signature::parse(s).ok())
            .ok_or(unsigned)?;
        let body = to_bytes(request.into_body(), self.limit)
            .await
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        signature
            .verify(&self.secret, &body)
            .map_err(|_| unsigned)?;
        let envelope: Envelope = serde_json::from_slice(&body).map_err(|_| BAD)?;
        let Decrypted {
            nonce_id,
            cipher,
            iv,
            input,
        } = self
            .decrypt(envelope)
            .map_err(|_| StatusCode::MISDIRECTED_REQUEST)?;
        let input: FlowRequest = serde_json::from_slice(&input).map_err(|_| BAD)?;
        if input.version != "3.0" {
            return Err(BAD);
        }
        if !claim(nonce_id).await.map_err(|_| FAILURE)? {
            return Err(StatusCode::CONFLICT);
        }
        let response = if input.action == FlowAction::Ping {
            FlowResponse {
                screen: None,
                data: json!({"status":"active"}),
            }
        } else if input.data.get("error").is_some() {
            FlowResponse {
                screen: None,
                data: json!({"acknowledged":true}),
            }
        } else {
            handler(input).await.map_err(|_| FAILURE)?
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&response).map_err(|_| FAILURE)?);
        if bytes.len() > MAX {
            return Err(FAILURE);
        }
        let ciphertext = cipher
            .encrypt(&iv.map(|b| !b).into(), bytes.as_slice())
            .map_err(|_| FAILURE)?;
        Ok(STANDARD.encode(ciphertext))
    }
    fn decrypt(&self, envelope: Envelope) -> Result<Decrypted, ()> {
        let decode = |s: String| STANDARD.decode(s).map_err(|_| ());
        let wrapped = decode(envelope.encrypted_aes_key)?;
        let iv: [u8; 16] = decode(envelope.initial_vector)?
            .try_into()
            .map_err(|_| ())?;
        let encrypted = decode(envelope.encrypted_flow_data)?;
        if wrapped.len() != 256 || encrypted.len() <= 16 {
            return Err(());
        }
        let mut buf = Zeroizing::new([0u8; 256]);
        let key = self
            .key
            .decrypt(&OAEP_SHA256_MGF1SHA256, &wrapped, &mut buf[..], None)
            .map_err(|_| ())?;
        let cipher = Cipher::new_from_slice(key).map_err(|_| ())?;
        let plaintext = cipher
            .decrypt(&iv.into(), encrypted.as_slice())
            .map_err(|_| ())?;
        let nonce_id = Sha256::new()
            .chain_update(&*key)
            .chain_update(iv)
            .finalize()
            .into();
        Ok(Decrypted {
            nonce_id,
            cipher,
            iv,
            input: Zeroizing::new(plaintext),
        })
    }
}
