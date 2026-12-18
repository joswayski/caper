//! Uploaded files. Clients PUT to private staging objects. Completion verifies
//! and strips media metadata before publishing separate, server-written CDN
//! objects and signing short-lived delivery URLs.
use crate::{
    ApiError, AppState, RuntimeEnvironment,
    auth::Principal,
    auth::random_id,
    pictures::{self, Purpose},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{collections::HashMap, fmt::Write as _, sync::Arc, time::Duration};

pub(crate) const DEFAULT_QUOTA_BYTES: i64 = 10 * 1024 * 1024 * 1024;
const PREVIEW_MAX_BYTES: i64 = 512 * 1024;
const UPLOAD_URL_SECONDS: u64 = 15 * 60;
/// Photos, video and audio are cleaned on the API pod's scratch disk, which
/// holds the source and the result at once, so they stay within one `PUT`.
/// Other files can be as large as the owner's storage allows.
pub(crate) const MAX_CLEANED_BYTES: i64 = multipart::MAX_SINGLE_BYTES;
/// Part URLs requested at once.
const MAX_PART_URLS: usize = 100;
/// Unsent rows keep their reservation until every presigned `PUT` for them has
/// expired, with a margin for an upload that started just before expiry, so a
/// reused URL can't store bytes the quota no longer counts.
const UNSENT_RELEASE_SECONDS: i64 = UPLOAD_URL_SECONDS as i64 + 15 * 60;
pub(crate) const CREATES_PER_MINUTE: i64 = 30;
pub(crate) const MAX_PENDING: i64 = 20;
pub(crate) const MAX_PER_MESSAGE: usize = 10;
pub(crate) const MAX_DIMENSION: i32 = 32_768;
pub(crate) const MAX_DURATION_MS: i32 = 24 * 60 * 60 * 1000;
const PURGE_INTERVAL: Duration = Duration::from_secs(60);
/// Deleted files stay readable to moderators for a day before R2 removal.
const PURGE_DELAY_HOURS: i32 = 24;
const DAY: i64 = 24 * 60 * 60;
const HOUR: i64 = 60 * 60;

pub(crate) mod multipart;
mod privacy;
pub(crate) mod voice;

pub(crate) use voice::{record_calls, spawn_transcriber, speech_audio};

type HmacSha256 = Hmac<Sha256>;

pub(crate) fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "uploads unavailable")
}
fn database_error(_: sqlx::Error) -> ApiError {
    unavailable()
}
fn invalid(message: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}
pub(crate) fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "file not found")
}

pub(crate) fn original_key(id: &str) -> String {
    format!("original/{id}")
}
pub(crate) fn preview_key(id: &str) -> String {
    format!("preview/{id}")
}

/// Types clients may render inline. Everything else is a download.
/// The CDN Worker keeps the same allowlist independently.
pub(crate) fn kind(content_type: &str) -> &'static str {
    match content_type {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => "image",
        "video/mp4" | "video/webm" | "video/quicktime" => "video",
        "audio/mpeg" | "audio/mp4" | "audio/x-m4a" | "audio/aac" | "audio/ogg" | "audio/wav"
        | "audio/x-wav" | "audio/webm" | "audio/flac" => "audio",
        _ => "file",
    }
}

/// Types the CDN opens in the browser rather than downloading: inline media
/// and PDFs. Their stored bytes are checked on completion.
pub(crate) fn opens_in_browser(content_type: &str) -> bool {
    kind(content_type) != "file" || content_type == "application/pdf"
}

/// Signature check of the stored bytes for types that open in the browser, so
/// a renamed HTML or SVG file can never be served as an image or a PDF.
pub(crate) fn sniff(content_type: &str, bytes: &[u8]) -> bool {
    let at = |offset: usize, magic: &[u8]| bytes.get(offset..offset + magic.len()) == Some(magic);
    let ftyp = at(4, b"ftyp");
    match content_type {
        "image/png" => at(0, b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => at(0, b"\xff\xd8\xff"),
        "image/gif" => at(0, b"GIF87a") || at(0, b"GIF89a"),
        "image/webp" => at(0, b"RIFF") && at(8, b"WEBP"),
        "image/avif" => {
            ftyp && [b"avif", b"avis", b"mif1", b"msf1"]
                .iter()
                .any(|b| at(8, *b))
        }
        "video/mp4" | "audio/mp4" | "audio/x-m4a" => ftyp,
        "video/quicktime" => {
            ftyp || [b"moov", b"mdat", b"wide", b"free"]
                .iter()
                .any(|b| at(4, *b))
        }
        "video/webm" | "audio/webm" => at(0, b"\x1a\x45\xdf\xa3"),
        "audio/mpeg" | "audio/aac" => {
            at(0, b"ID3") || (bytes.len() > 1 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
        }
        "audio/ogg" => at(0, b"OggS"),
        "audio/wav" | "audio/x-wav" => at(0, b"RIFF") && at(8, b"WAVE"),
        "audio/flac" => at(0, b"fLaC"),
        "application/pdf" => at(0, b"%PDF-"),
        _ => true,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}
fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
fn uri_encode(value: &str, encode_slash: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b'/' if !encode_slash => out.push('/'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// Who signs, where and when: the parts of an AWS Signature Version 4 that
/// do not depend on the request.
struct Signer<'a> {
    scheme_host: &'a str,
    access_key: &'a str,
    secret_key: &'a str,
    region: &'a str,
    now: DateTime<Utc>,
}

impl Signer<'_> {
    fn scope(&self) -> String {
        format!(
            "{}/{}/s3/aws4_request",
            self.now.format("%Y%m%d"),
            self.region
        )
    }

    fn stamp(&self) -> String {
        self.now.format("%Y%m%dT%H%M%SZ").to_string()
    }

    /// Signs one canonical request (S3 dialect, unsigned payload). Returns the
    /// encoded path and query, the signed header names and the signature.
    fn sign(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        headers: &[(String, String)],
    ) -> (String, String, String, String) {
        let host = self
            .scheme_host
            .split_once("://")
            .map_or(self.scheme_host, |(_, host)| host);
        let mut signed: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
            .chain([("host".to_owned(), host.to_owned())])
            .collect();
        signed.sort();
        let signed_names = signed
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(";");
        let mut encoded = query
            .iter()
            .map(|(name, value)| format!("{}={}", uri_encode(name, true), uri_encode(value, true)))
            .collect::<Vec<_>>();
        encoded.sort();
        let encoded = encoded.join("&");
        let canonical_headers: String = signed
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect();
        let path = uri_encode(path, false);
        let canonical = format!(
            "{method}\n{path}\n{encoded}\n{canonical_headers}\n{signed_names}\nUNSIGNED-PAYLOAD"
        );
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            self.stamp(),
            self.scope(),
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        let date = self.now.format("%Y%m%d").to_string();
        let key = [self.region.as_bytes(), b"s3", b"aws4_request"]
            .iter()
            .fold(
                hmac(
                    format!("AWS4{}", self.secret_key).as_bytes(),
                    date.as_bytes(),
                ),
                |key, part| hmac(&key, part),
            );
        let signature = hex(&hmac(&key, to_sign.as_bytes()));
        (path, encoded, signed_names, signature)
    }

    /// Query presigning: a URL anyone can use until it expires. `headers` are
    /// signed in addition to `host`, so the client must send them
    /// byte-for-byte; R2 rejects any other Content-Type or Content-Length.
    fn presign(
        &self,
        method: &str,
        path: &str,
        expires: u64,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
    ) -> String {
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let names = {
            let mut names: Vec<String> = headers
                .iter()
                .map(|(name, _)| name.to_ascii_lowercase())
                .chain(["host".to_owned()])
                .collect();
            names.sort();
            names.join(";")
        };
        let query: Vec<(String, String)> = query
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .chain([
                ("X-Amz-Algorithm".to_owned(), "AWS4-HMAC-SHA256".to_owned()),
                (
                    "X-Amz-Credential".to_owned(),
                    format!("{}/{}", self.access_key, self.scope()),
                ),
                ("X-Amz-Date".to_owned(), self.stamp()),
                ("X-Amz-Expires".to_owned(), expires.to_string()),
                ("X-Amz-SignedHeaders".to_owned(), names),
            ])
            .collect();
        let (path, query, _, signature) = self.sign(method, path, &query, &headers);
        format!(
            "{}{path}?{query}&X-Amz-Signature={signature}",
            self.scheme_host
        )
    }

    /// Header signing, for operations R2 does not accept as presigned URLs
    /// (such as the POSTs that start and finish multipart uploads). Returns
    /// the URL and every header to send, including `headers`.
    fn authorize(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
    ) -> (String, Vec<(String, String)>) {
        let mut headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .chain([
                (
                    "x-amz-content-sha256".to_owned(),
                    "UNSIGNED-PAYLOAD".to_owned(),
                ),
                ("x-amz-date".to_owned(), self.stamp()),
            ])
            .collect();
        let query: Vec<(String, String)> = query
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let (path, encoded, names, signature) = self.sign(method, path, &query, &headers);
        headers.push((
            "authorization".to_owned(),
            format!(
                "AWS4-HMAC-SHA256 Credential={}/{},SignedHeaders={names},Signature={signature}",
                self.access_key,
                self.scope()
            ),
        ));
        let url = if encoded.is_empty() {
            format!("{}{path}", self.scheme_host)
        } else {
            format!("{}{path}?{encoded}", self.scheme_host)
        };
        (url, headers)
    }
}

/// AWS Signature Version 4 query presigning (S3 dialect, unsigned payload).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn presign_v4(
    method: &str,
    scheme_host: &str,
    path: &str,
    access_key: &str,
    secret_key: &str,
    region: &str,
    now: DateTime<Utc>,
    expires: u64,
    headers: &[(&str, &str)],
) -> String {
    Signer {
        scheme_host,
        access_key,
        secret_key,
        region,
        now,
    }
    .presign(method, path, expires, &[], headers)
}

fn loopback_http(value: &str) -> bool {
    let rest = value.strip_prefix("http://").unwrap_or_default();
    let host = rest.split(['/', ':']).next().unwrap_or_default();
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

#[derive(Clone)]
pub(crate) struct R2 {
    endpoint: String,
    bucket: String,
    access_key: String,
    secret_key: String,
    http: reqwest::Client,
}

impl R2 {
    fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Self>, String> {
        let values = [
            "R2_ACCOUNT_ID",
            "R2_BUCKET",
            "R2_ACCESS_KEY_ID",
            "R2_SECRET_ACCESS_KEY",
        ]
        .map(|key| environment.get(key).filter(|v| !v.trim().is_empty()));
        match values {
            [None, None, None, None] => Ok(None),
            [Some(account), Some(bucket), Some(access_key), Some(secret_key)] => {
                if account.len() != 32 || !account.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("R2_ACCOUNT_ID must be a 32-character Cloudflare account ID".into());
                }
                if bucket.is_empty() || !bucket.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    return Err("invalid R2_BUCKET".into());
                }
                // Local development only: an S3-compatible fake on loopback.
                let endpoint = match environment.get("R2_ENDPOINT").filter(|v| !v.trim().is_empty()) {
                    None => format!("https://{account}.r2.cloudflarestorage.com"),
                    Some(endpoint) if loopback_http(&endpoint) => endpoint.trim_end_matches('/').to_owned(),
                    Some(_) => return Err("R2_ENDPOINT may only point at a loopback development server".into()),
                };
                Ok(Some(Self::new(
                    endpoint,
                    bucket,
                    access_key,
                    secret_key,
                )))
            }
            _ => Err("R2_ACCOUNT_ID, R2_BUCKET, R2_ACCESS_KEY_ID and R2_SECRET_ACCESS_KEY must be set together".into()),
        }
    }

    pub(crate) fn new(
        endpoint: String,
        bucket: String,
        access_key: String,
        secret_key: String,
    ) -> Self {
        Self {
            endpoint,
            bucket,
            access_key,
            secret_key,
            http: crate::http_client_builder()
                .timeout(Duration::from_secs(10))
                .build()
                .expect("static HTTP client configuration"),
        }
    }

    fn signer(&self) -> Signer<'_> {
        Signer {
            scheme_host: &self.endpoint,
            access_key: &self.access_key,
            secret_key: &self.secret_key,
            region: "auto",
            now: Utc::now(),
        }
    }

    fn presign(&self, method: &str, key: &str, expires: u64, headers: &[(&str, &str)]) -> String {
        self.signer().presign(
            method,
            &format!("/{}/{key}", self.bucket),
            expires,
            &[],
            headers,
        )
    }

    /// Stored size, or `None` when the object does not exist.
    async fn size(&self, key: &str) -> Result<Option<i64>, ApiError> {
        let response = self
            .http
            .head(self.presign("HEAD", key, 60, &[]))
            .send()
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            reqwest::StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => Ok(response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())),
            _ => Err(unavailable()),
        }
    }

    async fn head_bytes(&self, key: &str, length: u64) -> Result<Vec<u8>, ApiError> {
        let response = self
            .http
            .get(self.presign("GET", key, 60, &[]))
            .header("range", format!("bytes=0-{}", length - 1))
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !response.status().is_success() {
            return Err(unavailable());
        }
        let bytes = response.bytes().await.map_err(|_| unavailable())?;
        Ok(bytes
            .iter()
            .take(usize::try_from(length).unwrap_or(usize::MAX))
            .copied()
            .collect())
    }

    async fn delete(&self, key: &str) -> Result<(), ()> {
        let response = self
            .http
            .delete(self.presign("DELETE", key, 60, &[]))
            .send()
            .await
            .map_err(|_| ())?;
        (response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND)
            .then_some(())
            .ok_or(())
    }
}

