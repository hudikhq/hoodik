use error::{AppResult, Error};
use hmac::{KeyInit, Mac};
use log::error;

use crate::data::{authenticated::Authenticated, claims::Claims, transfer_claims::TransferClaims};

type HmacSha256 = hmac::Hmac<sha2::Sha256>;

/// jsonwebtoken 12 signs through a process-wide `CryptoProvider`.
/// `rust_crypto` would also compile rsa, p256, p384, and ed25519-dalek.
/// This process only signs HS256, so that is the whole provider.
static HS256_PROVIDER: jsonwebtoken::crypto::CryptoProvider =
    jsonwebtoken::crypto::CryptoProvider {
        signer_factory: hs256_signer,
        verifier_factory: hs256_verifier,
        key_utils: jsonwebtoken::crypto::KeyUtils::new_unimplemented(),
    };

fn ensure_hs256_provider() {
    // `install_default` succeeds once. Later calls find it already set.
    let _ = HS256_PROVIDER.install_default();
}

struct Hs256Signer(HmacSha256);

impl Hs256Signer {
    fn new(key: &jsonwebtoken::EncodingKey) -> jsonwebtoken::errors::Result<Self> {
        if key.family() != jsonwebtoken::AlgorithmFamily::Hmac {
            return Err(jsonwebtoken::errors::ErrorKind::InvalidKeyFormat.into());
        }

        let inner = HmacSha256::new_from_slice(key.as_bytes())
            .map_err(|_| jsonwebtoken::errors::ErrorKind::InvalidKeyFormat)?;

        Ok(Self(inner))
    }
}

impl jsonwebtoken::signature::Signer<Vec<u8>> for Hs256Signer {
    fn try_sign(&self, msg: &[u8]) -> Result<Vec<u8>, jsonwebtoken::signature::Error> {
        let mut signer = self.0.clone();
        signer.update(msg);
        Ok(signer.finalize().into_bytes().to_vec())
    }
}

impl jsonwebtoken::crypto::JwtSigner for Hs256Signer {
    fn algorithm(&self) -> jsonwebtoken::Algorithm {
        jsonwebtoken::Algorithm::HS256
    }
}

struct Hs256Verifier(HmacSha256);

impl Hs256Verifier {
    fn new(key: &jsonwebtoken::DecodingKey) -> jsonwebtoken::errors::Result<Self> {
        if key.family() != jsonwebtoken::AlgorithmFamily::Hmac {
            return Err(jsonwebtoken::errors::ErrorKind::InvalidKeyFormat.into());
        }

        let inner = HmacSha256::new_from_slice(key.try_get_as_bytes()?)
            .map_err(|_| jsonwebtoken::errors::ErrorKind::InvalidKeyFormat)?;

        Ok(Self(inner))
    }
}

impl jsonwebtoken::signature::Verifier<Vec<u8>> for Hs256Verifier {
    fn verify(
        &self,
        msg: &[u8],
        signature: &Vec<u8>,
    ) -> Result<(), jsonwebtoken::signature::Error> {
        let mut verifier = self.0.clone();
        verifier.update(msg);
        verifier
            .verify_slice(signature)
            .map_err(jsonwebtoken::signature::Error::from_source)
    }
}

impl jsonwebtoken::crypto::JwtVerifier for Hs256Verifier {
    fn algorithm(&self) -> jsonwebtoken::Algorithm {
        jsonwebtoken::Algorithm::HS256
    }
}

fn hs256_signer(
    algorithm: &jsonwebtoken::Algorithm,
    key: &jsonwebtoken::EncodingKey,
) -> jsonwebtoken::errors::Result<Box<dyn jsonwebtoken::crypto::JwtSigner>> {
    match algorithm {
        jsonwebtoken::Algorithm::HS256 => Ok(Box::new(Hs256Signer::new(key)?)),
        _ => Err(jsonwebtoken::errors::ErrorKind::UnsupportedAlgorithm.into()),
    }
}

fn hs256_verifier(
    algorithm: &jsonwebtoken::Algorithm,
    key: &jsonwebtoken::DecodingKey,
) -> jsonwebtoken::errors::Result<Box<dyn jsonwebtoken::crypto::JwtVerifier>> {
    match algorithm {
        jsonwebtoken::Algorithm::HS256 => Ok(Box::new(Hs256Verifier::new(key)?)),
        _ => Err(jsonwebtoken::errors::ErrorKind::UnsupportedAlgorithm.into()),
    }
}

fn encoding_key(secret: &str) -> AppResult<jsonwebtoken::EncodingKey> {
    if secret.is_empty() {
        error!("Generating unsecure JWT without secret set!");
    }

    ensure_hs256_provider();
    Ok(jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())?)
}

fn decoding_key(secret: &str) -> AppResult<jsonwebtoken::DecodingKey> {
    if secret.is_empty() {
        error!("Generating unsecure JWT without secret set!");
    }

    ensure_hs256_provider();
    Ok(jsonwebtoken::DecodingKey::from_secret(secret.as_bytes())?)
}

/// Generate JWT token
pub(crate) fn generate(
    authenticated: &Authenticated,
    issuer: &str,
    secret: &str,
) -> AppResult<String> {
    let claims = Claims::from(authenticated).set_iss(issuer);

    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &encoding_key(secret)?,
    )
    .map_err(Error::from)
}

/// Extract and verify given token and return authenticated data
pub(crate) fn extract(claims: &str, secret: &str) -> AppResult<Claims> {
    let mut validator = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    validator.validate_exp = false;

    jsonwebtoken::decode::<Claims>(claims, &decoding_key(secret)?, &validator)
        .map_err(Error::from)
        .map(|data| data.claims)
}

/// Generate a transfer token JWT scoped to a specific file and action.
pub(crate) fn generate_transfer_token(
    claims: &TransferClaims,
    secret: &str,
) -> AppResult<String> {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        claims,
        &encoding_key(secret)?,
    )
    .map_err(Error::from)
}

/// Extract and verify a transfer token JWT.
pub(crate) fn extract_transfer_claims(token: &str, secret: &str) -> AppResult<TransferClaims> {
    let mut validator = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    validator.validate_exp = false;

    jsonwebtoken::decode::<TransferClaims>(token, &decoding_key(secret)?, &validator)
        .map_err(Error::from)
        .map(|data| data.claims)
}
