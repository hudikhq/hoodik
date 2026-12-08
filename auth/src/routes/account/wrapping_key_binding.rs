use actix_web::{route, web, HttpResponse};
use context::Context;
use entity::{users, ActiveValue};
use error::{AppResult, Error};
use serde::Deserialize;

use crate::{auth::Auth, contracts::repository::Repository, data::authenticated::Authenticated};

/// Body of `POST /api/auth/wrapping-key-binding`. The server rebuilds the
/// signed bytes from the caller's user id, identity key, and wrapping key
/// plus these three fields. The client does not send a key or a body.
#[derive(Debug, Deserialize)]
pub struct PublishWrappingKeyBinding {
    pub issued_at: i64,
    pub wrap_alg: String,
    pub signature: String,
}

/// Store the caller's wrapping-key declaration after checking the signature
/// against the keys already on the row. Share routes do not read the column
/// and never require a value here.
#[route("/api/auth/wrapping-key-binding", method = "POST")]
pub(crate) async fn publish_wrapping_key_binding(
    context: web::Data<Context>,
    authenticated: Authenticated,
    body: web::Json<PublishWrappingKeyBinding>,
) -> AppResult<HttpResponse> {
    let user = &authenticated.user;
    if user.key_type != "curve25519" {
        return Err(Error::as_validation("key_type", "unavailable"));
    }
    let wrapping_pubkey = user
        .wrapping_pubkey
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::as_validation("wrapping_pubkey", "unavailable"))?;

    let payload = body.into_inner();
    let user_id = *user.id.as_bytes();
    cryptfns::binding::verify_binding(
        &user_id,
        &user.pubkey,
        wrapping_pubkey,
        &payload.wrap_alg,
        payload.issued_at,
        &payload.signature,
    )
    .map_err(|_| Error::as_validation("signature", "invalid"))?;

    let stored =
        cryptfns::binding::format_stored(payload.issued_at, &payload.wrap_alg, &payload.signature)
            .map_err(|_| Error::as_validation("signature", "invalid"))?;

    let auth = Auth::new(&context);
    let updated = auth
        .update_user(
            user.id,
            users::ActiveModel {
                wrapping_key_binding: ActiveValue::Set(Some(stored)),
                ..Default::default()
            },
        )
        .await?;
    Ok(HttpResponse::Ok().json(updated))
}
