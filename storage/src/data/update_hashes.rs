use ::error::{AppResult, Error};
use entity::{file_tokens::DigestTags, files::ActiveModel as ActiveModelFile, ActiveValue, Uuid};
use serde::{Deserialize, Serialize};
use validr::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateHashes {
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub blake2b: Option<String>,
    /// Digest tags for the search index, in the `"{tag}:{weight}"` form the
    /// create route accepts. Digests only exist once the upload has been read
    /// in full, so this is the moment they can be indexed. They land in the
    /// digest scopes, which renames and content saves never touch, and the
    /// write replaces rather than appends — hash PUTs are retried freely, and
    /// each retry must leave the same index behind. An uploader who is not
    /// the owner cannot produce root-scope tags and sends only the file
    /// scope, the same asymmetry every other index write follows.
    pub search_tokens_root: Option<Vec<String>>,
    pub search_tokens_file: Option<Vec<String>>,
}

impl Validation for UpdateHashes {
    fn rules(&self) -> Vec<Rule<Self>> {
        vec![
            // SHA-256 is the integrity anchor; optional hashes may be omitted when the client
            // skipped computing them (e.g. performance experiments).
            rule_required!(sha256),
        ]
    }
}

impl UpdateHashes {
    pub fn into_active_model(self, id: Uuid) -> AppResult<(ActiveModelFile, DigestTags)> {
        let data = self.validate()?;

        // Only the keyed sha256 is stored. md5, sha1 and blake2b are accepted
        // on the wire so older clients keep working, and then dropped.
        // A bare sha256 is still refused.
        if data
            .sha256
            .as_deref()
            .is_some_and(cryptfns::search::is_bare_digest)
        {
            return Err(Error::UpgradeRequired(
                "client_too_old_for_search".to_string(),
            ));
        }

        let tags = DigestTags::new(data.search_tokens_root, data.search_tokens_file);

        Ok((
            ActiveModelFile {
                id: ActiveValue::Set(id),
                sha256: ActiveValue::Set(data.sha256),
                ..Default::default()
            },
            tags,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(sha256: &str) -> UpdateHashes {
        UpdateHashes {
            md5: Some("11".repeat(16)),
            sha1: Some("22".repeat(20)),
            sha256: Some(sha256.to_string()),
            blake2b: Some("33".repeat(64)),
            search_tokens_root: Some(vec!["root-tag:1".to_string()]),
            search_tokens_file: Some(vec!["file-tag:1".to_string()]),
        }
    }

    #[test]
    fn unkeyed_digest_fields_are_not_stored() {
        let (model, tags) = body(&"ab".repeat(16))
            .into_active_model(Uuid::new_v4())
            .unwrap();
        assert!(matches!(model.md5, ActiveValue::NotSet));
        assert!(matches!(model.sha1, ActiveValue::NotSet));
        assert!(matches!(model.blake2b, ActiveValue::NotSet));
        match model.sha256 {
            ActiveValue::Set(Some(value)) => assert_eq!(value, "ab".repeat(16)),
            other => panic!("sha256 not stored: {other:?}"),
        }
        assert_eq!(tags.root.unwrap(), vec!["root-tag:1".to_string()]);
        assert_eq!(tags.file.unwrap(), vec!["file-tag:1".to_string()]);
    }

    #[test]
    fn bare_sha256_is_still_refused() {
        let err = body(&"ab".repeat(32))
            .into_active_model(Uuid::new_v4())
            .unwrap_err();
        assert!(matches!(err, Error::UpgradeRequired(_)));
    }
}
