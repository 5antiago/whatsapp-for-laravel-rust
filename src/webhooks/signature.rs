use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::Error;

pub(crate) struct Signature([u8; 32]);

impl Signature {
    pub(crate) fn parse(value: &str) -> Result<Self, Error> {
        let hex = value
            .strip_prefix("sha256=")
            .ok_or(Error::InvalidSignature)?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(hex, &mut bytes).map_err(|_| Error::InvalidSignature)?;
        Ok(Self(bytes))
    }

    pub(crate) fn verify(&self, secret: &str, body: &[u8]) -> Result<(), Error> {
        if secret.trim().is_empty() {
            return Err(Error::InvalidSignature);
        }
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
            .map_err(|_| Error::InvalidSignature)?;
        mac.update(body);
        mac.verify_slice(&self.0)
            .map_err(|_| Error::InvalidSignature)
    }
}

pub(crate) fn token_matches(token: &str, expected: &str) -> bool {
    let token = Sha256::digest(token.as_bytes());
    let expected = Sha256::digest(expected.as_bytes());
    bool::from(token.ct_eq(&expected))
}