/// Delivery URLs for the CDN Worker. Expiry snaps to UTC day boundaries, so a
/// URL stays identical (and browser-cacheable) for a day and lives 24–48 hours.
#[derive(Clone)]
pub(crate) struct CdnSigner {
    origin: String,
    hmac_template: HmacSha256,
}

impl CdnSigner {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Arc<Self>>, String> {
        match (
            environment.get("ASSET_CDN_ORIGIN"),
            environment.get("ASSET_CDN_SIGNING_SECRET"),
        ) {
            (None, None) => Ok(None),
            (Some(origin), Some(secret)) => {
                let origin = origin.trim().trim_end_matches('/').to_owned();
                let local = origin.starts_with("http://localhost")
                    || origin.starts_with("http://127.0.0.1");
                if !(origin.starts_with("https://") || local) || origin.contains('?') {
                    return Err("ASSET_CDN_ORIGIN must be an https origin".into());
                }
                if secret.len() < 32 {
                    return Err(
                        "ASSET_CDN_SIGNING_SECRET must contain at least 32 characters".into(),
                    );
                }
                Ok(Some(Arc::new(Self::new(origin, secret.into_bytes()))))
            }
            _ => Err("ASSET_CDN_ORIGIN and ASSET_CDN_SIGNING_SECRET must be set together".into()),
        }
    }

    pub(crate) fn new(origin: String, secret: Vec<u8>) -> Self {
        let hmac_template =
            HmacSha256::new_from_slice(&secret).expect("HMAC accepts any key length");
        Self {
            origin,
            hmac_template,
        }
    }

    /// Profile pictures and space icons: every signature issued the same day
    /// shares one URL, so caches keyed by URL keep working.
    pub(crate) fn url(&self, key: &str, now: i64) -> String {
        let expires = (now.div_euclid(DAY) + 2) * DAY;
        self.signed_url(key, expires)
    }

    /// Message files live one to two hours, on the hour, so a deleted or
    /// replaced file stops loading soon after: clients refresh links through
    /// `POST /api/assets/urls`, which no longer signs retired files.
    pub(crate) fn attachment_url(&self, key: &str, now: i64) -> String {
        let expires = (now.div_euclid(HOUR) + 2) * HOUR;
        self.signed_url(key, expires)
    }

    /// Short-lived access to an existing upload object for notification rendering.
    pub(crate) fn notification_url(&self, key: &str, now: i64) -> String {
        self.signed_url(key, now + 15 * 60)
    }

    fn signed_url(&self, key: &str, expires: i64) -> String {
        use std::io::Write as _;
        let mut exp_buf = [0u8; 24];
        let exp_len = {
            let mut cursor = std::io::Cursor::new(&mut exp_buf[..]);
            let _ = write!(cursor, "{expires}");
            cursor.position() as usize
        };
        let exp_str = std::str::from_utf8(&exp_buf[..exp_len]).expect("decimal ASCII");
        let mut mac = self.hmac_template.clone();
        mac.update(key.as_bytes());
        mac.update(b"\n");
        mac.update(exp_str.as_bytes());
        let digest = mac.finalize().into_bytes();
        let mut sig_buf = [0u8; 44];
        let sig_len = URL_SAFE_NO_PAD
            .encode_slice(digest.as_slice(), &mut sig_buf)
            .expect("32-byte HMAC fits in 44 base64 bytes");
        let sig_str = std::str::from_utf8(&sig_buf[..sig_len]).expect("base64 ASCII");
        // Public URLs need not expose the R2 prefix; signatures still bind the
        // stored object, so the Worker can also honor already-issued URLs.
        let mut out = String::with_capacity(self.origin.len() + key.len() + exp_len + sig_len + 16);
        out.push_str(&self.origin);
        out.push('/');
        if let Some(id) = key.strip_prefix("original/") {
            out.push_str("assets/");
            out.push_str(id);
        } else {
            out.push_str(key);
        }
        out.push_str("?exp=");
        out.push_str(exp_str);
        out.push_str("&sig=");
        out.push_str(sig_str);
        out
    }
}

/// Adds fresh delivery URLs to a message or `message.created` event. URLs are
/// never stored: every response and socket frame signs at the moment it leaves.
pub(crate) fn sign_attachments(mut payload: Value, signer: Option<&CdnSigner>) -> Value {
    let Some(signer) = signer else {
        return payload;
    };
    let now = Utc::now().timestamp();
    for pointer in attachment_pointers(&payload) {
        if let Some(attachments) = payload.pointer_mut(pointer).and_then(Value::as_array_mut) {
            for attachment in attachments.iter_mut().filter_map(Value::as_object_mut) {
                sign_one(attachment, signer, now);
            }
        }
    }
    payload
}

/// Where attachment lists live in a message or an event carrying one,
/// including a forward's embedded snapshot of its source message (whose
/// access the forward already authorizes).
fn attachment_pointers(payload: &Value) -> &'static [&'static str] {
    if payload["type"] == "message.attachments" {
        &["/attachments"]
    } else if payload.get("message").is_some() {
        &[
            "/message/content/attachments",
            "/message/forward/message/content/attachments",
            "/message/replyTo/attachments",
        ]
    } else {
        &[
            "/content/attachments",
            "/forward/message/content/attachments",
            "/replyTo/attachments",
        ]
    }
}

fn sign_one(attachment: &mut Map<String, Value>, signer: &CdnSigner, now: i64) {
    let Some(id) = attachment
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    if attachment.get("unavailable") == Some(&Value::Bool(true)) {
        return;
    }
    attachment.insert(
        "url".into(),
        json!(signer.attachment_url(&original_key(&id), now)),
    );
    if attachment.get("preview").is_some_and(Value::is_object) {
        attachment.insert(
            "previewUrl".into(),
            json!(signer.attachment_url(&preview_key(&id), now)),
        );
    }
}

/// Client compression settings, served with usage so operators can tune them
/// with configuration alone. Clients apply them before upload; the server only
/// verifies what was stored, and quota makes skipping them the uploader's cost.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Compression {
    /// Photo format: `avif`, or `webp` (also every client's fallback when it
    /// cannot encode AVIF).
    pub image_format: &'static str,
    /// AVIF photo quality (libavif scale), 1–100.
    pub avif_quality: u8,
    /// WebP (or JPEG fallback) photo quality, 1–100. 100 disables lossy
    /// re-encoding in either format.
    pub image_quality: u8,
    /// Longest still edge in pixels; 0 keeps the original size.
    pub image_max_edge: u32,
    /// Stills with at most this many distinct colours (screenshots, UI) are
    /// stored losslessly as an indexed PNG instead. 0 disables, max 256.
    pub palette_colors: u16,
    pub preview_edge: u32,
    /// Videos whose short edge exceeds this ("1440p") are scaled down; 0
    /// disables transcoding.
    pub video_max_height: u32,
    /// Video target at 1080p30, scaled by pixel count and frame rate.
    pub video_bitrate_kbps: u32,
    /// A re-encode never exceeds this percentage of a non-H.264 source's own
    /// bitrate (H.264 sources: 100%); 0 removes the cap.
    pub video_source_bitrate_percent: u16,
    /// Above 30 fps the target grows with the frame rate, up to this
    /// percentage; 100 turns it off.
    pub video_high_fps_boost_percent: u16,
    pub audio_bitrate_kbps: u32,
}

impl Default for Compression {
    fn default() -> Self {
        Self {
            image_format: "avif",
            avif_quality: 85,
            image_quality: 92,
            image_max_edge: 4096,
            palette_colors: 256,
            preview_edge: 640,
            video_max_height: 1440,
            video_bitrate_kbps: 8000,
            video_source_bitrate_percent: 200,
            video_high_fps_boost_percent: 150,
            audio_bitrate_kbps: 128,
        }
    }
}

fn setting<T: std::str::FromStr + PartialOrd>(
    environment: &RuntimeEnvironment,
    name: &str,
    default: T,
    range: std::ops::RangeInclusive<T>,
) -> Result<T, String> {
    match environment.get(name).filter(|v| !v.trim().is_empty()) {
        None => Ok(default),
        Some(value) => value
            .trim()
            .parse::<T>()
            .ok()
            .filter(|v| range.contains(v))
            .ok_or_else(|| format!("{name} is out of range")),
    }
}

