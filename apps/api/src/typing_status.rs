//! A personal typing indicator, like Discord's: up to three emoji beside the
//! person's name and a word that replaces "typing" ("Rose is yapping…").
//! Account-wide, shown wherever the person types; typing events carry it, so
//! it costs viewers nothing extra.
use crate::{ApiError, AppState, auth::Principal, chat};
use axum::{Extension, Json, Router, extract::State, routing::get};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;

pub(crate) const EMOJI_MAX: usize = 3;
pub(crate) const VERB_MAX: usize = 24;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/account/typing-status", get(show).put(set))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    emojis: Vec<String>,
    verb: Option<String>,
}

/// `{emojis, verb}`; `verb` is null for the plain "typing".
fn status_json(emojis: &[String], verb: Option<&str>) -> Value {
    json!({"emojis": emojis, "verb": verb})
}

/// The status a typing event carries, or None for the plain indicator.
pub(crate) async fn for_event(connection: &mut PgConnection, user: i64) -> Option<Value> {
    let (emojis, verb) = load(connection, user).await.ok()?;
    (!emojis.is_empty() || verb.is_some()).then(|| status_json(&emojis, verb.as_deref()))
}

/// For `/api/account/me`.
pub(crate) async fn own(connection: &mut PgConnection, user: i64) -> Result<Value, sqlx::Error> {
    let (emojis, verb) = load(connection, user).await?;
    Ok(status_json(&emojis, verb.as_deref()))
}

async fn load(
    connection: &mut PgConnection,
    user: i64,
) -> Result<(Vec<String>, Option<String>), sqlx::Error> {
    sqlx::query_as("SELECT typing_emojis, typing_verb FROM public.users WHERE id=$1")
        .bind(user)
        .fetch_one(connection)
        .await
}

async fn show(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.database.as_ref().ok_or_else(chat::unavailable)?;
    let mut connection = pool.acquire().await.map_err(|_| chat::unavailable())?;
    own(&mut connection, principal.user.id)
        .await
        .map(Json)
        .map_err(|_| chat::unavailable())
}

async fn set(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<Input>,
) -> Result<Json<Value>, ApiError> {
    let (emojis, verb) = validate(input)?;
    let pool = state.database.as_ref().ok_or_else(chat::unavailable)?;
    sqlx::query(
        "UPDATE public.users SET typing_emojis=$2,typing_verb=$3,updated_at=now() WHERE id=$1",
    )
    .bind(principal.user.id)
    .bind(&emojis)
    .bind(&verb)
    .execute(pool)
    .await
    .map_err(|_| chat::unavailable())?;
    Ok(Json(status_json(&emojis, verb.as_deref())))
}

/// Emoji must be supported Unicode emoji (custom emoji belong to one space,
/// and the status shows everywhere). The verb is trimmed with inner spaces
/// collapsed; blank or "typing" means the plain indicator.
fn validate(input: Input) -> Result<(Vec<String>, Option<String>), ApiError> {
    let bad = |message: &'static str| ApiError::new(axum::http::StatusCode::BAD_REQUEST, message);
    if input.emojis.len() > EMOJI_MAX {
        return Err(bad("choose up to 3 emoji"));
    }
    let emojis = input
        .emojis
        .iter()
        .map(|emoji| chat::normalized_emoji(emoji).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let verb = input
        .verb
        .map(|verb| verb.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|verb| !verb.is_empty() && !verb.eq_ignore_ascii_case("typing"));
    if let Some(verb) = &verb {
        if verb.chars().count() > VERB_MAX {
            return Err(bad("keep it to 24 characters"));
        }
        if verb.chars().any(char::is_control) {
            return Err(bad("the word can't contain control characters"));
        }
    }
    Ok((emojis, verb))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(emojis: &[&str], verb: Option<&str>) -> Result<(Vec<String>, Option<String>), u16> {
        validate(Input {
            emojis: emojis.iter().map(|e| (*e).to_owned()).collect(),
            verb: verb.map(str::to_owned),
        })
        .map_err(|error| error.status.as_u16())
    }

    #[test]
    fn statuses_keep_emoji_order_and_tidy_the_verb() {
        assert_eq!(
            check(&["🦆", "💯", "🦆"], Some("  yapping   away ")),
            Ok((
                vec!["🦆".into(), "💯".into(), "🦆".into()],
                Some("yapping away".into())
            ))
        );
        // Blank and "typing" are the plain indicator.
        assert_eq!(check(&[], Some("   ")), Ok((vec![], None)));
        assert_eq!(
            check(&["🔥"], Some("Typing")),
            Ok((vec!["🔥".into()], None))
        );
        // 24 characters fit; 25 do not, counted as characters, not bytes.
        assert!(check(&[], Some(&"é".repeat(24))).is_ok());
        assert_eq!(check(&[], Some(&"a".repeat(25))), Err(400));
        assert_eq!(check(&["🦆", "💯", "🦆", "🔥"], None), Err(400));
        assert_eq!(check(&["not emoji"], None), Err(400));
        assert_eq!(check(&["custom:Ab3Cd4Ef5Gh6"], None), Err(400));
        assert_eq!(check(&[], Some("yap\u{0}")), Err(400));
    }
}
