use crate::{
    auth::Auth,
    contracts::{ctx::Ctx, provider::AuthProvider, repository::Repository, sessions::Sessions},
    data::{authenticated::Authenticated, signature::Signature},
};
use actix_web::HttpRequest;
use chrono::Utc;
use cryptfns::identity::KeyType;
use entity::Uuid;
use error::{AppResult, Error};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

/// Authentication provider for authentication with private key
pub(crate) struct SignatureProvider<'ctx> {
    auth: &'ctx Auth<'ctx>,
    data: Signature,
}

/// Widest clock skew accepted between the client-signed timestamp and the
/// server clock. Also bounds how long a spent nonce must stay recorded.
const CLIENT_NONCE_MAX_SKEW_SECONDS: i64 = 300;

/// Non-web signature logins require a second factor when this is set.
/// `hoodik` stores the compiled minimum client version compare here. Tests
/// override it per request; the default stays off so a process that never
/// installs a policy behaves like today's shipped server.
static SIGNATURE_2FA_POLICY: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_signature_second_factor_policy(enforced: bool) {
    SIGNATURE_2FA_POLICY.store(enforced, Ordering::Relaxed);
}

impl<'ctx> SignatureProvider<'ctx> {
    pub(crate) fn new(auth: &'ctx Auth, data: Signature) -> Self {
        Self { auth, data }
    }

    pub(crate) fn generate_nonce_minutes() -> String {
        format!("{}", Utc::now().timestamp() / 60)
    }

    pub(crate) fn generate_fingerprint_nonce(fingerprint: &str) -> String {
        format!("{}-{}", fingerprint, Self::generate_nonce_minutes())
    }

    /// Canonical bytes a client-nonce login signs. Rebuilt here from the
    /// received fields so a client can never substitute a different blob the
    /// signature happens to match.
    fn client_nonce_canonical(fingerprint: &str, timestamp: i64, nonce: &str) -> String {
        format!("{fingerprint}:{timestamp}:{nonce}")
    }

    /// Same checks as [`Self::authenticate`], plus a same-user session proof
    /// read from `req`. The route uses this so an unlock of a device that
    /// already logged in can skip the TOTP prompt.
    ///
    /// `HttpRequest` is not `Send`, so every header and cookie this needs is
    /// copied out before the first await.
    pub(crate) async fn authenticate_request(
        &self,
        req: &HttpRequest,
        user_agent: &str,
        ip: &str,
    ) -> AppResult<Authenticated> {
        let facts = LoginRequestFacts::capture(
            req,
            &self.auth.context.config.auth.refresh_cookie,
            &self.auth.context.config.auth.session_cookie,
        );
        self.authenticate_inner(Some(facts), user_agent, ip).await
    }