impl Compression {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Self, String> {
        let d = Self::default();
        let image_format = match environment
            .get("ASSET_IMAGE_FORMAT")
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .as_deref()
        {
            None => d.image_format,
            Some("avif") => "avif",
            Some("webp") => "webp",
            Some(_) => return Err("ASSET_IMAGE_FORMAT must be avif or webp".into()),
        };
        Ok(Self {
            image_format,
            avif_quality: setting(environment, "ASSET_AVIF_QUALITY", d.avif_quality, 1..=100)?,
            image_quality: setting(environment, "ASSET_IMAGE_QUALITY", d.image_quality, 1..=100)?,
            image_max_edge: setting(
                environment,
                "ASSET_IMAGE_MAX_EDGE",
                d.image_max_edge,
                0..=32_768,
            )?,
            palette_colors: setting(
                environment,
                "ASSET_PALETTE_COLORS",
                d.palette_colors,
                0..=256,
            )?,
            preview_edge: setting(environment, "ASSET_PREVIEW_EDGE", d.preview_edge, 64..=2048)?,
            video_max_height: setting(
                environment,
                "ASSET_VIDEO_MAX_HEIGHT",
                d.video_max_height,
                0..=4320,
            )?,
            video_bitrate_kbps: setting(
                environment,
                "ASSET_VIDEO_BITRATE_KBPS",
                d.video_bitrate_kbps,
                250..=50_000,
            )?,
            video_source_bitrate_percent: setting(
                environment,
                "ASSET_VIDEO_SOURCE_BITRATE_PERCENT",
                d.video_source_bitrate_percent,
                0..=1000,
            )?,
            video_high_fps_boost_percent: setting(
                environment,
                "ASSET_VIDEO_HIGH_FPS_BOOST_PERCENT",
                d.video_high_fps_boost_percent,
                100..=400,
            )?,
            audio_bitrate_kbps: setting(
                environment,
                "ASSET_AUDIO_BITRATE_KBPS",
                d.audio_bitrate_kbps,
                32..=320,
            )?,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Assets {
    pool: PgPool,
    r2: R2,
    quota_bytes: i64,
    compression: Compression,
    /// Voice messages get a transcript (an AI provider is configured).
    transcribe: bool,
    /// Wakes the transcriber when a voice upload queues a transcript.
    transcripts: Arc<tokio::sync::Notify>,
}

impl Assets {
    pub(crate) fn from_env(
        pool: Option<&PgPool>,
        environment: &RuntimeEnvironment,
    ) -> Result<Option<Self>, String> {
        let Some(r2) = R2::from_env(environment)? else {
            return Ok(None);
        };
        let pool = pool.ok_or("uploads require DATABASE_URL")?.clone();
        let quota_bytes = match environment.get("ASSET_QUOTA_BYTES") {
            None => DEFAULT_QUOTA_BYTES,
            Some(value) => value
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|v| *v > 0)
                .ok_or("ASSET_QUOTA_BYTES must be a positive integer")?,
        };
        let mut assets = Self::new(pool, r2, quota_bytes);
        assets.compression = Compression::from_env(environment)?;
        Ok(Some(assets))
    }

    /// Voice messages are transcribed once an AI provider is configured.
    pub(crate) fn enable_transcripts(&mut self, enabled: bool) {
        self.transcribe = enabled;
    }

    pub(crate) fn new(pool: PgPool, r2: R2, quota_bytes: i64) -> Self {
        Self {
            pool,
            r2,
            quota_bytes,
            compression: Compression::default(),
            transcribe: false,
            transcripts: Arc::default(),
        }
    }

    pub(crate) fn quota_bytes(&self) -> i64 {
        self.quota_bytes
    }

    /// Downloads a stored R2 object up to `max_bytes` for background workers
    /// (such as search indexing and multimodal embeddings).
    pub(crate) async fn download_object(&self, key: &str, max_bytes: usize) -> Result<Vec<u8>, ()> {
        let mut response = self
            .r2
            .http
            .get(self.r2.presign("GET", key, 180, &[]))
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|_| ())?;
        if !response.status().is_success() {
            return Err(());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
            if bytes.len().saturating_add(chunk.len()) > max_bytes {
                return Err(());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// Streams an object directly to a local file so large media (e.g. videos
    /// for ffmpeg keyframe/audio extraction) stay out of worker RAM.
    pub(crate) async fn download_object_to_file(
        &self,
        key: &str,
        dest: &std::path::Path,
        max_bytes: u64,
    ) -> Result<u64, ()> {
        use tokio::io::AsyncWriteExt;

        let mut response = self
            .r2
            .http
            .get(self.r2.presign("GET", key, 300, &[]))
            .timeout(Duration::from_secs(180))
            .send()
            .await
            .map_err(|_| ())?;
        if !response.status().is_success() {
            return Err(());
        }
        if let Some(len) = response.content_length()
            && len > max_bytes
        {
            return Err(());
        }
        let mut file = tokio::fs::File::create(dest).await.map_err(|_| ())?;
        let mut written: u64 = 0;
        while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
            written = written.saturating_add(chunk.len() as u64);
            if written > max_bytes {
                let _ = tokio::fs::remove_file(dest).await;
                return Err(());
            }
            file.write_all(&chunk).await.map_err(|_| ())?;
        }
        file.flush().await.map_err(|_| ())?;
        Ok(written)
    }

    pub(crate) fn compression(&self) -> Compression {
        self.compression.clone()
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/assets", post(create))
        .route("/api/assets/usage", get(usage))
        .route("/api/assets/urls", post(urls))
        .route("/api/assets/{asset}/parts", post(parts))
        .route("/api/assets/{asset}/complete", post(complete))
        .route("/api/assets/{asset}/cancel", post(cancel))
}

fn enabled(state: &AppState) -> Result<&Assets, ApiError> {
    state.assets.as_ref().ok_or_else(unavailable)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewInput {
    content_type: String,
    byte_size: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateInput {
    /// `attachment` (default), `avatar`, `spaceIcon` or `emoji`.
    purpose: Option<String>,
    channel_id: Option<String>,
    space_id: Option<String>,
    filename: String,
    content_type: String,
    byte_size: i64,
    source_byte_size: Option<i64>,
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i32>,
    preview: Option<PreviewInput>,
    /// The client can upload in parts (`POST /api/assets/{id}/parts`).
    #[serde(default)]
    multipart: bool,
    /// A voice message recorded in the composer: stored as AAC and transcribed.
    #[serde(default)]
    voice: bool,
    /// Base64 peak levels (0-255) across a voice message, drawn by clients.
    waveform: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartsInput {
    parts: Vec<i64>,
}

fn filename(value: &str) -> Result<String, ApiError> {
    let name = value.rsplit(['/', '\\']).next().unwrap_or_default();
    if name.chars().any(char::is_control) {
        return Err(invalid("invalid file name"));
    }
    // Names come from the sender's file system, so invisible and
    // text-direction characters (which could disguise "fdp.exe" as "exe.pdf")
    // are dropped rather than failing the upload.
    let name = crate::names::without_hidden(name);
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.chars().count() > 255 {
        return Err(invalid("invalid file name"));
    }
    Ok(name.to_owned())
}

fn content_type(value: &str) -> Result<String, ApiError> {
    let value = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if value.is_empty() {
        return Ok("application/octet-stream".into());
    }
    let token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    match value.split_once('/') {
        Some((top, sub)) if value.len() <= 127 && token(top) && token(sub) => Ok(value),
        _ => Err(invalid("invalid content type")),
    }
}

/// RFC 6266 download name. R2 stores it, and the Worker only overrides it with
/// `inline` for allowlisted media types.
fn disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|c| match c {
            ' '..='~' if c != '"' && c != '\\' => c,
            _ => '_',
        })
        .collect();
    format!(
        "attachment; filename=\"{fallback}\"; filename*=UTF-8''{}",
        uri_encode(name, true)
    )
}

fn optional_range(value: Option<i32>, max: i32, min: i32) -> Result<Option<i32>, ApiError> {
    match value {
        Some(v) if !(min..=max).contains(&v) => Err(invalid("invalid media dimensions")),
        v => Ok(v),
    }
}

fn upload(url: String, headers: &[(&str, &str)]) -> Value {
    let headers: Map<String, Value> = headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), json!(value)))
        .collect();
    json!({"method":"PUT","url":url,"headers":headers})
}

#[derive(sqlx::FromRow)]
struct Row {
    external_id: String,
    purpose: String,
    space_id: Option<i64>,
    kind: String,
    content_type: String,
    filename: String,
    byte_size: i64,
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i32>,
    preview_content_type: Option<String>,
    preview_byte_size: Option<i64>,
    uploaded_at: Option<DateTime<Utc>>,
    multipart_upload_id: Option<String>,
    part_bytes: Option<i64>,
    voice: bool,
    waveform: Option<Vec<u8>>,
    transcript_status: Option<String>,
    transcript: Option<String>,
}
/// Kept past the usual 24 hours: files in a synced draft or a scheduled message.
const DRAFTED: &str = "(EXISTS(SELECT 1 FROM public.message_drafts d WHERE d.user_id=owner_id AND external_id=ANY(d.attachment_ids))
    OR EXISTS(SELECT 1 FROM public.scheduled_messages sm WHERE sm.user_id=owner_id AND (sm.status IN ('pending','failed') OR (sm.status='canceled' AND sm.updated_at>now()-interval '24 hours')) AND external_id=ANY(sm.attachment_ids)))";
const COLUMNS: &str = "external_id,purpose,space_id,kind,content_type,filename,byte_size,width,height,duration_ms,preview_content_type,preview_byte_size,uploaded_at,multipart_upload_id,part_bytes,voice,waveform,transcript_status,transcript";

/// The attachment shape embedded in message content (without URLs).
fn describe(row: &Row) -> Value {
    let mut value = json!({
        "id": row.external_id,
        "kind": row.kind,
        "contentType": row.content_type,
        "name": row.filename,
        "size": row.byte_size,
    });
    for (name, v) in [
        ("width", row.width),
        ("height", row.height),
        ("durationMs", row.duration_ms),
    ] {
        if let Some(v) = v {
            value[name] = json!(v);
        }
    }
    if row.preview_content_type.is_some() {
        value["preview"] = json!({});
    }
    if row.voice {
        value["voice"] = json!(true);
        if let Some(waveform) = &row.waveform {
            value["waveform"] = json!(base64::engine::general_purpose::STANDARD.encode(waveform));
        }
        if let Some(transcript) =
            voice::transcript(row.transcript_status.as_deref(), row.transcript.as_deref())
        {
            value["transcript"] = transcript;
        }
    }
    value
}

async fn stored_bytes(
    connection: &mut sqlx::PgConnection,
    user: i64,
) -> Result<(i64, i64, i64), ApiError> {
    sqlx::query_as(
        // Pictures are kept after replacement and stay out of the file quota.
        "SELECT COALESCE(sum(byte_size + COALESCE(preview_byte_size,0)) FILTER (WHERE purged_at IS NULL AND purpose='attachment'),0)::bigint,
                count(*) FILTER (WHERE created_at > now() - interval '1 minute'),
                count(*) FILTER (WHERE uploaded_at IS NULL AND deleted_at IS NULL)
         FROM public.assets WHERE owner_id=$1",
    )
    .bind(user)
    .fetch_one(connection)
    .await
    .map_err(database_error)
}

async fn create(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<CreateInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let assets = enabled(&state)?;
    let purpose = Purpose::parse(input.purpose.as_deref())?;
    let name = filename(&input.filename)?;
    let content_type = content_type(&input.content_type)?;
    let kind = kind(&content_type);
    if input.byte_size < 1 || input.source_byte_size.is_some_and(|v| v < 1) {
        return Err(invalid("invalid file size"));
    }
    // Anything larger than one part goes up in parts when the client can.
    let multipart =
        input.multipart && !purpose.is_picture() && input.byte_size > multipart::PART_BYTES;
    if !multipart && input.byte_size > multipart::MAX_SINGLE_BYTES {
        return Err(
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "files can be up to 5 GiB")
                .with_code("file_too_large"),
        );
    }
    if ["image/", "video/", "audio/"]
        .iter()
        .any(|prefix| content_type.starts_with(prefix))
        && input.byte_size > MAX_CLEANED_BYTES
    {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "photos, videos and audio can be up to 5 GiB",
        )
        .with_code("media_too_large"));
    }
    let width = optional_range(input.width, MAX_DIMENSION, 1)?;
    let height = optional_range(input.height, MAX_DIMENSION, 1)?;
    let duration = optional_range(input.duration_ms, MAX_DURATION_MS, 0)?;
    let waveform = voice::check_upload(
        input.voice,
        input.waveform.as_deref(),
        purpose,
        kind,
        duration,
        input.preview.is_some(),
    )?;
    let preview = match &input.preview {
        None => None,
        Some(preview) => {
            let preview_type = content_type_for_preview(&preview.content_type)?;
            if purpose.is_picture()
                || !matches!(kind, "image" | "video")
                || !(1..=PREVIEW_MAX_BYTES).contains(&preview.byte_size)
            {
                return Err(invalid("invalid preview"));
            }
            Some((preview_type, preview.byte_size))
        }
    };
    let total = input.byte_size + preview.as_ref().map_or(0, |(_, size)| *size);
    let (channel, space) = match purpose {
        Purpose::Attachment => {
            if input.space_id.is_some() {
                return Err(invalid("invalid upload target"));
            }
            let channel = input
                .channel_id
                .as_deref()
                .ok_or_else(|| invalid("invalid upload target"))?;
            let access = crate::spaces::channel_participation(
                &assets.pool,
                channel,
                Some(principal.user.id),
            )
            .await?;
            if access.space_id.is_some() {
                let bits: Option<i64> =
                    sqlx::query_scalar("SELECT NULLIF(public.channel_permissions($1, $2), 0)")
                        .bind(access.id)
                        .bind(principal.user.id)
                        .fetch_one(&assets.pool)
                        .await
                        .map_err(database_error)?;
                crate::spaces::permissions::require(
                    bits,
                    crate::spaces::permissions::SEND_MESSAGES,
                )?;
                crate::spaces::permissions::require(
                    bits,
                    crate::spaces::permissions::ATTACH_FILES,
                )?;
            } else {
                let mut connection = assets.pool.acquire().await.map_err(database_error)?;
                crate::direct::authorize_interaction(&mut connection, access.id, principal.user.id)
                    .await?;
            }
            (Some(access.id), None)
        }
        Purpose::Avatar | Purpose::SpaceIcon | Purpose::Emoji => {
            if input.channel_id.is_some()
                || input.duration_ms.is_some()
                || input.source_byte_size.is_some()
                || (purpose == Purpose::Avatar) != input.space_id.is_none()
            {
                return Err(invalid("invalid upload target"));
            }
            pictures::check_reservation(purpose, &content_type, input.byte_size, width, height)?;
            let space = match &input.space_id {
                None => None,
                Some(space) if purpose == Purpose::Emoji => Some(
                    crate::emojis::creatable_space(&assets.pool, space, principal.user.id).await?,
                ),
                Some(space) => Some(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo AND public.space_permissions(id,$2)&$3<>0",
                    )
                    .bind(space)
                    .bind(principal.user.id)
                    .bind(crate::spaces::permissions::MANAGE_SPACE)
                    .fetch_optional(&assets.pool)
                    .await
                    .map_err(database_error)?
                    .ok_or_else(crate::spaces::not_found)?,
                ),
            };
            (None, space)
        }
    };

    let id = random_id(if purpose.is_picture() {
        pictures::ID_LENGTH
    } else {
        16
    });
    let mut tx = assets.pool.begin().await.map_err(database_error)?;
    // Serialize one person's reservations so parallel uploads cannot overshoot.
    sqlx::query("SELECT 1 FROM public.users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE")
        .bind(principal.user.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(not_found)?;
    let (used, recent, pending) = stored_bytes(&mut tx, principal.user.id).await?;
    if recent >= CREATES_PER_MINUTE || pending >= MAX_PENDING {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "uploading too quickly; try again shortly",
        ));
    }
    if purpose.is_picture() {
        // Emoji are counted apart from profile pictures and space icons, so
        // uploading a set of emoji never blocks changing a picture.
        let today: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM public.assets WHERE owner_id=$1 AND purpose<>'attachment'
               AND (purpose='emoji') = ($2='emoji') AND created_at > now() - interval '1 day'",
        )
        .bind(principal.user.id)
        .bind(purpose.column())
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        let limit = if purpose == Purpose::Emoji {
            crate::emojis::PER_DAY
        } else {
            pictures::PER_DAY
        };
        if today >= limit {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many picture changes today; try again tomorrow",
            )
            .with_code("picture_rate_limited"));
        }
    } else if used + total > assets.quota_bytes {
        return Err(
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "storage limit reached")
                .with_code("storage_full"),
        );
    }
    sqlx::query(
        "INSERT INTO public.assets (external_id,owner_id,purpose,channel_id,space_id,kind,content_type,filename,byte_size,source_byte_size,width,height,duration_ms,preview_content_type,preview_byte_size,voice,waveform)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)",
    )
    .bind(&id)
    .bind(principal.user.id)
    .bind(purpose.column())
    .bind(channel)
    .bind(space)
    .bind(kind)
    .bind(&content_type)
    .bind(&name)
    .bind(input.byte_size)
    .bind(input.source_byte_size)
    .bind(width)
    .bind(height)
    .bind(duration)
    .bind(preview.as_ref().map(|(t, _)| t.as_str()))
    .bind(preview.as_ref().map(|(_, size)| *size))
    .bind(input.voice)
    .bind(waveform)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;

    let length = input.byte_size.to_string();
    let disposition = disposition(&name);
    let headers = [
        ("content-type", content_type.as_str()),
        ("content-length", length.as_str()),
        ("content-disposition", disposition.as_str()),
    ];
    let mut body = json!({"id": id, "kind": kind});
    if multipart {
        // The staged object only ever exists as the assembly of these parts:
        // no single PUT URL is issued for it, so it can't change afterwards.
        let started = assets
            .r2
            .start_multipart(&privacy::staged(&original_key(&id)), &[])
            .await;
        let part_bytes = multipart::part_bytes(input.byte_size);
        let stored = match &started {
            Ok(upload_id) => sqlx::query(
                "UPDATE public.assets SET multipart_upload_id=$2, part_bytes=$3, upload_active_at=now() WHERE external_id=$1",
            )
            .bind(&id)
            .bind(upload_id)
            .bind(part_bytes)
            .execute(&assets.pool)
            .await
            .map_err(database_error)
            .map(drop),
            Err(_) => Err(unavailable()),
        };
        if let Err(error) = stored {
            // Release the reservation; the purge loop aborts any started upload.
            let _ = sqlx::query("UPDATE public.assets SET deleted_at=now() WHERE external_id=$1")
                .bind(&id)
                .execute(&assets.pool)
                .await;
            if let Ok(upload_id) = &started {
                let _ = assets
                    .r2
                    .abort_multipart(&privacy::staged(&original_key(&id)), upload_id)
                    .await;
            }
            return Err(error);
        }
        body["multipart"] = json!({
            "partBytes": part_bytes,
            "partCount": multipart::part_count(input.byte_size, part_bytes),
        });
    } else {
        body["upload"] = upload(
            assets.r2.presign(
                "PUT",
                &privacy::staged(&original_key(&id)),
                UPLOAD_URL_SECONDS,
                &headers,
            ),
            &headers[..1],
        );
        // Browsers set Content-Length themselves; clients send only the listed headers.
        body["upload"]["headers"]["content-disposition"] = json!(disposition);
    }
    if !purpose.is_picture() {
        body["storage"] = json!({"used": used + total, "limit": assets.quota_bytes});
    }
    if let Some((preview_type, preview_size)) = &preview {
        let length = preview_size.to_string();
        let headers = [
            ("content-type", preview_type.as_str()),
            ("content-length", length.as_str()),
        ];
        body["previewUpload"] = upload(
            assets.r2.presign(
                "PUT",
                &privacy::staged(&preview_key(&id)),
                UPLOAD_URL_SECONDS,
                &headers,
            ),
            &headers[..1],
        );
    }
    Ok((StatusCode::CREATED, Json(body)))
}

