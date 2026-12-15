use crate::{ApiError, RuntimeEnvironment, accounts, email};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use std::{net::IpAddr, sync::Arc};
use subtle::ConstantTimeEq;
use uuid::Uuid;

const CODE_LIFETIME: Duration = Duration::minutes(10);
/// Minimum wait before replacing an unconsumed, unexpired code for the same
/// email and source. Prevents bypassing the resend cooldown via "Use a
/// different email" or repeated requests while keeping the active code usable.
const CODE_COOLDOWN: Duration = Duration::seconds(60);
const SESSION_LIFETIME: Duration = Duration::days(30);
/// Use renews a session at most this often, so requests don't each write.
const SESSION_RENEWAL: Duration = Duration::days(1);
// Excludes visually ambiguous characters: 0/O, 1/I/L, and U/V.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTWXYZ23456789";
const EXTERNAL_ID_ALPHABET: &[u8] =
    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const EXTERNAL_ID_LENGTH: usize = 12;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub(crate) struct AuthVerifier {
    enabled: Option<EnabledAuth>,
    #[cfg(test)]
    bypass: bool,
}

#[derive(Clone)]
struct EnabledAuth {
    secret: Arc<[u8]>,
    sender: Arc<dyn email::EmailSender>,
    limits: AuthLimits,
    review: Option<ReviewAccount>,
}

/// One account whose sign-in code is fixed, for App Store and Google Play
/// reviewers who cannot read the account's inbox. Its code is never emailed and
/// still goes through the normal challenge, attempt and rate limits.
#[derive(Clone)]
struct ReviewAccount {
    email: String,
    code: String,
}

impl ReviewAccount {
    fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Self>, String> {
        Self::parse(
            environment.get("AUTH_REVIEW_EMAIL"),
            environment.get("AUTH_REVIEW_CODE"),
        )
    }

    fn parse(email: Option<String>, code: Option<String>) -> Result<Option<Self>, String> {
        let email = email.filter(|value| !value.trim().is_empty());
        let code = code.filter(|value| !value.trim().is_empty());
        let (email, code) = match (email, code) {
            (None, None) => return Ok(None),
            (Some(email), Some(code)) => (email, code),
            _ => return Err("AUTH_REVIEW_EMAIL and AUTH_REVIEW_CODE must be set together".into()),
        };
        let email = normalize_email(&email)
            .map_err(|_| "AUTH_REVIEW_EMAIL must be a deliverable email address".to_string())?;
        let code = code.trim().to_string();
        if code.len() != 6 || !code.bytes().all(|byte| CODE_ALPHABET.contains(&byte)) {
            return Err(format!(
                "AUTH_REVIEW_CODE must be 6 characters from {}",
                String::from_utf8_lossy(CODE_ALPHABET)
            ));
        }
        Ok(Some(Self { email, code }))
    }
}

#[derive(Clone, Copy)]
struct AuthLimits {
    code_attempts: i16,
    email_15m: i64,
    email_daily: i64,
    email_daily_cap: i64,
    ip_hourly: i64,
    global_hourly: i64,
}

impl AuthLimits {
    fn from_env(environment: &RuntimeEnvironment) -> Result<Self, String> {
        Ok(Self {
            code_attempts: parse_limit(environment, "AUTH_CODE_ATTEMPTS", 3, 10)? as i16,
            email_15m: parse_limit(environment, "AUTH_EMAIL_15M_LIMIT", 3, 100)?,
            email_daily: parse_limit(environment, "AUTH_EMAIL_DAILY_LIMIT", 24, 1_000)?,
            email_daily_cap: parse_limit(environment, "AUTH_EMAIL_DAILY_CAP", 50, 10_000)?,
            ip_hourly: parse_limit(environment, "AUTH_IP_HOURLY_LIMIT", 10, 10_000)?,
            global_hourly: parse_limit(environment, "AUTH_GLOBAL_HOURLY_LIMIT", 500, 1_000_000)?,
        })
    }
}

