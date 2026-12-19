use ::error::{AppResult, Error};
use chrono::Utc;
use entity::{links::ActiveModel, ActiveValue, Uuid};
use serde::{Deserialize, Serialize};
use validr::*;

/// Ciphers a client may name when creating a link. Anything else is rejected.
/// Absent means legacy Ascon-128a and is stored as NULL.
const ALLOWED_CIPHERS: &[&str] = &["aegis256", "ascon128a"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateLink {
    /// Id of the file that will be shared.
    pub file_id: Option<String>,

    /// Signature that the user created when the link was initially created.
    pub signature: Option<String>,

    /// Name of the file encrypted with the link key.
    pub encrypted_name: Option<String>,

    /// Link AES key encrypted with the user's public RSA key.
    pub encrypted_link_key: Option<String>,

    /// If the file has a thumbnail it is encrypted with the link key.
    pub encrypted_thumbnail: Option<String>,

    /// AES key for the file encrypted with a link AES key.
    pub encrypted_file_key: Option<String>,

    /// Optional date when the link will expire.
    pub expires_at: Option<i64>,

    /// Cipher of the metadata fields. Absent or null stores NULL (legacy
    /// Ascon-128a). `aegis256` and `ascon128a` are stored as given.
    #[serde(default)]
    pub cipher: Option<String>,
}

impl Validation for CreateLink {
    fn rules(&self) -> Vec<Rule<Self>> {
        vec![
            rule_required!(file_id),
            rule_required!(signature),
            rule_required!(encrypted_name),
            rule_required!(encrypted_link_key),
            rule_required!(encrypted_file_key),
        ]
    }
}

impl CreateLink {
    pub fn into_active_model(self, user_id: Uuid) -> AppResult<(ActiveModel, String, Uuid)> {
        let data = self.validate()?;

        let signature = data
            .signature
            .clone()
            .ok_or_else(|| Error::as_validation("signature", "required"))?;
        let encrypted_name = data
            .encrypted_name
            .clone()
            .ok_or_else(|| Error::as_validation("encrypted_name", "required"))?;
        let encrypted_link_key = data
            .encrypted_link_key
            .clone()
            .ok_or_else(|| Error::as_validation("encrypted_link_key", "required"))?;

        let file_id = match data.file_id.as_deref() {
            Some(v) => Uuid::parse_str(v)?,
            None => {
                return Err("file_id is required".into());
            }
        };

        Ok((
            ActiveModel {
                id: ActiveValue::Set(Uuid::new_v4()),
                user_id: ActiveValue::Set(user_id),
                file_id: ActiveValue::Set(file_id),
                signature: ActiveValue::Set(signature.clone()),
                downloads: ActiveValue::Set(0),
                encrypted_name: ActiveValue::Set(encrypted_name),
                encrypted_link_key: ActiveValue::Set(encrypted_link_key),
                encrypted_thumbnail: ActiveValue::Set(data.encrypted_thumbnail),
                encrypted_file_key: ActiveValue::Set(data.encrypted_file_key),
                cipher: ActiveValue::Set(normalize_cipher(data.cipher)?),
                created_at: ActiveValue::Set(Utc::now().timestamp()),
                expires_at: ActiveValue::Set(data.expires_at),
            },
            signature,
            file_id,
        ))
    }
}

fn normalize_cipher(cipher: Option<String>) -> AppResult<Option<String>> {
    match cipher.as_deref() {
        None => Ok(None),
        Some(value) if ALLOWED_CIPHERS.contains(&value) => Ok(Some(value.to_string())),
        Some(_) => Err(Error::as_validation("cipher", "unknown_cipher")),
    }
}