fn content_type_for_preview(value: &str) -> Result<String, ApiError> {
    let value = content_type(value)?;
    if matches!(value.as_str(), "image/webp" | "image/jpeg" | "image/png") {
        Ok(value)
    } else {
        Err(invalid("invalid preview"))
    }
}

/// Presigned `PUT`s for some of a multipart upload's parts, valid for
/// `UPLOAD_URL_SECONDS`. Clients ask as they go, so a slow upload never holds
/// an expired URL and each request shows the upload is still alive.
async fn parts(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(asset): Path<String>,
    Json(input): Json<PartsInput>,
) -> Result<Json<Value>, ApiError> {
    let assets = enabled(&state)?;
    let (upload_id, byte_size, part_bytes): (String, i64, i64) = sqlx::query_as(
        "UPDATE public.assets SET upload_active_at=now()
         WHERE external_id=$1 AND owner_id=$2 AND deleted_at IS NULL AND uploaded_at IS NULL
           AND multipart_upload_id IS NOT NULL
         RETURNING multipart_upload_id, byte_size, part_bytes",
    )
    .bind(&asset)
    .bind(principal.user.id)
    .fetch_optional(&assets.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    let count = multipart::part_count(byte_size, part_bytes);
    let mut numbers = input.parts;
    numbers.sort_unstable();
    numbers.dedup();
    if numbers.is_empty()
        || numbers.len() > MAX_PART_URLS
        || numbers.iter().any(|n| !(1..=count).contains(n))
    {
        return Err(invalid("invalid part numbers"));
    }
    let key = privacy::staged(&original_key(&asset));
    let urls: Vec<Value> = numbers
        .into_iter()
        .map(|number| {
            let expected_bytes = if number == count {
                byte_size - (count - 1) * part_bytes
            } else {
                part_bytes
            };
            json!({
                "number": number,
                "method": "PUT",
                "url": assets.r2.part_url(&key, &upload_id, number, expected_bytes, UPLOAD_URL_SECONDS),
                "headers": {},
            })
        })
        .collect();
    Ok(Json(json!({ "parts": urls })))
}

#[derive(Default, Deserialize)]
struct CompletionOptions {
    #[serde(default)]
    draft: bool,
}

async fn complete(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(asset): Path<String>,
    Query(options): Query<CompletionOptions>,
) -> Result<Json<Value>, ApiError> {
    // Keep HTTP responses inside proxy/client deadlines. Dropping a JoinHandle
    // detaches the bounded job; a 409 polls its durable uploaded_at result.
    // A restart leaves staging intact so the next request can safely retry.
    let job = tokio::spawn(complete_inner(
        State(state),
        Extension(principal),
        Path(asset),
        options,
    ));
    match tokio::time::timeout(Duration::from_secs(10), job).await {
        Ok(result) => result.map_err(|_| unavailable())?,
        Err(_) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "upload processing; try again shortly",
        )),
    }
}