impl Default for AuthLimits {
    fn default() -> Self {
        Self {
            code_attempts: 3,
            email_15m: 3,
            email_daily: 24,
            email_daily_cap: 50,
            ip_hourly: 10,
            global_hourly: 500,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Principal {
    pub user: accounts::User,
    pub token_hash: Vec<u8>,
}

#[derive(FromRow)]
struct AuthenticatedSession {
    #[sqlx(flatten)]
    user: accounts::User,
    renew: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RequestedCode {
    pub challenge_id: Uuid,
    pub resend_after_seconds: u64,
    pub resends_remaining: u8,
    pub reused: bool,
}

#[derive(Debug)]
pub(crate) struct VerifiedSession {
    pub user: accounts::User,
    pub token: String,
    pub user_created: bool,
}

#[derive(FromRow)]
struct Challenge {
    email: String,
    code_hash: Vec<u8>,
    attempts_remaining: i16,
    expires_at: chrono::DateTime<Utc>,
    consumed_at: Option<chrono::DateTime<Utc>>,
}

#[derive(FromRow)]
struct VerifiedUser {
    id: i64,
    external_id: String,
    avatar_id: i16,
    avatar_asset: Option<String>,
    email: Option<String>,
    username: Option<String>,
    display_name: Option<String>,
    country: Option<String>,
    created: bool,
}

impl AuthVerifier {
    pub fn new() -> Self {
        Self {
            enabled: None,
            #[cfg(test)]
            bypass: false,
        }
    }

    pub async fn from_env(environment: &RuntimeEnvironment) -> Result<Self, String> {
        let Some(secret) = environment
            .get("AUTH_SECRET")
            .filter(|value| !value.trim().is_empty())
        else {
            tracing::info!("AUTH_SECRET unset; account login remains disabled");
            return Ok(Self::new());
        };
        if secret.len() < 32 {
            return Err("AUTH_SECRET must contain at least 32 bytes".into());
        }
        let limits = AuthLimits::from_env(environment)?;
        let review = ReviewAccount::from_env(environment)?;
        if review.is_some() {
            tracing::info!("app review sign-in account configured");
        }
        let sender = email::SesEmailSender::from_env(environment).await?;
        Ok(Self {
            enabled: Some(EnabledAuth {
                secret: Arc::from(secret.into_bytes()),
                sender: Arc::new(sender),
                limits,
                review,
            }),
            #[cfg(test)]
            bypass: false,
        })
    }

    /// Flags the app-review account, and only it, so it can reach only the
    /// Caper team (`direct_contact_allowed`), including sessions that signed
    /// in before the flag existed or before `AUTH_REVIEW_EMAIL` changed.
    pub async fn sync_review_account(&self, pool: &PgPool) -> Result<(), sqlx::Error> {
        let email = self
            .enabled
            .as_ref()
            .and_then(|auth| auth.review.as_ref())
            .map(|review| review.email.as_str());
        sqlx::query(
            "UPDATE public.users SET review_account=COALESCE(email=$1,false)
             WHERE review_account OR email=$1",
        )
        .bind(email)
        .execute(pool)
        .await
        .map(|_| ())
    }

    #[cfg(test)]
    pub fn test_bypass() -> Self {
        Self {
            enabled: None,
            bypass: true,
        }
    }

    #[cfg(test)]
    pub fn is_test_bypass(&self) -> bool {
        self.bypass
    }

    fn enabled(&self) -> Result<&EnabledAuth, ApiError> {
        self.enabled.as_ref().ok_or_else(unavailable)
    }

    pub async fn request_code(
        &self,
        pool: Option<&PgPool>,
        email: &str,
        ip: IpAddr,
    ) -> Result<RequestedCode, ApiError> {
        let auth = self.enabled()?;
        let pool = pool.ok_or_else(unavailable)?;
        let email = normalize_email(email)?;
        let ip_hash = keyed_hash(
            &auth.secret,
            b"ip",
            rate_limit_network(ip).to_string().as_bytes(),
        );
        let email_lock_hash = keyed_hash(&auth.secret, b"email-lock", email.as_bytes());
        let ip_lock_hash = keyed_hash(&auth.secret, b"ip-lock", &ip_hash);
        let global_lock_hash = keyed_hash(&auth.secret, b"global-send-lock", b"caper");
        let mut lock_ids = [
            i64::from_be_bytes(email_lock_hash[..8].try_into().expect("hash length")),
            i64::from_be_bytes(ip_lock_hash[..8].try_into().expect("hash length")),
            i64::from_be_bytes(global_lock_hash[..8].try_into().expect("hash length")),
        ];
        lock_ids.sort_unstable();
        // Single-use codes are pruned after a week, outside the global send
        // lock so table cleanup never serializes concurrent sign-ins.
        // Expired and revoked sessions are kept as sign-in history.
        sqlx::query(
            "DELETE FROM public.auth_email_challenges
             WHERE created_at < now() - interval '7 days'",
        )
        .execute(pool)
        .await
        .map_err(database_unavailable)?;

        let mut transaction = pool.begin().await.map_err(database_unavailable)?;
        for lock_id in lock_ids {
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(lock_id)
                .execute(&mut *transaction)
                .await
                .map_err(database_unavailable)?;
        }

        let cooldown_secs = CODE_COOLDOWN.num_seconds();
        // One round trip while every sign-in request waits on the global lock.
        // The strict per-email windows count only this requester's codes, so a
        // stranger asking for someone else's address cannot lock its owner out.
        // The looser absolute daily cap still bounds email bombing from many
        // addresses.
        let (
            email_recent,
            email_daily,
            email_daily_all,
            ip_hourly,
            global_hourly,
            active_id,
            active_cooldown,
        ): (i64, i64, i64, i64, i64, Option<Uuid>, Option<i64>) = sqlx::query_as(
            "SELECT
                (SELECT count(*) FROM public.auth_email_challenges
                 WHERE email = $1 AND request_ip_hash = $2 AND delivery_failed_at IS NULL
                   AND created_at > now() - interval '15 minutes'),
                (SELECT count(*) FROM public.auth_email_challenges
                 WHERE email = $1 AND request_ip_hash = $2 AND delivery_failed_at IS NULL
                   AND created_at > now() - interval '24 hours'),
                (SELECT count(*) FROM public.auth_email_challenges
                 WHERE email = $1 AND delivery_failed_at IS NULL
                   AND created_at > now() - interval '24 hours'),
                (SELECT count(*) FROM public.auth_email_challenges
                 WHERE request_ip_hash = $2 AND delivery_failed_at IS NULL
                   AND created_at > now() - interval '1 hour'),
                (SELECT count(*) FROM public.auth_email_challenges
                 WHERE delivery_failed_at IS NULL AND created_at > now() - interval '1 hour'),
                active.id,
                active.cooldown_remaining_secs
             FROM (SELECT 1) AS _
             LEFT JOIN LATERAL (
                 SELECT id,
                        GREATEST(
                            0,
                            LEAST(
                                $3,
                                ceil(extract(epoch FROM (created_at + make_interval(secs => $3::float8) - now())))::bigint
                            )
                        ) AS cooldown_remaining_secs
                 FROM public.auth_email_challenges
                 WHERE email = $1
                   AND request_ip_hash = $2
                   AND consumed_at IS NULL
                   AND expires_at > now()
                 ORDER BY created_at DESC
                 LIMIT 1
             ) AS active ON true",
        )
        .bind(&email)
        .bind(&ip_hash)
        .bind(cooldown_secs)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_unavailable)?;

        // While this requester still has a fresh, unconsumed code for this
        // address, reuse it without emailing again (for example after clicking
        // "Use a different email" and entering the same address).
        if let (Some(active_id), Some(remaining_secs)) = (active_id, active_cooldown)
            && remaining_secs > 0
        {
            let resends_remaining =
                remaining_for_requester(auth.limits, email_recent, email_daily, ip_hourly);
            let resend_after_seconds = if resends_remaining == 0 {
                limit_wait_secs(&mut transaction, auth.limits, &email, &ip_hash)
                    .await?
                    .max(remaining_secs as u64)
            } else {
                remaining_secs as u64
            };
            transaction.commit().await.map_err(database_unavailable)?;
            return Ok(RequestedCode {
                challenge_id: active_id,
                resend_after_seconds,
                resends_remaining,
                reused: true,
            });
        }

        let requester_limited = email_recent >= auth.limits.email_15m
            || email_daily >= auth.limits.email_daily
            || ip_hourly >= auth.limits.ip_hourly;
        if requester_limited {
            let wait_secs =
                limit_wait_secs(&mut transaction, auth.limits, &email, &ip_hash).await?;
            transaction.commit().await.map_err(database_unavailable)?;
            // A still-valid code stays usable; without one, say so instead of
            // pretending a code went out.
            return match active_id {
                Some(active_id) => Ok(RequestedCode {
                    challenge_id: active_id,
                    resend_after_seconds: wait_secs,
                    resends_remaining: 0,
                    reused: true,
                }),
                None => Err(ApiError::new(
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    "too many codes requested",
                )
                .with_retry_after(wait_secs)),
            };
        }

        let id = Uuid::new_v4();
        let resends_remaining = remaining_for_requester(
            auth.limits,
            email_recent + 1,
            email_daily + 1,
            ip_hourly + 1,
        );
        let review_code = auth
            .review
            .as_ref()
            .filter(|review| review.email == email)
            .map(|review| review.code.clone());
        // Cross-source and global caps stay indistinguishable from a normal send
        // so one caller cannot infer other people's requests for an address.
        if email_daily_all >= auth.limits.email_daily_cap
            || global_hourly >= auth.limits.global_hourly
        {
            transaction.commit().await.map_err(database_unavailable)?;
            return Ok(RequestedCode {
                challenge_id: id,
                resend_after_seconds: cooldown_secs as u64,
                resends_remaining,
                reused: false,
            });
        }

        let is_review = review_code.is_some();
        let code = review_code.unwrap_or_else(random_code);
        let code_hash = code_hash(&auth.secret, id, &email, &code);
        // A new code replaces only this requester's pending codes; someone
        // else's request must not cancel the code its owner is about to type.
        sqlx::query(
            "UPDATE public.auth_email_challenges SET consumed_at = now()
             WHERE email = $1 AND request_ip_hash = $2 AND consumed_at IS NULL",
        )
        .bind(&email)
        .bind(&ip_hash)
        .execute(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        sqlx::query(
            "INSERT INTO public.auth_email_challenges
             (id, email, code_hash, request_ip_hash, attempts_remaining, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(&email)
        .bind(code_hash)
        .bind(&ip_hash)
        .bind(auth.limits.code_attempts)
        .bind(Utc::now() + CODE_LIFETIME)
        .execute(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        // The last allowed code waits for the limit window, not the cooldown.
        let resend_after_seconds = if resends_remaining == 0 {
            limit_wait_secs(&mut transaction, auth.limits, &email, &ip_hash)
                .await?
                .max(cooldown_secs as u64)
        } else {
            cooldown_secs as u64
        };
        transaction.commit().await.map_err(database_unavailable)?;

        let requested = RequestedCode {
            challenge_id: id,
            resend_after_seconds,
            resends_remaining,
            reused: false,
        };
        if is_review {
            tracing::info!("app review sign-in code requested");
            return Ok(requested);
        }
        if auth.sender.send_login_code(&email, &code).await.is_err() {
            let _ = sqlx::query(
                "UPDATE public.auth_email_challenges
                 SET consumed_at = now(), delivery_failed_at = now() WHERE id = $1",
            )
            .bind(id)
            .execute(pool)
            .await;
            return Err(unavailable());
        }
        Ok(requested)
    }

    pub async fn verify_code(
        &self,
        pool: Option<&PgPool>,
        challenge_id: Uuid,
        code: &str,
    ) -> Result<VerifiedSession, ApiError> {
        let auth = self.enabled()?;
        let pool = pool.ok_or_else(unavailable)?;
        if code.len() != 6 || !code.bytes().all(|byte| CODE_ALPHABET.contains(&byte)) {
            return Err(invalid_code(None));
        }
        let mut transaction = pool.begin().await.map_err(database_unavailable)?;
        let challenge: Option<Challenge> = sqlx::query_as(
            "SELECT email, code_hash, attempts_remaining, expires_at, consumed_at
             FROM public.auth_email_challenges WHERE id = $1 FOR UPDATE",
        )
        .bind(challenge_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        let Some(challenge) = challenge else {
            return Err(invalid_code(None));
        };
        if challenge.consumed_at.is_some()
            || challenge.expires_at <= Utc::now()
            || challenge.attempts_remaining <= 0
        {
            transaction.commit().await.map_err(database_unavailable)?;
            return Err(invalid_code(Some(0)));
        }
        let expected = code_hash(&auth.secret, challenge_id, &challenge.email, code);
        if !bool::from(challenge.code_hash.ct_eq(&expected)) {
            let attempts_remaining = challenge.attempts_remaining - 1;
            sqlx::query(
                "UPDATE public.auth_email_challenges
                 SET attempts_remaining = $2,
                     consumed_at = CASE WHEN $2 = 0 THEN now() ELSE consumed_at END
                 WHERE id = $1",
            )
            .bind(challenge_id)
            .bind(attempts_remaining)
            .execute(&mut *transaction)
            .await
            .map_err(database_unavailable)?;
            transaction.commit().await.map_err(database_unavailable)?;
            return Err(invalid_code(Some(attempts_remaining as u8)));
        }

        sqlx::query("UPDATE public.auth_email_challenges SET consumed_at = now() WHERE id = $1")
            .bind(challenge_id)
            .execute(&mut *transaction)
            .await
            .map_err(database_unavailable)?;
        let email_lock_hash = keyed_hash(
            &auth.secret,
            b"email-verify-lock",
            challenge.email.as_bytes(),
        );
        let email_lock_id =
            i64::from_be_bytes(email_lock_hash[..8].try_into().expect("hash length"));
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(email_lock_id)
            .execute(&mut *transaction)
            .await
            .map_err(database_unavailable)?;

        // Do not attempt an insert for an existing account: PostgreSQL advances an
        // identity sequence before resolving INSERT ... ON CONFLICT.
        let user: Option<VerifiedUser> = sqlx::query_as(
            "UPDATE public.users SET
                email_verified_at = COALESCE(email_verified_at, now()), updated_at = now()
             WHERE email = $1 AND deleted_at IS NULL
             RETURNING id, external_id, avatar_id, avatar_asset, email, username, display_name, country, false AS created",
        )
        .bind(&challenge.email)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        let user = match user {
            Some(user) => Some(user),
            None => {
                let email_exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM public.users WHERE email = $1)",
                )
                .bind(&challenge.email)
                .fetch_one(&mut *transaction)
                .await
                .map_err(database_unavailable)?;
                if email_exists {
                    None
                } else {
                    sqlx::query_as(
                        "INSERT INTO public.users (external_id, email, email_verified_at)
                         VALUES ($1, $2, now())
                         RETURNING id, external_id, avatar_id, avatar_asset, email, username, display_name, country, true AS created",
                    )
                    .bind(random_external_id())
                    .bind(&challenge.email)
                    .fetch_optional(&mut *transaction)
                    .await
                    .map_err(database_unavailable)?
                }
            }
        };
        let Some(user) = user else {
            transaction.commit().await.map_err(database_unavailable)?;
            return Err(invalid_code(None));
        };
        let is_review = auth
            .review
            .as_ref()
            .is_some_and(|review| review.email == challenge.email);
        if is_review {
            sqlx::query("UPDATE public.users SET review_account=true WHERE id=$1")
                .bind(user.id)
                .execute(&mut *transaction)
                .await
                .map_err(database_unavailable)?;
        }
        let token_bytes: [u8; 32] = rand::random();
        let token = URL_SAFE_NO_PAD.encode(token_bytes);
        let token_hash = Sha256::digest(token.as_bytes()).to_vec();
        sqlx::query(
            "INSERT INTO public.account_sessions (token_hash, user_id, expires_at)
             VALUES ($1, $2, $3)",
        )
        .bind(token_hash)
        .bind(user.id)
        .bind(Utc::now() + SESSION_LIFETIME)
        .execute(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        transaction.commit().await.map_err(database_unavailable)?;
        if user.created && !is_review {
            // Sign-in never waits on, or fails because of, the welcome note.
            let sender = auth.sender.clone();
            let recipient = challenge.email.clone();
            tokio::spawn(async move {
                let _ = sender.send_welcome(&recipient).await;
            });
        }
        Ok(VerifiedSession {
            user: accounts::User {
                id: user.id,
                external_id: user.external_id,
                avatar_id: user.avatar_id,
                avatar_asset: user.avatar_asset,
                email: user.email,
                username: user.username,
                display_name: user.display_name,
                country: user.country,
            },
            token,
            user_created: user.created,
        })
    }

    pub async fn authenticate(
        &self,
        token: &str,
        pool: Option<&PgPool>,
    ) -> Result<Principal, ApiError> {
        #[cfg(test)]
        if self.bypass {
            return Ok(Principal {
                user: accounts::User {
                    id: 1,
                    external_id: "V1StGXR8_Z5jdHi6B-myT".into(),
                    avatar_id: 42,
                    avatar_asset: None,
                    email: None,
                    username: Some("test".into()),
                    display_name: Some("Test User".into()),
                    country: None,
                },
                token_hash: vec![],
            });
        }
        // Existing sessions are opaque database-backed credentials. Validating
        // them does not require the email-code signing key or an SES client;
        // the gateway must not gain login-issuance capabilities just to verify.
        let pool = pool.ok_or_else(unavailable)?;
        let token_hash = Sha256::digest(token.as_bytes()).to_vec();
        let session: AuthenticatedSession = sqlx::query_as(
            "SELECT u.id, u.external_id, u.avatar_id, u.avatar_asset, u.email, u.username, u.display_name, u.country,
                    s.expires_at < now() + make_interval(secs => $2) AS renew
             FROM public.account_sessions s
             JOIN public.users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()
               AND u.deleted_at IS NULL",
        )
        .bind(&token_hash)
        .bind((SESSION_LIFETIME - SESSION_RENEWAL).num_seconds() as f64)
        .fetch_optional(pool)
        .await
        .map_err(database_unavailable)?
        .ok_or_else(|| ApiError::new(axum::http::StatusCode::UNAUTHORIZED, "unauthorized"))?;
        if session.renew {
            // Sliding expiry: a session lapses after 30 days unused, not 30 days
            // after sign-in. Its push devices stop with it, so a fixed lifetime
            // silently ended phone notifications for people still using Caper.
            // Best effort: the request is already authorized.
            let _ = sqlx::query(
                "UPDATE public.account_sessions SET expires_at = now() + make_interval(secs => $2)
                 WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
            )
            .bind(&token_hash)
            .bind(SESSION_LIFETIME.num_seconds() as f64)
            .execute(pool)
            .await;
        }
        Ok(Principal {
            user: session.user,
            token_hash,
        })
    }

    /// Revokes the session and, with it, the push devices it registered.
    pub async fn logout(&self, pool: Option<&PgPool>, token_hash: &[u8]) -> Result<(), ApiError> {
        let pool = pool.ok_or_else(unavailable)?;
        let mut transaction = pool.begin().await.map_err(database_unavailable)?;
        sqlx::query(
            "UPDATE public.account_sessions SET revoked_at = now()
             WHERE token_hash = $1 AND revoked_at IS NULL",
        )
        .bind(token_hash)
        .execute(&mut *transaction)
        .await
        .map_err(database_unavailable)?;
        crate::push::revoke_session(&mut transaction, token_hash)
            .await
            .map_err(database_unavailable)?;
        transaction.commit().await.map_err(database_unavailable)
    }
}

fn normalize_email(value: &str) -> Result<String, ApiError> {
    let email = value.trim().to_ascii_lowercase();
    let domain = email.rsplit_once('@').map_or("", |(_, domain)| domain);
    let reserved = [
        "example.com",
        "example.net",
        "example.org",
        "example",
        "test",
        "invalid",
        "localhost",
    ]
    .iter()
    .any(|reserved| domain == *reserved || domain.ends_with(&format!(".{reserved}")));
    // A bare address only: display text ("Name <a@b.c>") would reach the same
    // inbox under a different account key, bypassing the per-address limits,
    // and an IP-literal domain sidesteps the reserved-domain check.
    let options = email_address::Options::default()
        .without_display_text()
        .without_domain_literal();
    if email.len() > 254
        || email_address::EmailAddress::parse_with_options(&email, options).is_err()
        || reserved
    {
        return Err(ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid email",
        ));
    }
    Ok(email)
}

/// The network an address is rate limited as. One IPv6 subscriber or host
/// usually holds a whole /64, so each of its addresses would otherwise get a
/// fresh hourly budget (and could drain the global one). IPv4-mapped IPv6
/// addresses count as their IPv4 address.
pub(crate) fn rate_limit_network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(std::net::Ipv6Addr::from(
                u128::from(v6) & !u128::from(u64::MAX),
            )),
        },
    }
}

/// Seconds until this requester may get another code: every exceeded window
/// allows one once its limit-th newest delivered code ages out. These windows
/// count only the requester's own codes, so the answer reveals nothing about
/// anyone else.
async fn limit_wait_secs(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    limits: AuthLimits,
    email: &str,
    ip_hash: &[u8],
) -> Result<u64, ApiError> {
    // Each window allows a new code once its limit-th newest code ages
    // out, and every exceeded window must allow it.
    let (wait_secs,): (i64,) = sqlx::query_as(
        "SELECT GREATEST(1,
            (SELECT ceil(extract(epoch FROM created_at + interval '15 minutes' - now()))::bigint
             FROM public.auth_email_challenges
             WHERE email = $1 AND request_ip_hash = $2 AND delivery_failed_at IS NULL
               AND created_at > now() - interval '15 minutes'
             ORDER BY created_at DESC OFFSET $3 LIMIT 1),
            (SELECT ceil(extract(epoch FROM created_at + interval '24 hours' - now()))::bigint
             FROM public.auth_email_challenges
             WHERE email = $1 AND request_ip_hash = $2 AND delivery_failed_at IS NULL
               AND created_at > now() - interval '24 hours'
             ORDER BY created_at DESC OFFSET $4 LIMIT 1),
            (SELECT ceil(extract(epoch FROM created_at + interval '1 hour' - now()))::bigint
             FROM public.auth_email_challenges
             WHERE request_ip_hash = $2 AND delivery_failed_at IS NULL
               AND created_at > now() - interval '1 hour'
             ORDER BY created_at DESC OFFSET $5 LIMIT 1))",
    )
    .bind(email)
    .bind(ip_hash)
    .bind(limits.email_15m - 1)
    .bind(limits.email_daily - 1)
    .bind(limits.ip_hourly - 1)
    .fetch_one(&mut **transaction)
    .await
    .map_err(database_unavailable)?;
    Ok(wait_secs as u64)
}

fn remaining_for_requester(
    limits: AuthLimits,
    email_recent: i64,
    email_daily: i64,
    ip_hourly: i64,
) -> u8 {
    let remaining = (limits.email_15m - email_recent)
        .min(limits.email_daily - email_daily)
        .min(limits.ip_hourly - ip_hourly)
        .max(0);
    u8::try_from(remaining).unwrap_or(u8::MAX)
}

fn keyed_hash(secret: &[u8], domain: &[u8], value: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(domain);
    mac.update(&[0]);
    mac.update(value);
    mac.finalize().into_bytes().to_vec()
}

fn code_hash(secret: &[u8], id: Uuid, email: &str, code: &str) -> Vec<u8> {
    let mut value = Vec::with_capacity(16 + email.len() + code.len() + 2);
    value.extend_from_slice(id.as_bytes());
    value.push(0);
    value.extend_from_slice(email.as_bytes());
    value.push(0);
    value.extend_from_slice(code.as_bytes());
    keyed_hash(secret, b"login-code", &value)
}

fn random_code() -> String {
    let mut rng = rand::rng();
    (0..6)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

fn random_external_id() -> String {
    random_id(EXTERNAL_ID_LENGTH)
}

pub(crate) fn random_id(length: usize) -> String {
    let mut rng = rand::rng();
    (0..length)
        .map(|_| EXTERNAL_ID_ALPHABET[rng.random_range(0..EXTERNAL_ID_ALPHABET.len())] as char)
        .collect()
}

fn parse_limit(
    environment: &RuntimeEnvironment,
    name: &'static str,
    default: i64,
    maximum: i64,
) -> Result<i64, String> {
    parse_limit_value(name, environment.get(name), default, maximum)
}

fn parse_limit_value(
    name: &'static str,
    value: Option<String>,
    default: i64,
    maximum: i64,
) -> Result<i64, String> {
    let Some(value) = value else {
        return Ok(default);
    };
    let parsed = value
        .parse::<i64>()
        .ok()
        .filter(|value| (1..=maximum).contains(value))
        .ok_or_else(|| format!("{name} must be an integer between 1 and {maximum}"))?;
    Ok(parsed)
}

fn invalid_code(attempts_remaining: Option<u8>) -> ApiError {
    let error = ApiError::new(
        axum::http::StatusCode::UNAUTHORIZED,
        "invalid or expired code",
    );
    match attempts_remaining {
        Some(attempts_remaining) => error.with_attempts_remaining(attempts_remaining),
        None => error,
    }
}

fn unavailable() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        "account service unavailable",
    )
}

fn database_unavailable(_: sqlx::Error) -> ApiError {
    tracing::error!("account database operation failed");
    unavailable()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RecordingSender {
        deliveries: std::sync::Mutex<Vec<(String, String)>>,
        welcomes: std::sync::Mutex<Vec<String>>,
        failing: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl email::EmailSender for RecordingSender {
        async fn send_login_code(&self, recipient: &str, code: &str) -> Result<(), ()> {
            if self.failing.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(());
            }
            self.deliveries
                .lock()
                .unwrap()
                .push((recipient.into(), code.into()));
            Ok(())
        }

        async fn send_welcome(&self, recipient: &str) -> Result<(), ()> {
            self.welcomes.lock().unwrap().push(recipient.into());
            Ok(())
        }
    }

    #[test]
    fn email_normalization_is_strict_and_code_hash_is_challenge_bound() {
        assert_eq!(
            normalize_email(" Person@Caper.CHAT ").unwrap(),
            "person@caper.chat"
        );
        assert!(normalize_email("not-an-email").is_err());
        // One inbox must not gain extra accounts or rate-limit keys.
        for alias in [
            "Name <person@caper.chat>",
            "<person@caper.chat>",
            "person@[192.0.2.10]",
            "person@[IPv6:2001:db8::1]",
            "x <person@example.com>",
        ] {
            assert!(normalize_email(alias).is_err(), "{alias}");
        }
        let id = Uuid::new_v4();
        let secret = b"a sufficiently long test-only secret";
        let hash = code_hash(secret, id, "person@example.com", "123456");
        assert_ne!(
            hash,
            code_hash(secret, Uuid::new_v4(), "person@example.com", "123456")
        );
        assert_ne!(hash, code_hash(secret, id, "other@example.com", "123456"));
        assert_ne!(hash, code_hash(secret, id, "person@example.com", "654321"));
    }

    #[test]
    fn reserved_email_domains_are_rejected_without_blocking_real_test_names() {
        for domain in [
            "example.com",
            "Example.NET",
            "example.org",
            "sub.example.com",
            "example",
            "team.example",
            "test",
            "mail.test",
            "invalid",
            "mail.invalid",
            "localhost",
            "mail.localhost",
        ] {
            assert!(
                normalize_email(&format!("person@{domain}")).is_err(),
                "{domain}"
            );
        }
        for email in [
            "test@gmail.com",
            "example@caper.chat",
            "person@test.com",
            "person@myexample.com",
            "person@example.com.au",
        ] {
            assert!(normalize_email(email).is_ok(), "{email}");
        }
    }

    #[tokio::test]
    async fn reserved_domains_never_access_database_or_send_email() {
        let sender = Arc::new(RecordingSender {
            deliveries: std::sync::Mutex::new(vec![]),
            welcomes: std::sync::Mutex::new(vec![]),
            failing: Default::default(),
        });
        let verifier = AuthVerifier {
            enabled: Some(EnabledAuth {
                secret: Arc::from(b"a sufficiently long test-only auth secret".as_slice()),
                sender: sender.clone(),
                limits: AuthLimits::default(),
                review: None,
            }),
            bypass: false,
        };
        // A lazy pool cannot connect: reaching the database would fail the test
        // instead of producing the validation error below.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost:1/unreachable")
            .unwrap();
        let ip = "192.0.2.10".parse().unwrap();
        let reserved = verifier
            .request_code(Some(&pool), "person@example.com", ip)
            .await
            .unwrap_err();
        assert_eq!(reserved.status, axum::http::StatusCode::BAD_REQUEST);
        assert!(sender.deliveries.lock().unwrap().is_empty());
    }

    #[test]
    fn review_account_requires_both_settings_and_a_valid_code() {
        assert!(ReviewAccount::parse(None, None).unwrap().is_none());
        assert!(
            ReviewAccount::parse(Some(" ".into()), Some("".into()))
                .unwrap()
                .is_none()
        );
        let review =
            ReviewAccount::parse(Some(" Review@Caper.CHAT ".into()), Some("K7MP3Q".into()))
                .unwrap()
                .unwrap();
        assert_eq!(review.email, "review@caper.chat");
        assert_eq!(review.code, "K7MP3Q");
        assert!(ReviewAccount::parse(Some("review@caper.chat".into()), None).is_err());
        assert!(ReviewAccount::parse(None, Some("K7MP3Q".into())).is_err());
        assert!(
            ReviewAccount::parse(Some("review@example.com".into()), Some("K7MP3Q".into())).is_err()
        );
        // Lowercase, ambiguous characters (0/O, 1/I/L, U/V) and wrong lengths are refused.
        for code in ["k7mp3q", "K7MP3O", "K7MP31", "K7MP3", "K7MP3QQ"] {
            assert!(
                ReviewAccount::parse(Some("review@caper.chat".into()), Some(code.into())).is_err(),
                "{code}"
            );
        }
    }

    #[test]
    fn ipv6_addresses_share_their_64_rate_limit_bucket() {
        let network = |value: &str| rate_limit_network(value.parse().unwrap()).to_string();
        assert_eq!(network("192.0.2.10"), "192.0.2.10");
        assert_eq!(network("::ffff:192.0.2.10"), "192.0.2.10");
        assert_eq!(
            network("2001:db8:1:2:aaaa:bbbb:cccc:dddd"),
            "2001:db8:1:2::"
        );
        assert_eq!(network("2001:db8:1:2::1"), network("2001:db8:1:2:ffff::9"));
        assert_ne!(network("2001:db8:1:2::1"), network("2001:db8:1:3::1"));
    }

    #[test]
    fn generated_codes_use_only_unambiguous_characters() {
        for _ in 0..100 {
            let code = random_code();
            assert_eq!(code.len(), 6);
            assert!(code.bytes().all(|byte| CODE_ALPHABET.contains(&byte)));
        }
    }

    #[test]
    fn generated_external_ids_are_twelve_alphanumeric_characters() {
        for _ in 0..100 {
            let external_id = random_external_id();
            assert_eq!(external_id.len(), EXTERNAL_ID_LENGTH);
            assert!(external_id.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        }
    }

    #[test]
    fn auth_limits_use_defaults_and_reject_unsafe_values() {
        assert_eq!(parse_limit_value("LIMIT", None, 3, 10).unwrap(), 3);
        assert_eq!(
            parse_limit_value("LIMIT", Some("7".into()), 3, 10).unwrap(),
            7
        );
        assert!(parse_limit_value("LIMIT", Some("0".into()), 3, 10).is_err());
        assert!(parse_limit_value("LIMIT", Some("11".into()), 3, 10).is_err());
        assert!(parse_limit_value("LIMIT", Some("many".into()), 3, 10).is_err());
        let defaults = AuthLimits::default();
        assert_eq!(remaining_for_requester(defaults, 1, 1, 1), 2);
        assert_eq!(remaining_for_requester(defaults, 2, 2, 2), 1);
        assert_eq!(remaining_for_requester(defaults, 3, 3, 3), 0);
        assert_eq!(remaining_for_requester(defaults, 1, 23, 5), 1);
        assert_eq!(remaining_for_requester(defaults, 1, 24, 5), 0);
        assert_eq!(remaining_for_requester(defaults, 1, 1, 10), 0);
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn email_code_creates_revocable_session_and_throttles_resends(pool: PgPool) {
        let sender = Arc::new(RecordingSender {
            deliveries: std::sync::Mutex::new(vec![]),
            welcomes: std::sync::Mutex::new(vec![]),
            failing: Default::default(),
        });
        let verifier = AuthVerifier {
            enabled: Some(EnabledAuth {
                secret: Arc::from(b"a sufficiently long test-only auth secret".as_slice()),
                sender: sender.clone(),
                limits: AuthLimits::default(),
                review: None,
            }),
            bypass: false,
        };
        let ip = "192.0.2.10".parse().unwrap();

        let challenge = verifier
            .request_code(Some(&pool), " Person@Caper.CHAT ", ip)
            .await
            .unwrap();
        assert!(!challenge.reused);
        assert_eq!(challenge.resend_after_seconds, 60);
        assert_eq!(challenge.resends_remaining, 2);
        let deliveries = sender.deliveries.lock().unwrap().clone();
        assert_eq!(deliveries[0].0, "person@caper.chat");
        let code = &deliveries[0].1;

        // Re-requesting the same email during the 60-second cooldown (for
        // example via "Use a different email") reuses the active challenge
        // without sending another email.
        let reused = verifier
            .request_code(Some(&pool), "person@caper.chat", ip)
            .await
            .unwrap();
        assert_eq!(reused.challenge_id, challenge.challenge_id);
        assert!(reused.reused);
        assert!((1..=60).contains(&reused.resend_after_seconds));
        assert_eq!(reused.resends_remaining, 2);
        assert_eq!(
            sender.deliveries.lock().unwrap().len(),
            1,
            "a repeated request within the cooldown must not send another email"
        );

        let wrong_code = if code == "AAAAAA" { "BBBBBB" } else { "AAAAAA" };
        let wrong = verifier
            .verify_code(Some(&pool), challenge.challenge_id, wrong_code)
            .await
            .unwrap_err();
        assert_eq!(wrong.status, axum::http::StatusCode::UNAUTHORIZED);
        assert_eq!(wrong.attempts_remaining, Some(2));
        let session = verifier
            .verify_code(Some(&pool), challenge.challenge_id, code)
            .await
            .unwrap();
        assert!(session.user_created);
        assert_eq!(session.user.email.as_deref(), Some("person@caper.chat"));
        assert!(session.user.username.is_none());

        // The next request prunes week-old codes but keeps expired sessions.
        let stale = Uuid::new_v4();
        sqlx::query(
            r"INSERT INTO public.auth_email_challenges
                (id, email, code_hash, request_ip_hash, attempts_remaining, expires_at, created_at)
              VALUES ($1, 'stale@caper.chat', '\x00', '\x00', 5,
                      now() - interval '8 days', now() - interval '8 days')",
        )
        .bind(stale)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            r"INSERT INTO public.account_sessions (token_hash, user_id, expires_at)
              VALUES ('\x00', $1, now() - interval '30 days')",
        )
        .bind(session.user.id)
        .execute(&pool)
        .await
        .unwrap();
        let repeat_challenge = verifier
            .request_code(Some(&pool), "person@caper.chat", ip)
            .await
            .unwrap();
        assert!(!repeat_challenge.reused);
        assert_eq!(repeat_challenge.resends_remaining, 1);
        let retained: (i64, i64) = sqlx::query_as(
            r"SELECT (SELECT count(*) FROM public.auth_email_challenges WHERE id = $1),
                     (SELECT count(*) FROM public.account_sessions WHERE token_hash = '\x00')",
        )
        .bind(stale)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(retained, (0, 1));
        let repeat_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        let repeat_session = verifier
            .verify_code(Some(&pool), repeat_challenge.challenge_id, &repeat_code)
            .await
            .unwrap();
        assert!(!repeat_session.user_created);
        tokio::task::yield_now().await;
        assert_eq!(
            *sender.welcomes.lock().unwrap(),
            ["person@caper.chat"],
            "only the newly created account is welcomed",
        );
        assert_eq!(repeat_session.user.id, session.user.id);
        assert_eq!(repeat_session.user.avatar_id, session.user.avatar_id);
        assert!((0..800).contains(&session.user.avatar_id));
        let next_user_id: i64 = sqlx::query_scalar(
            "INSERT INTO public.users (external_id, email)
             VALUES ('sequence-regression-check', 'next@example.com')
             RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(next_user_id, session.user.id + 1);

        let principal = verifier
            .authenticate(&session.token, Some(&pool))
            .await
            .unwrap();
        assert_eq!(principal.user.id, session.user.id);
        assert_eq!(principal.user.avatar_id, session.user.avatar_id);

        // Use slides the expiry: a session in daily use, and the phone push
        // registered with it, outlives 30 days after sign-in.
        let remaining = || {
            sqlx::query_scalar::<_, f64>(
                "SELECT extract(epoch FROM expires_at - now())::float8
                 FROM public.account_sessions WHERE token_hash = $1",
            )
            .bind(&principal.token_hash)
            .fetch_one(&pool)
        };
        let fresh = remaining().await.unwrap();
        verifier
            .authenticate(&session.token, Some(&pool))
            .await
            .unwrap();
        assert!(
            (remaining().await.unwrap() - fresh).abs() < 5.0,
            "a session renewed within the last day is not rewritten"
        );
        sqlx::query(
            "UPDATE public.account_sessions SET expires_at = now() + interval '1 hour' WHERE token_hash = $1",
        )
        .bind(&principal.token_hash)
        .execute(&pool)
        .await
        .unwrap();
        verifier
            .authenticate(&session.token, Some(&pool))
            .await
            .unwrap();
        assert!(remaining().await.unwrap() > Duration::days(29).num_seconds() as f64);

        verifier
            .logout(Some(&pool), &principal.token_hash)
            .await
            .unwrap();
        assert!(
            verifier
                .authenticate(&session.token, Some(&pool))
                .await
                .is_err()
        );

        let third = verifier
            .request_code(Some(&pool), "person@caper.chat", ip)
            .await
            .unwrap();
        assert!(!third.reused);
        assert_eq!(third.resends_remaining, 0);
        // Past the 60-second cooldown, a fourth request within 15 minutes
        // sends nothing, reuses the active third challenge, and says when a
        // new code is allowed: once the first code is 15 minutes old.
        sqlx::query(
            "UPDATE public.auth_email_challenges SET created_at = now() - interval '61 seconds' WHERE id = $1",
        )
        .bind(third.challenge_id)
        .execute(&pool)
        .await
        .unwrap();
        let fourth = verifier
            .request_code(Some(&pool), "person@caper.chat", ip)
            .await
            .unwrap();
        assert_eq!(fourth.challenge_id, third.challenge_id);
        assert!(fourth.reused);
        assert_eq!(fourth.resends_remaining, 0);
        assert!(
            (1..900).contains(&fourth.resend_after_seconds),
            "{}",
            fourth.resend_after_seconds
        );
        assert_eq!(
            sender.deliveries.lock().unwrap().len(),
            3,
            "the fourth request in 15 minutes must be silently throttled"
        );

        // Exhausting a code's attempts consumes it so "Email me a new code"
        // works immediately without waiting out the 60-second cooldown.
        let exhausted = verifier
            .request_code(Some(&pool), "attempts@caper.chat", ip)
            .await
            .unwrap();
        let exhausted_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        let incorrect = if exhausted_code == "AAAAAA" {
            "BBBBBB"
        } else {
            "AAAAAA"
        };
        for expected in [2, 1, 0] {
            let error = verifier
                .verify_code(Some(&pool), exhausted.challenge_id, incorrect)
                .await
                .unwrap_err();
            assert_eq!(error.attempts_remaining, Some(expected));
        }
        let consumed = verifier
            .verify_code(Some(&pool), exhausted.challenge_id, &exhausted_code)
            .await
            .unwrap_err();
        assert_eq!(consumed.attempts_remaining, Some(0));
        let fresh_after_exhausted = verifier
            .request_code(Some(&pool), "attempts@caper.chat", ip)
            .await
            .unwrap();
        assert_ne!(fresh_after_exhausted.challenge_id, exhausted.challenge_id);
        assert!(!fresh_after_exhausted.reused);
        assert_eq!(fresh_after_exhausted.resends_remaining, 1);

        let old = verifier
            .request_code(Some(&pool), "replacement@caper.chat", ip)
            .await
            .unwrap();
        let old_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        // Before 60 seconds, a duplicate request reuses `old` and leaves it valid.
        let duplicate = verifier
            .request_code(Some(&pool), "replacement@caper.chat", ip)
            .await
            .unwrap();
        assert_eq!(duplicate.challenge_id, old.challenge_id);
        assert!(duplicate.reused);
        // After 60 seconds, a new code supersedes `old`.
        sqlx::query(
            "UPDATE public.auth_email_challenges SET created_at = now() - interval '61 seconds' WHERE id = $1",
        )
        .bind(old.challenge_id)
        .execute(&pool)
        .await
        .unwrap();
        let replacement = verifier
            .request_code(Some(&pool), "replacement@caper.chat", ip)
            .await
            .unwrap();
        assert!(!replacement.reused);
        assert_ne!(replacement.challenge_id, old.challenge_id);
        let replacement_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        let superseded = verifier
            .verify_code(Some(&pool), old.challenge_id, &old_code)
            .await
            .unwrap_err();
        assert_eq!(superseded.attempts_remaining, Some(0));
        verifier
            .verify_code(Some(&pool), replacement.challenge_id, &replacement_code)
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn strangers_cannot_lock_out_or_cancel_another_requesters_code(pool: PgPool) {
        let sender = Arc::new(RecordingSender {
            deliveries: std::sync::Mutex::new(vec![]),
            welcomes: std::sync::Mutex::new(vec![]),
            failing: Default::default(),
        });
        let verifier = AuthVerifier {
            enabled: Some(EnabledAuth {
                secret: Arc::from(b"a sufficiently long test-only auth secret".as_slice()),
                sender: sender.clone(),
                limits: AuthLimits::default(),
                review: None,
            }),
            bypass: false,
        };
        let owner_ip: IpAddr = "192.0.2.10".parse().unwrap();
        let owner = verifier
            .request_code(Some(&pool), "victim@caper.chat", owner_ip)
            .await
            .unwrap();
        let owner_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();

        // Another source rotating through one IPv6 /64 shares the cooldown:
        // rapid requests send only one code.
        for host in 1..=4 {
            let stranger: IpAddr = format!("2001:db8:1:2::{host}").parse().unwrap();
            verifier
                .request_code(Some(&pool), "victim@caper.chat", stranger)
                .await
                .unwrap();
        }
        assert_eq!(
            sender.deliveries.lock().unwrap().len(),
            2,
            "rapid requests across one /64 reuse the active code during cooldown"
        );
        // Even spaced past the 60-second cooldown, the /64 is held to three
        // codes in 15 minutes.
        for host in 5..=8 {
            sqlx::query(
                "UPDATE public.auth_email_challenges
                 SET created_at = created_at - interval '61 seconds'
                 WHERE email = 'victim@caper.chat' AND id <> $1",
            )
            .bind(owner.challenge_id)
            .execute(&pool)
            .await
            .unwrap();
            let stranger: IpAddr = format!("2001:db8:1:2::{host}").parse().unwrap();
            verifier
                .request_code(Some(&pool), "victim@caper.chat", stranger)
                .await
                .unwrap();
        }
        assert_eq!(
            sender.deliveries.lock().unwrap().len(),
            4,
            "the /64 is held to three codes in 15 minutes"
        );

        // The owner's pending code still works, and the owner can still ask
        // for a new one.
        verifier
            .verify_code(Some(&pool), owner.challenge_id, &owner_code)
            .await
            .unwrap();
        let again = verifier
            .request_code(Some(&pool), "victim@caper.chat", owner_ip)
            .await
            .unwrap();
        assert_eq!(sender.deliveries.lock().unwrap().len(), 5);
        let again_code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        verifier
            .verify_code(Some(&pool), again.challenge_id, &again_code)
            .await
            .unwrap();

        // Many sources together stop at the absolute daily cap.
        for host in 10..70 {
            let stranger: IpAddr = format!("198.51.100.{host}").parse().unwrap();
            verifier
                .request_code(Some(&pool), "victim@caper.chat", stranger)
                .await
                .unwrap();
        }
        assert_eq!(
            sender.deliveries.lock().unwrap().len(),
            50,
            "no more than 50 codes a day go to one address"
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn review_account_signs_in_with_its_fixed_code_without_email(pool: PgPool) {
        let sender = Arc::new(RecordingSender {
            deliveries: std::sync::Mutex::new(vec![]),
            welcomes: std::sync::Mutex::new(vec![]),
            failing: Default::default(),
        });
        let verifier = AuthVerifier {
            enabled: Some(EnabledAuth {
                secret: Arc::from(b"a sufficiently long test-only auth secret".as_slice()),
                sender: sender.clone(),
                limits: AuthLimits::default(),
                review: ReviewAccount::parse(
                    Some("review@caper.chat".into()),
                    Some("K7MP3Q".into()),
                )
                .unwrap(),
            }),
            bypass: false,
        };
        let ip = "192.0.2.10".parse().unwrap();

        let challenge = verifier
            .request_code(Some(&pool), " Review@Caper.chat ", ip)
            .await
            .unwrap();
        assert!(sender.deliveries.lock().unwrap().is_empty());
        let wrong = verifier
            .verify_code(Some(&pool), challenge.challenge_id, "AAAAAA")
            .await
            .unwrap_err();
        assert_eq!(wrong.attempts_remaining, Some(2));
        let session = verifier
            .verify_code(Some(&pool), challenge.challenge_id, "K7MP3Q")
            .await
            .unwrap();
        assert_eq!(session.user.email.as_deref(), Some("review@caper.chat"));
        tokio::task::yield_now().await;
        assert!(sender.welcomes.lock().unwrap().is_empty());
        // Each challenge is still single use.
        assert!(
            verifier
                .verify_code(Some(&pool), challenge.challenge_id, "K7MP3Q")
                .await
                .is_err()
        );

        // Everyone else keeps random, emailed codes; the fixed code is not theirs.
        let other = verifier
            .request_code(Some(&pool), "person@caper.chat", ip)
            .await
            .unwrap();
        let delivered = sender.deliveries.lock().unwrap().clone();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, "person@caper.chat");
        if delivered[0].1 != "K7MP3Q" {
            assert!(
                verifier
                    .verify_code(Some(&pool), other.challenge_id, "K7MP3Q")
                    .await
                    .is_err()
            );
        }

        // The review account is rate limited like any other address.
        let second = verifier
            .request_code(Some(&pool), "review@caper.chat", ip)
            .await
            .unwrap();
        verifier
            .verify_code(Some(&pool), second.challenge_id, "K7MP3Q")
            .await
            .unwrap();
        let third = verifier
            .request_code(Some(&pool), "review@caper.chat", ip)
            .await
            .unwrap();
        assert_eq!(third.resends_remaining, 0);
        verifier
            .verify_code(Some(&pool), third.challenge_id, "K7MP3Q")
            .await
            .unwrap();
        let Err(throttled) = verifier
            .request_code(Some(&pool), "review@caper.chat", ip)
            .await
        else {
            panic!("the fourth request in 15 minutes must not create a challenge");
        };
        assert_eq!(throttled.status, axum::http::StatusCode::TOO_MANY_REQUESTS);
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn failed_sends_do_not_count_and_throttling_says_when_to_retry(pool: PgPool) {
        let sender = Arc::new(RecordingSender {
            deliveries: std::sync::Mutex::new(vec![]),
            welcomes: std::sync::Mutex::new(vec![]),
            failing: true.into(),
        });
        let verifier = AuthVerifier {
            enabled: Some(EnabledAuth {
                secret: Arc::from(b"a sufficiently long test-only auth secret".as_slice()),
                sender: sender.clone(),
                limits: AuthLimits::default(),
                review: None,
            }),
            bypass: false,
        };
        let ip: IpAddr = "192.0.2.20".parse().unwrap();
        let request = || verifier.request_code(Some(&pool), "outage@caper.chat", ip);
        let age_codes = || async {
            sqlx::query(
                "UPDATE public.auth_email_challenges SET created_at = created_at - interval '61 seconds'
                 WHERE email = 'outage@caper.chat'",
            )
            .execute(&pool)
            .await
            .unwrap();
        };

        // Three sends fail during an outage; none of them uses up a try.
        for _ in 0..3 {
            let error = request().await.err().unwrap();
            assert_eq!(error.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        }
        sender
            .failing
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let first = request().await.unwrap();
        assert!(!first.reused);
        assert_eq!(first.resends_remaining, 2);
        age_codes().await;
        request().await.unwrap();
        age_codes().await;
        let third = request().await.unwrap();
        assert_eq!(third.resends_remaining, 0);
        // The last allowed code says when the 15-minute window reopens (the
        // first code is 122 seconds old), not the 60-second cooldown.
        assert!(
            (776..=779).contains(&third.resend_after_seconds),
            "{}",
            third.resend_after_seconds
        );
        age_codes().await;
        assert_eq!(sender.deliveries.lock().unwrap().len(), 3);

        // The first delivered code is now 183 seconds old, so a fourth code is
        // allowed in 717 seconds. Meanwhile the third code stays usable.
        let held = request().await.unwrap();
        assert_eq!(held.challenge_id, third.challenge_id);
        assert!(held.reused);
        assert!(
            (715..=718).contains(&held.resend_after_seconds),
            "{}",
            held.resend_after_seconds
        );

        // With no usable code left, the request is refused, not faked.
        let code = sender.deliveries.lock().unwrap().last().unwrap().1.clone();
        verifier
            .verify_code(Some(&pool), third.challenge_id, &code)
            .await
            .unwrap();
        let refused = request().await.err().unwrap();
        assert_eq!(refused.status, axum::http::StatusCode::TOO_MANY_REQUESTS);
        let wait = refused.retry_after_seconds.unwrap();
        assert!((715..=718).contains(&wait), "{wait}");
        assert_eq!(sender.deliveries.lock().unwrap().len(), 3);
    }
}
