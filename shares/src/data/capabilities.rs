use serde::{Deserialize, Serialize};

/// Public capability advertisement returned by `GET /api/capabilities`.
/// Clients gate UI on `sharing.enabled` and fail closed on a missing or
/// erroring response.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capabilities {
    pub sharing: SharingCapabilities,
    pub editable_folders: bool,
    pub share_groups: bool,
    pub audit_log: bool,
    pub fork: bool,
    pub default_cipher: String,

    /// Cipher new public links are encrypted with.
    ///
    /// Absent means a server from before this field existed. Those servers
    /// only created Ascon-128a links, so a missing field is `ascon128a`.
    #[serde(default = "default_link_cipher")]
    pub link_cipher: String,

    /// Whether chunks can be read and written straight from the storage
    /// bucket instead of through this server.
    ///
    /// A property of how this instance is deployed, not of its version: two
    /// servers on the same release differ by environment and by whether
    /// their bucket answers a CORS preflight. Clients must read it here
    /// rather than inferring it from a version number, and treat its
    /// absence as `false` — which is what an older server, or an errored
    /// response, amounts to.
    #[serde(default)]
    pub direct_transfer: bool,

    /// Whether this server will bundle a file's chunks into one archive
    /// rather than serving them one request at a time.
    ///
    /// Also a property of the deployment: the archive is a single large
    /// request, and a proxy in front of the server may cap what it will
    /// carry. Absent means an older server, which has no switch for this and
    /// always offers the archive — so it defaults to true, the opposite of
    /// [`Self::direct_transfer`], where absence means the feature did not
    /// exist yet.
    #[serde(default = "tar_transfer_default")]
    pub tar_transfer: bool,
}

/// Absence means a server from before the switch existed, and every one of
/// those bundles.
fn tar_transfer_default() -> bool {
    true
}

/// Absence means a server from before link ciphers were advertised. Those
/// servers created Ascon-128a links only.
fn default_link_cipher() -> String {
    "ascon128a".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharingCapabilities {
    pub enabled: bool,
    pub roles: Vec<String>,
}

impl Capabilities {
    pub fn for_enabled(
        enabled: bool,
        default_cipher: String,
        link_cipher: String,
        direct_transfer: bool,
        tar_transfer: bool,
    ) -> Self {
        Self {
            sharing: SharingCapabilities {
                enabled,
                roles: vec![
                    "reader".to_string(),
                    "editor".to_string(),
                    "co-owner".to_string(),
                ],
            },
            editable_folders: true,
            share_groups: true,
            audit_log: true,
            fork: true,
            default_cipher,
            link_cipher,
            direct_transfer,
            tar_transfer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Capabilities;

    #[test]
    fn missing_link_cipher_means_ascon128a() {
        let caps: Capabilities = serde_json::from_str(
            r#"{"sharing":{"enabled":true,"roles":[]},"editable_folders":false,"share_groups":false,"audit_log":false,"fork":false,"default_cipher":"aegis128l"}"#,
        )
        .unwrap();
        assert_eq!(caps.link_cipher, "ascon128a");
    }
}