async fn complete_inner(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(asset): Path<String>,
    options: CompletionOptions,
) -> Result<Json<Value>, ApiError> {
    let assets = enabled(&state)?;
    let initial: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets WHERE external_id=$1 AND owner_id=$2 AND deleted_at IS NULL"
    )))
    .bind(&asset)
    .bind(principal.user.id)
    .fetch_optional(&assets.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    let purpose = Purpose::from_column(&initial.purpose);
    if initial.uploaded_at.is_some() {
        return completed(&state, assets, &initial, principal.user.id).await;
    }
    let _asset_lock = privacy::AssetLock::try_acquire(&asset).ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "upload processing; try again shortly")
    })?;
    // Separate fast lane (small files, avatars, emoji, voice notes, R2 copies)
    // from heavy media remuxes so a 5 GiB video never head-of-line blocks others.
    let lane = if initial.byte_size <= privacy::FAST_LIMIT_BYTES {
        &privacy::FAST_JOBS
    } else {
        &privacy::HEAVY_JOBS
    };
    let _job = tokio::time::timeout(Duration::from_secs(5), lane.acquire())
        .await
        .map_err(|_| ApiError::new(StatusCode::CONFLICT, "upload processing; try again shortly"))?
        .map_err(|_| unavailable())?;
    // Re-read after acquiring the per-asset lock in case an earlier caller just finished.
    let initial: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets WHERE external_id=$1 AND owner_id=$2 AND deleted_at IS NULL"
    )))
    .bind(&asset)
    .bind(principal.user.id)
    .fetch_optional(&assets.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    if initial.uploaded_at.is_some() {
        return completed(&state, assets, &initial, principal.user.id).await;
    }
    if let (Some(upload_id), Some(part_bytes)) = (&initial.multipart_upload_id, initial.part_bytes)
    {
        let staged = privacy::staged(&original_key(&asset));
        // A retry after assembly finds the object already there.
        if assets.r2.size(&staged).await?.is_none() {
            let listed = assets.r2.list_parts(&staged, upload_id).await?;
            match multipart::assemble(listed, initial.byte_size, part_bytes) {
                Ok(parts) => {
                    assets
                        .r2
                        .complete_multipart(&staged, upload_id, &parts)
                        .await?;
                }
                Err(multipart::Incomplete::Missing) => {
                    return Err(ApiError::new(StatusCode::CONFLICT, "upload not finished")
                        .with_code("upload_incomplete"));
                }
                Err(multipart::Incomplete::Mismatched) => {
                    return reject(assets, &asset, purpose).await;
                }
            }
        }
    }
    let mut checks = vec![(
        original_key(&asset),
        initial.byte_size,
        initial.content_type.clone(),
    )];
    if let (Some(t), Some(size)) = (&initial.preview_content_type, initial.preview_byte_size) {
        checks.push((preview_key(&asset), size, t.clone()));
    }
    for (key, expected, content_type) in &checks {
        let staged = privacy::staged(key);
        match assets.r2.size(&staged).await? {
            None => {
                return Err(ApiError::new(StatusCode::CONFLICT, "upload not finished"));
            }
            Some(size) if size != *expected => {
                return reject(assets, &asset, purpose).await;
            }
            Some(_) => {}
        }
        if purpose.is_picture() {
            // Pictures also prove their real pixel size from the stored bytes.
            let head = assets.r2.head_bytes(&staged, pictures::HEAD_BYTES).await?;
            if !sniff(content_type, &head)
                || !pictures::accepts(purpose, content_type, &head, *expected)
            {
                return reject(assets, &asset, purpose).await;
            }
        } else if opens_in_browser(content_type)
            && !sniff(content_type, &assets.r2.head_bytes(&staged, 64).await?)
        {
            return reject(assets, &asset, purpose).await;
        }
    }
    let reserved = initial.byte_size + initial.preview_byte_size.unwrap_or(0);
    let mut published_byte_size = initial.byte_size;
    let mut published_preview_byte_size = initial.preview_byte_size;
    for (index, (key, expected, content_type)) in checks.iter().enumerate() {
        let head_limit = if purpose.is_picture() {
            pictures::HEAD_BYTES as usize
        } else {
            0
        };
        let (size, published_head) = match privacy::publish(
            &assets.r2,
            privacy::Publish {
                key,
                expected: *expected,
                content_type,
                name: (index == 0).then_some(if initial.voice {
                    voice::NAME
                } else {
                    initial.filename.as_str()
                }),
                // Only the assembled original is beyond the client's reach.
                assembled: index == 0 && initial.multipart_upload_id.is_some(),
                voice: initial.voice,
                head_limit,
            },
        )
        .await
        {
            Ok(published) => published,
            Err(error) if error.status == StatusCode::UNPROCESSABLE_ENTITY => {
                sqlx::query(
                    "UPDATE public.assets SET deleted_at=now() WHERE external_id=$1 AND deleted_at IS NULL AND uploaded_at IS NULL",
                )
                .bind(&asset)
                .execute(&assets.pool)
                .await
                .map_err(database_error)?;
                return Err(if purpose.is_picture() {
                    pictures::rejected()
                } else {
                    error
                });
            }
            Err(error) => return Err(error),
        };
        if index > 0 && size > PREVIEW_MAX_BYTES {
            return reject(assets, &asset, purpose).await;
        }
        if purpose.is_picture() {
            // Reuse the cleaned bytes that publish_in_dir just uploaded, falling
            // back to R2 only for the direct-copy path (which does not read them).
            let head = match published_head {
                Some(bytes) => bytes,
                None => assets.r2.head_bytes(key, pictures::HEAD_BYTES).await?,
            };
            if !pictures::accepts(purpose, content_type, &head, size) {
                return reject(assets, &asset, purpose).await;
            }
        }
        if index == 0 {
            published_byte_size = size;
        } else {
            published_preview_byte_size = Some(size);
        }
    }
    // Acquire the DB transaction only after R2 I/O and media cleaning finish.
    let mut tx = assets.pool.begin().await.map_err(database_error)?;
    let Some(mut row): Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets WHERE external_id=$1 AND owner_id=$2 AND deleted_at IS NULL FOR UPDATE"
    )))
    .bind(&asset)
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    else {
        // Cancelled or deleted while publishing. Drop tx and clean up best-effort now;
        // purge/PurgeSweep covers any missed keys.
        drop(tx);
        for (key, _, _) in &checks {
            let _ = assets.r2.delete(key).await;
            let _ = assets.r2.delete(&privacy::staged(key)).await;
        }
        return Err(not_found());
    };
    if row.uploaded_at.is_some() {
        tx.commit().await.map_err(database_error)?;
        return completed(&state, assets, &row, principal.user.id).await;
    }
    row.byte_size = published_byte_size;
    row.preview_byte_size = published_preview_byte_size;
    // Remuxing may grow a container slightly. Account for the actual stored
    // size under the same user lock as reservations, without a quota race.
    if !purpose.is_picture() {
        sqlx::query("SELECT 1 FROM public.users WHERE id=$1 FOR UPDATE")
            .bind(principal.user.id)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        let (used, _, _) = stored_bytes(&mut tx, principal.user.id).await?;
        if used - reserved + row.byte_size + row.preview_byte_size.unwrap_or(0) > assets.quota_bytes
        {
            tx.rollback().await.map_err(database_error)?;
            let _ = reject(assets, &asset, purpose).await;
            return Err(
                ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "storage limit reached")
                    .with_code("storage_full"),
            );
        }
    }
    if row.voice {
        voice::published(&mut tx, &asset, assets.transcribe, &mut row).await?;
    }
    let first = sqlx::query(
        "UPDATE public.assets SET byte_size=$2,preview_byte_size=$3,uploaded_at=now()
         WHERE external_id=$1 AND deleted_at IS NULL AND uploaded_at IS NULL",
    )
    .bind(&asset)
    .bind(row.byte_size)
    .bind(row.preview_byte_size)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?
    .rows_affected()
        == 1;
    // Only the first completion applies a picture, and only when no picture
    // chosen after it has completed, so neither a late retry nor a slower
    // earlier upload can undo a newer change.
    // New profile editors upload only when Save is pressed, then commit the
    // verified asset together with names through /account/profile. Legacy
    // clients keep their immediate-apply behavior.
    // Emoji apply when they are named (`POST /api/spaces/{space}/emojis`).
    let applied = if first
        && purpose.is_picture()
        && purpose != Purpose::Emoji
        && !(options.draft && purpose == Purpose::Avatar)
    {
        Some(
            pictures::apply(&mut tx, purpose, &asset, principal.user.id, row.space_id)
                .await
                .map_err(database_error)?,
        )
    } else {
        None
    };
    if applied == Some(pictures::Outcome::Gone) {
        // The space was deleted or changed hands while this was uploading.
        sqlx::query("UPDATE public.assets SET deleted_at=now() WHERE external_id=$1")
            .bind(&asset)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        tx.commit().await.map_err(database_error)?;
        return Err(crate::spaces::not_found());
    }
    tx.commit().await.map_err(database_error)?;
    if row.transcript_status.as_deref() == Some("pending") {
        assets.transcripts.notify_one();
    }
    for (key, _, _) in &checks {
        // The sweep repeats this after the signed PUT expires, including when
        // a late PUT recreates a source after this best-effort immediate erase.
        let _ = assets.r2.delete(&privacy::staged(key)).await;
    }
    if applied == Some(pictures::Outcome::Applied) {
        match (purpose, row.space_id) {
            (Purpose::Avatar, _) => crate::profiles::account_changed(&state, principal.user.id),
            (Purpose::SpaceIcon, Some(space)) => crate::profiles::space_changed(&state, space),
            _ => {}
        }
    }
    if !first {
        // Completed by a concurrent request, or cancelled meanwhile.
        let live: bool =
            sqlx::query_scalar("SELECT deleted_at IS NULL FROM public.assets WHERE external_id=$1")
                .bind(&asset)
                .fetch_one(&assets.pool)
                .await
                .map_err(database_error)?;
        if !live {
            return Err(not_found());
        }
    }
    completed(&state, assets, &row, principal.user.id).await
}

/// A completed upload's description; pictures add the account or space they
/// now belong to, as it is at this moment.
async fn completed(
    state: &AppState,
    assets: &Assets,
    row: &Row,
    owner: i64,
) -> Result<Json<Value>, ApiError> {
    let mut body = describe(row);
    let purpose = Purpose::from_column(&row.purpose);
    if let Some((key, value)) =
        pictures::applied_body(state, &assets.pool, purpose, owner, row.space_id).await?
    {
        body[key] = value;
    }
    Ok(Json(body))
}

/// Cancellation races safely with Send's row lock: only an unlinked file can
/// be abandoned. Repeating it does not postpone cleanup or erase message files.
/// Completed pictures are retained, including staged avatars; cancellation
/// cannot erase them.
async fn cancel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(asset): Path<String>,
) -> Result<StatusCode, ApiError> {
    let assets = enabled(&state)?;
    let mut tx = assets.pool.begin().await.map_err(database_error)?;
    // A publish holds this row for as long as it cleans the file. Answer
    // instead of holding a pooled connection behind it for minutes.
    sqlx::query("SET LOCAL lock_timeout = '2s'")
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    let (message, purpose, uploaded, upload_id): (Option<i64>, String, bool, Option<String>) = sqlx::query_as(
        "SELECT message_id, purpose, uploaded_at IS NOT NULL, multipart_upload_id FROM public.assets WHERE external_id=$1 AND owner_id=$2 FOR UPDATE",
    )
    .bind(&asset)
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        let locked = error
            .as_database_error()
            .is_some_and(|error| error.code().as_deref() == Some("55P03"));
        if locked {
            ApiError::new(StatusCode::CONFLICT, "upload processing; try again shortly")
        } else {
            database_error(error)
        }
    })?
    .ok_or_else(not_found)?;
    if message.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "file already sent"));
    }
    if uploaded && Purpose::from_column(&purpose).is_picture() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "picture already applied",
        ));
    }
    sqlx::query(
        "UPDATE public.assets SET deleted_at=COALESCE(deleted_at,now()) WHERE external_id=$1",
    )
    .bind(&asset)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    // Stop the part URLs now; the purge loop retries if this fails.
    if let (Some(upload_id), false) = (upload_id, uploaded) {
        let _ = assets
            .r2
            .abort_multipart(&privacy::staged(&original_key(&asset)), &upload_id)
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Refuse an upload whose bytes do not match what was reserved. The purge loop
/// removes its objects and releases the quota.
async fn reject(assets: &Assets, asset: &str, purpose: Purpose) -> Result<Json<Value>, ApiError> {
    sqlx::query(
        "UPDATE public.assets SET deleted_at=now() WHERE external_id=$1 AND deleted_at IS NULL AND uploaded_at IS NULL",
    )
    .bind(asset)
    .execute(&assets.pool)
    .await
    .map_err(database_error)?;
    if purpose.is_picture() {
        return Err(pictures::rejected());
    }
    Err(ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "file does not match its declared size or type",
    ))
}