    async fn authenticate_inner(
        &self,
        facts: Option<LoginRequestFacts>,
        user_agent: &str,
        ip: &str,
    ) -> AppResult<Authenticated> {
        let (fingerprint, signature) = self.data.into_tuple()?;

        // Upgraded clients sign `fingerprint:timestamp:nonce` with a random
        // nonce, so back-to-back logins with the same key stay distinguishable
        // from replays. Clients predating those fields sign the deterministic
        // minute bucket instead; that path is kept accepted and carries its
        // known limitation that a second login in the same bucket is refused.
        // Either canonical is built from the *presented* fingerprint (the
        // client may send an old one from a pre-migration backup key).
        let (message, nonce, expires_at) = match (self.data.timestamp, self.data.nonce.as_deref()) {
            (Some(timestamp), Some(nonce)) if !nonce.is_empty() => {
                if (Utc::now().timestamp() - timestamp).abs() > CLIENT_NONCE_MAX_SKEW_SECONDS {
                    return Err(Error::Unauthorized("signature_expired".to_string()));
                }

                (
                    Self::client_nonce_canonical(&fingerprint, timestamp, nonce),
                    nonce.to_string(),
                    timestamp + CLIENT_NONCE_MAX_SKEW_SECONDS,
                )
            }
            _ => {
                let nonce = Self::generate_fingerprint_nonce(&fingerprint);
                let expires_at = (Utc::now().timestamp() / 60 + 1) * 60;

                (nonce.clone(), nonce, expires_at)
            }
        };

        // Resolve the user by the presented fingerprint, or fall back to an old
        // fingerprint recorded in a key transition. Drop the lookup error before
        // any await — its type is !Send and must not live across one. When the
        // fallback is taken, the same transition row carries the historical key
        // the signature verifies against, so fetch it once and reuse it below.
        let fp_lookup = self.auth.get_by_fingerprint(&fingerprint).await.ok();
        let (mut user, transition) = if let Some(u) = fp_lookup {
            (u, None)
        } else {
            let trans = self
                .auth
                .get_key_transition_by_old_fingerprint(&fingerprint)
                .await?
                .ok_or_else(|| Error::Unauthorized("invalid_signature".to_string()))?;
            let user = self.auth.get_by_id(trans.user_id).await?;
            (user, Some(trans))
        };

        // Verify against the current key when the presented fingerprint is live,
        // otherwise against the superseded key rebuilt from the transition row,
        // using the algorithm it was recorded with.
        let (verify_key_type, verify_pubkey) = match &transition {
            None => (user.key_type.clone(), user.pubkey.clone()),
            Some(trans) => {
                let old_key_type = KeyType::from_str(&trans.old_key_type)?;
                let pem = old_key_type
                    .pem_from_member_der(&trans.old_key_spki)
                    .map_err(|_| Error::Unauthorized("invalid_signature".to_string()))?;
                (trans.old_key_type.clone(), pem)
            }
        };

        if user.quota.is_none() {
            user.quota = self
                .auth
                .context
                .settings
                .inner()
                .await
                .users
                .quota_bytes()
                .map(|v| v as i64);
        }

        KeyType::from_str(&verify_key_type)?.verify(&message, &signature, &verify_pubkey)?;

        // Recording the verified nonce makes a captured request single-use;
        // the row only has to outlive the window in which the signature is
        // still acceptable — the timestamp skew for client nonces, the minute
        // bucket for legacy ones.
        if !self
            .auth
            .consume_login_nonce(&fingerprint, &nonce, expires_at)
            .await?
        {
            return Err(Error::Unauthorized("signature_replayed".to_string()));
        }

        // The nonce above is already spent. A client answering
        // two_factor_required, or retrying after inactive_account, has to
        // sign a fresh nonce. Both checks run only after the signature
        // verified, so a wrong key still looks like a bad signature.
        if user.secret.is_some() {
            if let Some(token) = self.data.token.clone().filter(|token| !token.is_empty()) {
                if !user.verify_tfa(Some(token)) {
                    return Err(Error::Unauthorized("invalid_otp_token".to_string()));
                }
            } else if !self.session_unlocks(facts.as_ref(), user.id).await
                && second_factor_enforced(facts.as_ref())
            {
                return Err(Error::Unauthorized("two_factor_required".to_string()));
            }
        }

        if self.auth.enforce_email_activation().await && user.email_verified_at.is_none() {
            return Err(Error::Unauthorized("inactive_account".to_string()));
        }

        let session = self.auth.generate(&user, user_agent, ip).await?;

        Ok(Authenticated { user, session })
    }

    /// True when this request already holds a session of `user_id` that was
    /// not logged out.
    ///
    /// A PIN or biometric unlock usually happens after the short JWT (default
    /// 120s) has lapsed. The cookie and the sessions row stay until logout
    /// (cookie max-age is the long session, default 30 days). The refresh
    /// cookie is path-scoped to /api/auth/refresh, so the browser does not
    /// send it here. The session JWT, often already expired, is the proof
    /// that arrives. Logged out means `refresh` is null. `expires_at` is
    /// ignored on purpose.
    async fn session_unlocks(&self, facts: Option<&LoginRequestFacts>, user_id: Uuid) -> bool {
        let Some(facts) = facts else {
            return false;
        };

        for refresh in &facts.refresh_values {
            let Ok(id) = Uuid::parse_str(refresh) else {
                continue;
            };
            if let Ok(found) = self.auth.get_by_refresh(id).await {
                if found.session.user_id == user_id && found.session.refresh.is_some() {
                    return true;
                }
            }
        }

        let secret = self.auth.context.config.auth.jwt_secret.as_str();
        for jwt in &facts.jwt_values {
            let Ok(claims) = crate::jwt::extract(jwt, secret) else {
                continue;
            };
            if claims.sub != user_id {
                continue;
            }
            if let Ok(found) = self.auth.get_by_device_id(claims.device).await {
                if found.session.user_id == user_id && found.session.refresh.is_some() {
                    return true;
                }
            }
        }

        false
    }
}

