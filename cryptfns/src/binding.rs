//! Wrapping-key declaration. The identity key signs canonical bytes that name
//! the user, the identity SPKI, the wrapping public container, the wrap
//! algorithm, and the time it was issued.
//!
//! Signed bytes: `KEY_BINDING_V1_PREFIX || DER(KeyBindingV1)`.
//!
//! Stored on the user row as `v1.<issued_at>.<wrap_alg>.<signature_b64>`.
//! `signature_b64` is standard base64, which contains no `.`, so the four
//! fields split cleanly. Verifiers rebuild the DER from the user id, the
//! identity PEM, the wrapping PEM, the algorithm, and `issued_at`. A
//! client-supplied body is never accepted in place of that reconstruction.

use crate::asn1::{encode_key_binding_v1, KeyBindingV1, WrapAlgEnum, KEY_BINDING_V1_PREFIX};
use crate::error::{CryptoResult, Error};
use crate::identity::KeyType;

/// Wire name of [`WrapAlgEnum::X25519`]. The only algorithm a v1 declaration
/// may name.
pub const WRAP_ALG_X25519: &str = "x25519";

/// The fields a verifier reconstructs. `identity_key_pem` is the Ed25519
/// public key. `wrapping_key_pem` is the hybrid wrapping public key.
pub struct Declaration<'a> {
    pub user_id: [u8; 16],
    pub identity_key_pem: &'a str,
    pub wrapping_key_pem: &'a str,
    pub wrap_alg: &'a str,
    pub issued_at: i64,
}

impl Declaration<'_> {
    fn signing_input(&self) -> CryptoResult<Vec<u8>> {
        let payload = KeyBindingV1 {
            user_id: self.user_id,
            identity_spki: KeyType::Curve25519.member_pubkey_der(self.identity_key_pem)?,
            wrapping_spki: crate::ecdh::public::from_str(self.wrapping_key_pem)?,
            wrap_alg: parse_wrap_alg(self.wrap_alg)?,
            issued_at: self.issued_at,
        };
        let der = encode_key_binding_v1(&payload)?;
        let mut input = Vec::with_capacity(KEY_BINDING_V1_PREFIX.len() + der.len());
        input.extend_from_slice(KEY_BINDING_V1_PREFIX);
        input.extend_from_slice(&der);
        Ok(input)
    }

    /// Sign with the identity private key. The result is standard base64.
    pub fn sign(&self, identity_private_key: &str) -> CryptoResult<String> {
        let input = self.signing_input()?;
        crate::ed25519::private::sign_bytes(&input, identity_private_key)
    }

    /// Verify `signature` (standard base64) against the identity public key
    /// named here. A different user id, identity key, wrapping key, algorithm,
    /// or timestamp fails.
    pub fn verify(&self, signature: &str) -> CryptoResult<()> {
        let input = self.signing_input()?;
        KeyType::Curve25519
            .verify_bytes(&input, signature, self.identity_key_pem)
            .map_err(|_| Error::KeyEncoding("key_binding_signature_invalid".into()))
    }
}

/// Sign a declaration. `user_id` is the 16 UUID bytes.
pub fn sign_binding(
    user_id: &[u8],
    identity_key_pem: &str,
    wrapping_key_pem: &str,
    wrap_alg: &str,
    issued_at: i64,
    identity_private_key: &str,
) -> CryptoResult<String> {
    Declaration {
        user_id: user_id_bytes(user_id)?,
        identity_key_pem,
        wrapping_key_pem,
        wrap_alg,
        issued_at,
    }
    .sign(identity_private_key)
}

/// Verify a declaration reconstructed from authoritative fields.
pub fn verify_binding(
    user_id: &[u8],
    identity_key_pem: &str,
    wrapping_key_pem: &str,
    wrap_alg: &str,
    issued_at: i64,
    signature: &str,
) -> CryptoResult<()> {
    Declaration {
        user_id: user_id_bytes(user_id)?,
        identity_key_pem,
        wrapping_key_pem,
        wrap_alg,
        issued_at,
    }
    .verify(signature)
}

/// `v1.<issued_at>.<wrap_alg>.<signature_b64>`.
pub fn format_stored(issued_at: i64, wrap_alg: &str, signature: &str) -> CryptoResult<String> {
    parse_wrap_alg(wrap_alg)?;
    if signature.is_empty() || signature.contains('.') {
        return Err(Error::KeyEncoding("key_binding_signature".into()));
    }
    Ok(format!("v1.{issued_at}.{wrap_alg}.{signature}"))
}

/// One stored declaration, borrowed from the row value.
pub struct StoredBinding<'a> {
    pub issued_at: i64,
    pub wrap_alg: &'a str,
    pub signature: &'a str,
}