async fn usage(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let assets = enabled(&state)?;
    let mut connection = assets.pool.acquire().await.map_err(database_error)?;
    let (used, _, _) = stored_bytes(&mut connection, principal.user.id).await?;
    Ok(Json(
        json!({"used": used, "limit": assets.quota_bytes, "compression": assets.compression}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UrlsInput {
    ids: Vec<String>,
}

/// Fresh URLs for attachments the caller can still see, for long-open clients
/// whose earlier URLs expired (Discord exposes the same kind of refresh).
async fn urls(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<UrlsInput>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.database.as_ref().ok_or_else(unavailable)?;
    let signer = state
        .chat
        .as_ref()
        .and_then(|chat| chat.cdn.clone())
        .ok_or_else(unavailable)?;
    if input.ids.is_empty() || input.ids.len() > 100 {
        return Err(invalid("request 1–100 files"));
    }
    // Original-channel access also covers the author's retained versions.
    // A live forward shares current files and direct replies, not unrelated
    // source history or retired files. Reuse channel_access for each candidate
    // destination so private channels, DMs and feedback keep the same policy.
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT a.external_id, c.external_id, a.preview_content_type IS NOT NULL
         FROM public.assets a JOIN public.messages m ON m.id=a.message_id
         JOIN public.channels sc ON sc.id=m.channel_id
         LEFT JOIN public.spaces ss ON ss.id=sc.space_id
         CROSS JOIN LATERAL (
             SELECT a.channel_id
             UNION
             SELECT f.channel_id FROM public.messages f
             JOIN public.messages shared ON shared.id=f.forward_source_id AND shared.deleted_at IS NULL
             WHERE f.forward_source_id IN (m.id,m.thread_root_id) AND f.deleted_at IS NULL
               AND a.retired_at IS NULL AND m.deleted_at IS NULL AND sc.deleted_at IS NULL
               AND (sc.space_id IS NULL OR ss.deleted_at IS NULL)
         ) visible
         JOIN public.channels c ON c.id=visible.channel_id
         WHERE a.external_id = ANY($1) AND a.deleted_at IS NULL
           AND (a.retired_at IS NULL OR a.owner_id=$2)",
    )
    .bind(&input.ids)
    .bind(principal.user.id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let distinct_channels: Vec<String> = rows
        .iter()
        .map(|(_, channel, _)| channel.clone())
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let allowed = crate::spaces::accessible_channels(pool, &distinct_channels, principal.user.id)
        .await
        .unwrap_or_default();
    let now = Utc::now().timestamp();
    let mut out = Map::new();
    for (asset, channel, preview) in rows {
        if out.contains_key(&asset) {
            continue;
        }
        if allowed.contains(&channel) {
            let mut urls = json!({"url": signer.attachment_url(&original_key(&asset), now)});
            if preview {
                urls["previewUrl"] = json!(signer.attachment_url(&preview_key(&asset), now));
            }
            out.insert(asset, urls);
        }
    }
    Ok(Json(json!({"urls": out})))
}

/// The owner's ready, unsent attachment uploads among `ids` (in `channel`,
/// when given), as `(id, description)` in the order asked. Files sent,
/// removed or cleaned up since are left out. Descriptions carry no URLs.
pub(crate) async fn staged(
    pool: &PgPool,
    owner: i64,
    channel: Option<i64>,
    ids: &[String],
) -> Result<Vec<(String, Value)>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets
         WHERE external_id = ANY($1) AND owner_id=$2 AND ($3::bigint IS NULL OR channel_id=$3)
           AND purpose='attachment' AND uploaded_at IS NOT NULL AND message_id IS NULL AND deleted_at IS NULL"
    )))
    .bind(ids)
    .bind(owner)
    .bind(channel)
    .fetch_all(pool)
    .await?;
    let by_id: HashMap<&str, &Row> = rows.iter().map(|r| (r.external_id.as_str(), r)).collect();
    Ok(ids
        .iter()
        .filter_map(|id| {
            by_id
                .get(id.as_str())
                .map(|row| (id.clone(), describe(row)))
        })
        .collect())
}

/// Signs attachment descriptions in place, as messages are signed.
pub(crate) fn sign_files(files: &mut [Value], signer: Option<&CdnSigner>) {
    let Some(signer) = signer else { return };
    let now = Utc::now().timestamp();
    for file in files.iter_mut().filter_map(Value::as_object_mut) {
        sign_one(file, signer, now);
    }
}

/// Locks and links ready, unattached uploads to a new message in one channel.
/// Returns attachment descriptions in the requested order.
pub(crate) async fn attach(
    tx: &mut sqlx::PgConnection,
    ids: &[String],
    owner: i64,
    channel_id: i64,
) -> Result<Vec<Value>, ApiError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets
         WHERE external_id = ANY($1) AND owner_id=$2 AND channel_id=$3 AND purpose='attachment'
           AND uploaded_at IS NOT NULL AND message_id IS NULL AND deleted_at IS NULL
           AND (uploaded_at > now() - interval '24 hours' OR {DRAFTED})
         FOR UPDATE"
    )))
    .bind(ids)
    .bind(owner)
    .bind(channel_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| crate::chat::unavailable())?;
    let by_id: HashMap<&str, &Row> = rows.iter().map(|r| (r.external_id.as_str(), r)).collect();
    ids.iter()
        .map(|id| by_id.get(id.as_str()).map(|row| describe(row)))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            ApiError::new(StatusCode::CONFLICT, "Failed to upload.")
                .with_code("attachment_unavailable")
        })
}

pub(crate) async fn link(
    tx: &mut sqlx::PgConnection,
    ids: &[String],
    message_id: i64,
) -> Result<(), ApiError> {
    // Most messages carry no files: skip a statement under the channel lock.
    if ids.is_empty() {
        return Ok(());
    }
    // One statement, positions in request order (ORDINALITY counts from 1).
    sqlx::query(
        "UPDATE public.assets a SET message_id=$2, position=u.position-1
         FROM unnest($1::text[]) WITH ORDINALITY AS u(external_id, position)
         WHERE a.external_id=u.external_id",
    )
    .bind(ids)
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| crate::chat::unavailable())?;
    Ok(())
}

/// A file a message shows now, for planning an edit of its files.
pub(crate) struct ShownFile {
    pub id: String,
    pub kind: String,
    /// The first-sent file this one was rendered from, for an edited file.
    pub source: Option<String>,
    pub available: bool,
}

/// The message's files that an edit has not replaced.
pub(crate) async fn shown_files(
    tx: &mut sqlx::PgConnection,
    message_id: i64,
) -> Result<Vec<ShownFile>, ApiError> {
    let rows: Vec<(String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT a.external_id, a.kind, s.external_id, a.deleted_at IS NULL
         FROM public.assets a LEFT JOIN public.assets s ON s.id=a.edit_source_id
         WHERE a.message_id=$1 AND a.retired_at IS NULL",
    )
    .bind(message_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| crate::chat::unavailable())?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, source, available)| ShownFile {
            id,
            kind,
            source,
            available,
        })
        .collect())
}

fn no_longer_editable() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "this file can no longer be edited")
}

/// Locks the first-sent files an edit brings back ("undo all edits") and
/// returns their descriptions in the requested order.
pub(crate) async fn restorable(
    tx: &mut sqlx::PgConnection,
    ids: &[String],
    message_id: i64,
    owner: i64,
) -> Result<Vec<Value>, ApiError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.assets
         WHERE external_id = ANY($1) AND message_id=$2 AND owner_id=$3 AND purpose='attachment'
           AND edit_source_id IS NULL AND deleted_at IS NULL
         FOR UPDATE"
    )))
    .bind(ids)
    .bind(message_id)
    .bind(owner)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| crate::chat::unavailable())?;
    ids.iter()
        .map(|id| rows.iter().find(|row| row.external_id == *id).map(describe))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(no_longer_editable)
}

/// Where a file goes when an edit changes a message's files.
pub(crate) enum Placement<'a> {
    /// A newly uploaded file added to the message during an edit.
    Add { id: &'a str, position: i16 },
    /// A new upload, rendered from `source` (the slot's first-sent file) as
    /// `edit` describes.
    Upload {
        id: &'a str,
        position: i16,
        source: &'a str,
        edit: Value,
    },
    /// The slot's first-sent file again.
    Restore { id: &'a str, position: i16 },
}

/// Records an edit's file changes beside its revision. Replaced files keep
/// their `message_id`, so they are never purged, still count toward their
/// author's storage and can't be cancelled; `retired_at` takes them off the
/// message for everyone but the author.
pub(crate) async fn replace_files(
    tx: &mut sqlx::PgConnection,
    message_id: i64,
    retired: &[String],
    placements: &[Placement<'_>],
) -> Result<(), ApiError> {
    let failed = |_| crate::chat::unavailable();
    sqlx::query(
        "UPDATE public.assets SET retired_at=now()
         WHERE message_id=$1 AND external_id=ANY($2) AND retired_at IS NULL",
    )
    .bind(message_id)
    .bind(retired)
    .execute(&mut *tx)
    .await
    .map_err(failed)?;
    for placement in placements {
        let updated = match placement {
            Placement::Add { id, position } => sqlx::query(
                "UPDATE public.assets SET message_id=$1, position=$3
                 WHERE external_id=$2 AND message_id IS NULL",
            )
            .bind(message_id)
            .bind(id)
            .bind(position),
            Placement::Upload {
                id,
                position,
                source,
                edit,
            } => sqlx::query(
                "UPDATE public.assets a SET message_id=$1, position=$3, edit_source_id=s.id, edit=$5
                 FROM public.assets s WHERE a.external_id=$2 AND s.external_id=$4 AND s.message_id=$1",
            )
            .bind(message_id)
            .bind(id)
            .bind(position)
            .bind(source)
            .bind(edit),
            Placement::Restore { id, position } => sqlx::query(
                "UPDATE public.assets SET retired_at=NULL, position=$3
                 WHERE message_id=$1 AND external_id=$2",
            )
            .bind(message_id)
            .bind(id)
            .bind(position),
        }
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        if updated.rows_affected() != 1 {
            return Err(no_longer_editable());
        }
    }
    Ok(())
}

/// Shown in place of a file an edit replaced. It keeps the slot (clients check
/// file counts) and its kind, but not its name, size or URL.
const REPLACED_NAME: &str = "Replaced file";

fn replaced(file: &Map<String, Value>) -> Value {
    let text = |name: &str, fallback: &str| {
        file.get(name)
            .filter(|value| value.is_string())
            .cloned()
            .unwrap_or_else(|| json!(fallback))
    };
    json!({
        "id": file.get("id"),
        "kind": text("kind", "file"),
        "contentType": text("contentType", "application/octet-stream"),
        "name": REPLACED_NAME,
        "size": 0,
        "unavailable": true,
    })
}

/// Replaces the files `hidden` names with placeholders in messages, message
/// versions (`{content: …}`) or events carrying a message, including a
/// forward's snapshot of its source.
pub(crate) fn conceal(payloads: &mut [Value], hidden: impl Fn(&str) -> bool) {
    for payload in payloads {
        for pointer in attachment_pointers(payload) {
            let Some(files) = payload.pointer_mut(pointer).and_then(Value::as_array_mut) else {
                continue;
            };
            for file in files.iter_mut() {
                if let Some(object) = file.as_object()
                    && object
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(&hidden)
                {
                    *file = replaced(object);
                }
            }
        }
    }
}

fn attachment_ids(payloads: &[Value]) -> Vec<String> {
    payloads
        .iter()
        .flat_map(|payload| {
            attachment_pointers(payload)
                .iter()
                .filter_map(|pointer| payload.pointer(pointer))
        })
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|file| file["id"].as_str().map(str::to_owned))
        .collect()
}

/// Loads external IDs of any retired attachments referenced in `payloads`.
pub(crate) async fn load_retired<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    payloads: &[Value],
) -> Result<Vec<String>, sqlx::Error> {
    let ids = attachment_ids(payloads);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar(
        "SELECT external_id FROM public.assets WHERE external_id = ANY($1) AND retired_at IS NOT NULL",
    )
    .bind(&ids)
    .fetch_all(executor)
    .await
}