/// Headers and cookies copied off the request before any await. `HttpRequest`
/// is not `Send`.
struct LoginRequestFacts {
    refresh_values: Vec<String>,
    jwt_values: Vec<String>,
    web_client: bool,
    forced: Option<bool>,
}

impl LoginRequestFacts {
    fn capture(req: &HttpRequest, refresh_cookie: &str, session_cookie: &str) -> Self {
        Self {
            refresh_values: refresh_candidates(req, refresh_cookie),
            jwt_values: jwt_candidates(req, session_cookie),
            web_client: client_header_is_web(req),
            forced: test_override(req),
        }
    }
}

fn second_factor_enforced(facts: Option<&LoginRequestFacts>) -> bool {
    let Some(facts) = facts else {
        return SIGNATURE_2FA_POLICY.load(Ordering::Relaxed);
    };
    if let Some(forced) = facts.forced {
        return forced;
    }
    // The bundled web always sends this header and can prompt. Sending it
    // only makes the check stricter. It is not a credential, and any other
    // value (or none) follows the compiled version policy.
    if facts.web_client {
        return true;
    }
    SIGNATURE_2FA_POLICY.load(Ordering::Relaxed)
}

fn client_header_is_web(req: &HttpRequest) -> bool {
    req.headers()
        .get("x-hoodik-client")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim() == "web")
}

fn test_override(req: &HttpRequest) -> Option<bool> {
    #[cfg(not(feature = "mock"))]
    {
        let _ = req;
        None
    }
    #[cfg(feature = "mock")]
    {
        match req
            .headers()
            .get("x-hoodik-test-signature-2fa")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
        {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => None,
        }
    }
}

fn usable(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.is_empty() || value == "destroyed" {
        None
    } else {
        Some(value)
    }
}

fn header_text(req: &HttpRequest, name: &str) -> Option<String> {
    req.headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(usable)
        .map(str::to_string)
}

fn cookie_text(req: &HttpRequest, name: &str) -> Option<String> {
    req.cookie(name)
        .as_ref()
        .map(|cookie| cookie.value().to_string())
        .and_then(|value| usable(&value).map(str::to_string))
}

fn refresh_candidates(req: &HttpRequest, refresh_cookie: &str) -> Vec<String> {
    let mut values = Vec::new();
    if let Some(value) = header_text(req, "x-auth-refresh") {
        values.push(value);
    }
    if let Some(value) = cookie_text(req, refresh_cookie) {
        values.push(value);
    }
    values
}

fn jwt_candidates(req: &HttpRequest, session_cookie: &str) -> Vec<String> {
    let mut values = Vec::new();
    if let Some(header) = header_text(req, "authorization") {
        if let Some(token) = header.strip_prefix("Bearer ") {
            if let Some(token) = usable(token) {
                values.push(token.to_string());
            }
        }
    }
    if let Some(value) = cookie_text(req, session_cookie) {
        values.push(value);
    }
    values
}

#[async_trait::async_trait]
impl AuthProvider for SignatureProvider<'_> {
    async fn authenticate(&self, user_agent: &str, ip: &str) -> AppResult<Authenticated> {
        // No request here, so there is no session proof and no web-client
        // header. Callers that have the request use authenticate_request.
        self.authenticate_inner(None, user_agent, ip).await
    }
}