/// Split a stored declaration. Rejects any other version, algorithm, or shape.
pub fn parse_stored(value: &str) -> CryptoResult<StoredBinding<'_>> {
    let mut parts = value.split('.');
    let version = parts
        .next()
        .ok_or(Error::KeyEncoding("key_binding_version".into()))?;
    let issued_raw = parts
        .next()
        .ok_or(Error::KeyEncoding("key_binding_issued_at".into()))?;
    let wrap_alg = parts
        .next()
        .ok_or(Error::KeyEncoding("key_binding_wrap_alg".into()))?;
    let signature = parts
        .next()
        .ok_or(Error::KeyEncoding("key_binding_signature".into()))?;
    if parts.next().is_some() || version != "v1" || signature.is_empty() {
        return Err(Error::KeyEncoding("key_binding_stored".into()));
    }
    parse_wrap_alg(wrap_alg)?;
    let issued_at = issued_raw
        .parse::<i64>()
        .map_err(|_| Error::KeyEncoding("key_binding_issued_at".into()))?;
    Ok(StoredBinding {
        issued_at,
        wrap_alg,
        signature,
    })
}

/// Verify a stored declaration against the user row it claims to describe.
pub fn verify_stored(
    stored: &str,
    user_id: &[u8],
    identity_key_pem: &str,
    wrapping_key_pem: &str,
) -> CryptoResult<()> {
    let parsed = parse_stored(stored)?;
    verify_binding(
        user_id,
        identity_key_pem,
        wrapping_key_pem,
        parsed.wrap_alg,
        parsed.issued_at,
        parsed.signature,
    )
}

fn parse_wrap_alg(wrap_alg: &str) -> CryptoResult<WrapAlgEnum> {
    match wrap_alg {
        WRAP_ALG_X25519 => Ok(WrapAlgEnum::X25519),
        _ => Err(Error::KeyEncoding("key_binding_wrap_alg".into())),
    }
}

fn user_id_bytes(user_id: &[u8]) -> CryptoResult<[u8; 16]> {
    user_id
        .try_into()
        .map_err(|_| Error::InvalidLength("user_id must be 16 bytes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (String, String, String, String) {
        let identity_private = crate::ed25519::private::generate().unwrap();
        let identity_public = crate::ed25519::public::from_private(&identity_private).unwrap();
        let wrapping_private = crate::ecdh::private::generate().unwrap();
        let wrapping_public = crate::ecdh::public::from_private(&wrapping_private).unwrap();
        (
            identity_private,
            identity_public,
            wrapping_private,
            wrapping_public,
        )
    }

    #[test]
    fn declaration_round_trips_and_rejects_a_different_key() {
        let (identity_private, identity_public, _wrapping_private, wrapping_public) = keys();
        let user_id = [7u8; 16];
        let signature = sign_binding(
            &user_id,
            &identity_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_000,
            &identity_private,
        )
        .unwrap();

        verify_binding(
            &user_id,
            &identity_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_000,
            &signature,
        )
        .unwrap();

        let stored = format_stored(1_700_000_000, WRAP_ALG_X25519, &signature).unwrap();
        assert_eq!(stored, format!("v1.1700000000.x25519.{signature}"));
        verify_stored(&stored, &user_id, &identity_public, &wrapping_public).unwrap();

        let mut other_user = user_id;
        other_user[0] ^= 1;
        assert!(verify_binding(
            &other_user,
            &identity_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_000,
            &signature,
        )
        .is_err());

        let (_other_priv, _other_pub, _, other_wrapping) = keys();
        assert!(verify_binding(
            &user_id,
            &identity_public,
            &other_wrapping,
            WRAP_ALG_X25519,
            1_700_000_000,
            &signature,
        )
        .is_err());

        let (other_private, other_public, _, _) = keys();
        let other_signature = sign_binding(
            &user_id,
            &other_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_000,
            &other_private,
        )
        .unwrap();
        assert!(verify_binding(
            &user_id,
            &identity_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_000,
            &other_signature,
        )
        .is_err());

        assert!(verify_binding(
            &user_id,
            &identity_public,
            &wrapping_public,
            WRAP_ALG_X25519,
            1_700_000_001,
            &signature,
        )
        .is_err());
        assert!(sign_binding(
            &user_id,
            &identity_public,
            &wrapping_public,
            "rsa",
            1_700_000_000,
            &identity_private,
        )
        .is_err());
        assert!(parse_stored("v2.1.x25519.abcd").is_err());
        assert!(parse_stored("v1.-5.x25519.abcd").is_ok());
        assert_ne!(KEY_BINDING_V1_PREFIX, crate::asn1::KEY_TRANSITION_V1_PREFIX);
    }
}