/// Applies retired attachment IDs returned by [`load_retired`].
pub(crate) fn apply_retired(payloads: &mut [Value], retired: &[String]) {
    if retired.is_empty() {
        return;
    }
    if retired.len() <= 4 {
        conceal(payloads, |id| retired.iter().any(|r| r == id));
    } else {
        let set: std::collections::HashSet<&str> = retired.iter().map(String::as_str).collect();
        conceal(payloads, |id| set.contains(id));
    }
}

/// Replayed and published events are stored as they were sent. Files an edit
/// has since replaced become placeholders for every viewer (one indexed query
/// per batch); that edit's own event then delivers the current files.
pub(crate) async fn conceal_retired<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    payloads: &mut [Value],
) -> Result<(), sqlx::Error> {
    let retired = load_retired(executor, payloads).await?;
    apply_retired(payloads, &retired);
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SourceRow {
    attachment_id: String,
    edit: Option<Value>,
    #[sqlx(flatten)]
    source: Row,
}

/// For the author's editor: each photo or video the message shows, with the
/// first-sent file an edit starts from (signed) and the edit the shown file
/// already has, in `shown` order.
pub(crate) async fn edit_sources(
    pool: &PgPool,
    message_id: i64,
    shown: &[&str],
    signer: Option<&CdnSigner>,
) -> Result<Vec<Value>, ApiError> {
    let columns: Vec<String> = COLUMNS.split(',').map(|c| format!("s.{c}")).collect();
    let rows: Vec<SourceRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT a.external_id AS attachment_id, a.edit, {}
         FROM public.assets a JOIN public.assets s ON s.id=COALESCE(a.edit_source_id, a.id)
         WHERE a.message_id=$1 AND a.retired_at IS NULL AND a.deleted_at IS NULL
           AND s.deleted_at IS NULL AND a.kind IN ('image','video')",
        columns.join(",")
    )))
    .bind(message_id)
    .fetch_all(pool)
    .await
    .map_err(|_| crate::chat::unavailable())?;
    let now = Utc::now().timestamp();
    Ok(shown
        .iter()
        .filter_map(|id| rows.iter().find(|row| row.attachment_id == *id))
        .map(|row| {
            let mut source = describe(&row.source);
            if let (Some(signer), Some(object)) = (signer, source.as_object_mut()) {
                sign_one(object, signer, now);
            }
            json!({"attachmentId": row.attachment_id, "source": source, "edit": row.edit})
        })
        .collect())
}

pub(crate) fn has_reply_references(payloads: &[Value]) -> bool {
    payloads
        .iter()
        .any(|payload| payload.get("message").unwrap_or(payload)["replyTo"]["id"].is_string())
}

/// Loads reply source contents for `payloads` without mutating `payloads`.
pub(crate) async fn load_reply_attachments<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    payloads: &[Value],
) -> Result<Vec<(String, String, Value, bool)>, sqlx::Error> {
    let mut seen = std::collections::HashSet::new();
    let ids: Vec<String> = payloads
        .iter()
        .filter_map(|payload| payload.get("message").unwrap_or(payload)["replyTo"]["id"].as_str())
        .filter(|id| seen.insert(*id))
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as(
        "SELECT m.external_id,c.external_id,m.payload->'content',m.forward_source_id IS NOT NULL FROM public.messages m
         JOIN public.channels c ON c.id=m.channel_id
         WHERE m.external_id=ANY($1) AND m.deleted_at IS NULL",
    )
    .bind(&ids)
    .fetch_all(executor)
    .await
}

/// Applies reply source contents loaded by [`load_reply_attachments`].
pub(crate) fn apply_reply_attachments(
    payloads: &mut [Value],
    sources: &[(String, String, Value, bool)],
) {
    type ReplySourceMap<'a> = std::collections::HashMap<(&'a str, &'a str), (&'a Value, bool)>;
    let source_map: Option<ReplySourceMap<'_>> = (sources.len() > 4).then(|| {
        sources
            .iter()
            .map(|(id, channel, content, is_forward)| {
                ((id.as_str(), channel.as_str()), (content, *is_forward))
            })
            .collect()
    });
    for payload in payloads {
        let message = if payload.get("message").is_some() {
            &mut payload["message"]
        } else {
            payload
        };
        let source = if message["replyTo"]["deleted"] == true {
            None
        } else if let (Some(reply_id), Some(channel_id)) = (
            message["replyTo"]["id"].as_str(),
            message["channelId"].as_str(),
        ) {
            if let Some(map) = &source_map {
                map.get(&(reply_id, channel_id)).copied()
            } else {
                sources
                    .iter()
                    .find(|(id, channel, _, _)| id == reply_id && channel == channel_id)
                    .map(|(_, _, content, is_forward)| (content, *is_forward))
            }
        } else {
            None
        };
        if let Some(reference) = message.get_mut("replyTo").and_then(Value::as_object_mut) {
            if let Some((content, is_forward)) = source {
                let raw = content["text"].as_str().unwrap_or_default();
                let live_text = if raw.is_empty() && is_forward {
                    "Forwarded message"
                } else if let Some(gif) = content.get("gif").filter(|_| raw.is_empty()) {
                    crate::klipy::label(gif)
                } else {
                    raw
                };
                let preview = live_text.chars().take(200).collect::<String>();
                reference.insert("text".into(), json!(preview));
                if live_text.chars().count() > 200 {
                    reference.insert("fullText".into(), json!(live_text));
                } else {
                    reference.remove("fullText");
                }
                reference.insert(
                    "hasAttachments".into(),
                    json!(
                        content["attachments"]
                            .as_array()
                            .is_some_and(|files| !files.is_empty())
                    ),
                );
            }
            for key in ["attachments", "mentions", "gif", "event"] {
                reference.remove(key);
                if let Some((content, _)) = source
                    && let Some(value) = content.get(key)
                {
                    reference.insert(key.into(), value.clone());
                }
            }
            reference.remove("embeds");
            if let Some((content, _)) = source
                && content["suppressEmbeds"] != true
                && let Some(embeds) = content.get("embeds")
            {
                reference.insert("embeds".into(), embeds.clone());
            }
        }
    }
}

/// Reply media and mentions are projected at delivery, never frozen in the
/// stored quote. Old replies gain previews and mention highlights too; edits,
/// processing and deletion use the source's current files. References were
/// authorized when the reply was sent. Quoted mentions only highlight; they
/// sit outside `content`, so they never notify or count as unread mentions.
#[cfg(test)]
pub(crate) async fn reply_attachments<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    payloads: &mut [Value],
) -> Result<(), sqlx::Error> {
    if !has_reply_references(payloads) {
        return Ok(());
    }
    let sources = load_reply_attachments(executor, payloads).await?;
    apply_reply_attachments(payloads, &sources);
    Ok(())
}

const DELETED_ATTACHMENT_LISTS: [&str; 3] = [
    "/content/attachments",
    "/forward/message/content/attachments",
    "/replyTo/attachments",
];

/// Loads external IDs of deleted attachments referenced in `messages`.
pub(crate) async fn load_deleted(
    pool: &PgPool,
    messages: &[Value],
) -> Result<Vec<String>, ApiError> {
    let ids: Vec<String> = messages
        .iter()
        .flat_map(|m| DELETED_ATTACHMENT_LISTS.iter().filter_map(|p| m.pointer(p)))
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|a| a.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar(
        "SELECT external_id FROM public.assets WHERE external_id = ANY($1) AND deleted_at IS NOT NULL",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(|_| crate::chat::unavailable())
}

/// Applies deleted attachment IDs returned by [`load_deleted`].
pub(crate) fn apply_deleted(messages: &mut [Value], gone: &[String]) {
    if gone.is_empty() {
        return;
    }
    let set: Option<std::collections::HashSet<&str>> =
        (gone.len() > 4).then(|| gone.iter().map(String::as_str).collect());
    for message in messages.iter_mut() {
        for pointer in DELETED_ATTACHMENT_LISTS {
            let Some(list) = message.pointer_mut(pointer).and_then(Value::as_array_mut) else {
                continue;
            };
            for attachment in list.iter_mut().filter_map(Value::as_object_mut) {
                if attachment
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| {
                        if let Some(set) = &set {
                            set.contains(id)
                        } else {
                            gone.iter().any(|g| g == id)
                        }
                    })
                {
                    attachment.insert("unavailable".into(), Value::Bool(true));
                }
            }
        }
    }
}

/// Marks history attachments whose files were deleted, so clients show a
/// placeholder instead of a broken link before the objects are purged.
pub(crate) async fn mark_deleted(pool: &PgPool, messages: &mut [Value]) -> Result<(), ApiError> {
    let gone = load_deleted(pool, messages).await?;
    apply_deleted(messages, &gone);
    Ok(())
}

/// A temporary directory created off the async runtime and removed asynchronously
/// on completion or via `spawn_blocking` if dropped early (e.g. on cancellation).
pub(super) struct AsyncTempDir(Option<std::path::PathBuf>);

impl AsyncTempDir {
    pub(super) async fn new() -> std::io::Result<Self> {
        let dir = tokio::task::spawn_blocking(tempfile::tempdir)
            .await
            .map_err(std::io::Error::other)??;
        Ok(Self(Some(dir.keep())))
    }

    pub(super) fn path(&self) -> &std::path::Path {
        self.0.as_deref().expect("tempdir already removed")
    }

    pub(super) async fn remove(mut self) {
        if let Some(path) = self.0.take() {
            let _ = tokio::fs::remove_dir_all(path).await;
        }
    }
}

