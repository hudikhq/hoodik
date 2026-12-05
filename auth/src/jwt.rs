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

#[cfg(test)]
mod golden_tests {
    use super::*;

    // Tokens produced by the jsonwebtoken 10.3.0 server (master before the
    // jsonwebtoken 12 bump) for fixed claims and secret. Sessions issued by
    // an old server must keep validating after the upgrade, and the new
    // server must keep issuing the same bytes for the same claims.
    const SECRET: &str = "golden-secret";
    const OLD_SESSION_JWT: &str = "eyJ0eXAiOiJKV1QiLCJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJnb2xkZW4taXNzdWVyIiwic3ViIjoiMTExMTExMTEtMjIyMi0zMzMzLTQ0NDQtNTU1NTU1NTU1NTU1IiwiZXhwIjo0MTAyNDQ0ODAwLCJpYXQiOjE3NjQ4MDY0MDAsImRldmljZSI6IjY2NjY2NjY2LTc3NzctODg4OC05OTk5LWFhYWFhYWFhYWFhYSIsInJvbGUiOiJhZG1pbiIsInF1b3RhIjoxMDI0fQ.SY-h2WEr17bRPW6CNRWFl93wXgjzDqUyfpn7cE-pTuw";
    const OLD_TRANSFER_JWT: &str = "eyJ0eXAiOiJKV1QiLCJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJ0cmFuc2ZlciIsInN1YiI6IjExMTExMTExLTIyMjItMzMzMy00NDQ0LTU1NTU1NTU1NTU1NSIsImV4cCI6NDEwMjQ0NDgwMCwiaWF0IjoxNzY0ODA2NDAwLCJwYXRoIjoiZG93bmxvYWQvNjY2NjY2NjYtNzc3Ny04ODg4LTk5OTktYWFhYWFhYWFhYWFhIn0.HPlmlN0O9bjVUgzB4K5xNPVcKbAL1RSeHXDBRH_V6LM";

    fn session_claims(exp: i64) -> Claims {
        Claims {
            iss: "golden-issuer".into(),
            sub: entity::Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap(),
            exp,
            iat: 1764806400,
            device: entity::Uuid::parse_str("66666666-7777-8888-9999-aaaaaaaaaaaa").unwrap(),
            role: Some("admin".into()),
            quota: Some(1024),
        }
    }

    fn transfer_claims() -> TransferClaims {
        TransferClaims {
            iss: "transfer".into(),
            sub: entity::Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap(),
            exp: 4102444800,
            iat: 1764806400,
            path: "download/66666666-7777-8888-9999-aaaaaaaaaaaa".into(),
        }
    }

    #[test]
    fn old_server_tokens_still_validate() {
        let claims = extract(OLD_SESSION_JWT, SECRET).unwrap();
        assert_eq!(claims.iss, "golden-issuer");
        assert_eq!(claims.role.as_deref(), Some("admin"));
        assert_eq!(claims.quota, Some(1024));

        let transfer = extract_transfer_claims(OLD_TRANSFER_JWT, SECRET).unwrap();
        assert_eq!(
            transfer.path,
            "download/66666666-7777-8888-9999-aaaaaaaaaaaa"
        );
    }

    #[test]
    fn new_server_issues_identical_tokens() {
        let session = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &session_claims(4102444800),
            &encoding_key(SECRET).unwrap(),
        )
        .unwrap();
        assert_eq!(session, OLD_SESSION_JWT);
        assert_eq!(
            generate_transfer_token(&transfer_claims(), SECRET).unwrap(),
            OLD_TRANSFER_JWT
        );
    }

    #[test]
    fn expired_tokens_still_extract_for_refresh() {
        // Refresh accepts an expired access JWT, so extract keeps
        // validate_exp off. jsonwebtoken 12 must not change that.
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &session_claims(1),
            &encoding_key(SECRET).unwrap(),
        )
        .unwrap();
        assert_eq!(extract(&token, SECRET).unwrap().exp, 1);
    }

    #[test]
    fn wrong_secret_and_other_algorithms_are_rejected() {
        assert!(extract(OLD_SESSION_JWT, "other-secret").is_err());
        let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512);
        header.typ = Some("JWT".into());
        assert!(jsonwebtoken::encode(
            &header,
            &session_claims(4102444800),
            &encoding_key(SECRET).unwrap()
        )
        .is_err());
    }
}