impl Drop for AsyncTempDir {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || {
                    let _ = std::fs::remove_dir_all(path);
                });
            } else {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

/// Hydrate existing video posters only in notification copies, including old
/// snapshots whose `preview` marker carries no type or byte size. Never upload.
pub(crate) async fn notification_content(
    pool: &PgPool,
    messages: &mut [Value],
) -> Result<(), ApiError> {
    let ids = attachment_ids(messages);
    if ids.is_empty() {
        return Ok(());
    }
    #[derive(sqlx::FromRow)]
    struct NotificationAsset {
        external_id: String,
        deleted: bool,
        retired: bool,
        preview_content_type: Option<String>,
        preview_byte_size: Option<i64>,
    }
    let rows: Vec<NotificationAsset> = sqlx::query_as(
        "SELECT external_id,
                deleted_at IS NOT NULL AS deleted,
                retired_at IS NOT NULL AS retired,
                CASE WHEN kind='video' AND uploaded_at IS NOT NULL AND deleted_at IS NULL
                          AND retired_at IS NULL AND preview_content_type IS NOT NULL
                          AND preview_byte_size BETWEEN 1 AND $2
                     THEN preview_content_type END AS preview_content_type,
                CASE WHEN kind='video' AND uploaded_at IS NOT NULL AND deleted_at IS NULL
                          AND retired_at IS NULL AND preview_content_type IS NOT NULL
                          AND preview_byte_size BETWEEN 1 AND $2
                     THEN preview_byte_size END AS preview_byte_size
         FROM public.assets
         WHERE external_id = ANY($1)",
    )
    .bind(&ids)
    .bind(PREVIEW_MAX_BYTES)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let by_id: std::collections::HashMap<&str, &NotificationAsset> = rows
        .iter()
        .map(|row| (row.external_id.as_str(), row))
        .collect();
    for message in messages {
        for pointer in attachment_pointers(message) {
            let Some(files) = message.pointer_mut(pointer).and_then(Value::as_array_mut) else {
                continue;
            };
            for file in files.iter_mut() {
                let Some(object) = file.as_object_mut() else {
                    continue;
                };
                let id = object.get("id").and_then(Value::as_str);
                let info = id.and_then(|id| by_id.get(id).copied());
                if let Some(info) = info {
                    if info.retired {
                        *file = replaced(object);
                        continue;
                    }
                    if info.deleted {
                        object.insert("unavailable".into(), Value::Bool(true));
                    }
                    if object.get("kind").and_then(Value::as_str) == Some("video") {
                        // Only database-verified poster metadata is eligible; no original-video fallback.
                        object.remove("preview");
                        if let Some((content_type, size)) = info
                            .preview_content_type
                            .as_deref()
                            .zip(info.preview_byte_size)
                        {
                            object.insert(
                                "preview".into(),
                                json!({"contentType": content_type, "size": size}),
                            );
                        }
                    }
                } else if object.get("kind").and_then(Value::as_str) == Some("video") {
                    // Only database-verified poster metadata is eligible; no original-video fallback.
                    object.remove("preview");
                }
            }
        }
    }
    Ok(())
}

/// Abandoned and rejected uploads lose their objects once their upload URLs
/// have expired; files deleted after being sent wait `PURGE_DELAY_HOURS`. Rows remain, and so do
/// applied pictures, including ones since replaced or removed.
pub(crate) fn spawn_purger(assets: Assets) {
    tokio::spawn(async move {
        let mut sweep = PurgeSweep::default();
        let mut idle = PURGE_INTERVAL;
        const MAX_IDLE: Duration = Duration::from_secs(5 * 60);
        loop {
            let purged = match purge(&assets).await {
                Ok(count) => count,
                Err(()) => {
                    tracing::warn!(event_name = "asset_purge_retry", "asset purge will retry");
                    idle = PURGE_INTERVAL;
                    0
                }
            };
            let swept_ok = if sweep.run(&assets).await.is_err() {
                tracing::warn!(event_name = "asset_sweep_retry", "asset sweep will retry");
                idle = PURGE_INTERVAL;
                false
            } else {
                true
            };
            if purged > 0 || sweep.ceiling.is_some() {
                idle = PURGE_INTERVAL;
            } else if swept_ok {
                idle = (idle * 2).min(MAX_IDLE);
            }
            tokio::time::sleep(idle).await;
        }
    });
}

/// A presigned PUT can finish after deletion. Retained rows are permanent
/// cleanup records, even after the first deletion has released account quota.
/// Each bounded pass has a fixed ceiling so new uploads cannot starve old ones.
#[derive(Default)]
struct PurgeSweep {
    cursor: i64,
    ceiling: Option<i64>,
}

impl PurgeSweep {
    async fn run(&mut self, assets: &Assets) -> Result<(), ()> {
        let ceiling = match self.ceiling {
            Some(ceiling) => ceiling,
            None => {
                let ceiling = sqlx::query_scalar("SELECT COALESCE(max(id),0) FROM public.assets")
                    .fetch_one(&assets.pool)
                    .await
                    .map_err(|_| ())?;
                self.ceiling = Some(ceiling);
                ceiling
            }
        };
        // Unsent deleted rows must still wait for UNSENT_RELEASE_SECONDS before
        // delete_objects marks purged_at=now(), matching purge()'s quota guard.
        // Both deleted unsent rows and uploaded rows stamp staging_purged_at
        // once all upload URLs have expired and their objects are cleaned, so
        // historical rows are not re-swept forever.
        let rows: Vec<(i64, String, bool, bool, Option<String>)> = sqlx::query_as(
            "SELECT id, external_id, preview_content_type IS NOT NULL,
                    deleted_at IS NOT NULL AND message_id IS NULL,
                    CASE WHEN uploaded_at IS NULL THEN multipart_upload_id END
             FROM public.assets
             WHERE staging_purged_at IS NULL
               AND ((deleted_at IS NOT NULL AND message_id IS NULL
                     AND (purged_at IS NOT NULL OR COALESCE(upload_active_at, created_at) < now() - make_interval(secs => $3)))
                    OR (uploaded_at IS NOT NULL
                        AND COALESCE(upload_active_at, created_at) < now() - make_interval(secs => $3)))
               AND id > $1 AND id <= $2
             ORDER BY id LIMIT 25",
        )
        .bind(self.cursor)
        .bind(ceiling)
        .bind(UNSENT_RELEASE_SECONDS as f64)
        .fetch_all(&assets.pool)
        .await
        .map_err(|_| ())?;
        if let Some((last, _, _, _, _)) = rows.last() {
            self.cursor = *last;
        }
        if rows.len() < 25 || self.cursor >= ceiling {
            self.cursor = 0;
            self.ceiling = None;
        }
        // Advance even on delete failure; the next pass retries without
        // letting a few failing keys starve all the later records.
        let mut deleted = Vec::new();
        let mut staging = Vec::new();
        for (id, external, preview, remove_all, upload_id) in rows {
            if remove_all {
                deleted.push((id, external, preview, upload_id));
            } else {
                staging.push((id, external, preview));
            }
        }
        let attempted_staging = staging.len();
        let cleaned_staging: Vec<i64> = futures_util::stream::iter(staging)
            .map(|(id, external, preview)| async move {
                let mut ok = assets
                    .r2
                    .delete(&privacy::staged(&original_key(&external)))
                    .await
                    .is_ok();
                if preview {
                    ok &= assets
                        .r2
                        .delete(&privacy::staged(&preview_key(&external)))
                        .await
                        .is_ok();
                }
                ok.then_some(id)
            })
            .buffer_unordered(8)
            .filter_map(std::future::ready)
            .collect()
            .await;
        let failed = cleaned_staging.len() < attempted_staging;
        if !cleaned_staging.is_empty() {
            sqlx::query(
                "UPDATE public.assets SET staging_purged_at=now() WHERE id = ANY($1) AND staging_purged_at IS NULL",
            )
            .bind(&cleaned_staging)
            .execute(&assets.pool)
            .await
            .map_err(|_| ())?;
        }
        let (done_deleted, _) = delete_objects_inner(assets, deleted).await?;
        if !done_deleted.is_empty() {
            // Only retire rows whose presigned upload URLs have expired so a
            // still-live URL cannot recreate an object after its final sweep.
            sqlx::query(
                "UPDATE public.assets SET staging_purged_at=now()
                 WHERE id = ANY($1) AND staging_purged_at IS NULL
                   AND COALESCE(upload_active_at, created_at) < now() - make_interval(secs => $2)",
            )
            .bind(&done_deleted)
            .bind(UNSENT_RELEASE_SECONDS as f64)
            .execute(&assets.pool)
            .await
            .map_err(|_| ())?;
        }
        if failed { Err(()) } else { Ok(()) }
    }
}

pub(crate) async fn purge(assets: &Assets) -> Result<usize, ()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        // Abandoned reservations of any kind; completed pictures were applied
        // when they completed and are kept, as are emoji once named (a
        // removed emoji keeps its image for the reactions that used it).
        "UPDATE public.assets SET deleted_at=now()
         WHERE deleted_at IS NULL AND message_id IS NULL
           AND ((uploaded_at IS NULL AND (COALESCE(upload_active_at, created_at) < now() - interval '1 hour' OR created_at < now() - interval '24 hours'))
             OR (purpose='attachment' AND uploaded_at < now() - interval '24 hours' AND NOT {DRAFTED})
             OR (purpose='emoji' AND uploaded_at < now() - interval '24 hours'
                 AND NOT EXISTS(SELECT 1 FROM public.space_emojis e WHERE e.asset_id=assets.external_id)))"
    )))
    .execute(&assets.pool)
    .await
    .map_err(|_| ())?;
    // Don't hold a transaction or row locks across object-store calls. Purges
    // are idempotent, so a replica repeating one only repeats its deletes.
    // Unsent files wait for their upload URLs to expire: deleting earlier would
    // release quota while a reused URL could still store the bytes again.
    let rows: Vec<(i64, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT id, external_id, preview_content_type IS NOT NULL,
                CASE WHEN uploaded_at IS NULL THEN multipart_upload_id END
         FROM public.assets
         WHERE deleted_at IS NOT NULL AND purged_at IS NULL
           AND (CASE WHEN message_id IS NULL THEN created_at < now() - make_interval(secs => $2)
                     ELSE deleted_at < now() - make_interval(hours => $1) END)
         ORDER BY deleted_at LIMIT 25",
    )
    .bind(PURGE_DELAY_HOURS)
    .bind(UNSENT_RELEASE_SECONDS as f64)
    .fetch_all(&assets.pool)
    .await
    .map_err(|_| ())?;
    delete_objects(assets, rows).await
}

/// Rows to purge: id, external id, whether it has a preview, and the
/// multipart upload to abort first when it never finished.
type PurgeRow = (i64, String, bool, Option<String>);

async fn delete_objects(assets: &Assets, rows: Vec<PurgeRow>) -> Result<usize, ()> {
    let (_, purged) = delete_objects_inner(assets, rows).await?;
    Ok(purged)
}

async fn delete_objects_inner(
    assets: &Assets,
    rows: Vec<PurgeRow>,
) -> Result<(Vec<i64>, usize), ()> {
    let attempted = rows.len();
    let done: Vec<i64> = futures_util::stream::iter(rows)
        .map(|(id, external, preview, upload_id)| async move {
            // Abort first, so no part URL can recreate what is deleted next.
            let mut ok = match &upload_id {
                Some(upload_id) => assets
                    .r2
                    .abort_multipart(&privacy::staged(&original_key(&external)), upload_id)
                    .await
                    .is_ok(),
                None => true,
            };
            ok &= assets.r2.delete(&original_key(&external)).await.is_ok();
            ok &= assets
                .r2
                .delete(&privacy::staged(&original_key(&external)))
                .await
                .is_ok();
            if preview {
                ok &= assets.r2.delete(&preview_key(&external)).await.is_ok();
                ok &= assets
                    .r2
                    .delete(&privacy::staged(&preview_key(&external)))
                    .await
                    .is_ok();
            }
            ok.then_some(id)
        })
        .buffer_unordered(8)
        .filter_map(std::future::ready)
        .collect()
        .await;
    if done.len() < attempted {
        tracing::warn!(
            event_name = "asset_delete_retry",
            count = attempted - done.len(),
            "asset object deletion will retry"
        );
    }
    let purged = if done.is_empty() {
        0
    } else {
        sqlx::query(
            "UPDATE public.assets SET purged_at=now() WHERE id = ANY($1) AND purged_at IS NULL",
        )
        .bind(&done)
        .execute(&assets.pool)
        .await
        .map_err(|_| ())?
        .rows_affected() as usize
    };
    if purged > 0 {
        tracing::info!(
            event_name = "assets_purged",
            count = purged,
            "asset objects purged"
        );
    }
    Ok((done, purged))
}

#[cfg(test)]
mod tests;
