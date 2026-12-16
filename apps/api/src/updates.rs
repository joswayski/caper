//! Public update metadata. Desktop: the exact manifest bytes and detached
//! signature in one response; clients still verify with their compiled-in key.
//! Phones: the newest build TestFlight or Google Play hands to testers, which
//! only decides whether the app shows "Update available".
use crate::{ApiError, AppState};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const MANIFEST_URL: &str =
    "https://github.com/joswayski/caper/releases/download/native-latest/latest.json";
const CACHE_TTL: Duration = Duration::from_secs(60);
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_SIGNATURE_BYTES: usize = 1024;
const MAX_MLDSA_SIGNATURE_BYTES: usize = 8 * 1024;
const MLDSA65_SIGNATURE_BYTES: usize = 3309;
const MAX_PHONE_BYTES: usize = 1024;

pub(super) struct Updates {
    client: OnceLock<reqwest::Client>,
    upstream: String,
    cache: Mutex<Cache<Envelope>>,
    ios: Mutex<Cache<PhoneRelease>>,
    android: Mutex<Cache<PhoneRelease>>,
}

struct Cache<T> {
    value: Option<T>,
    fetched: Instant,
    refresh_after: Instant,
}

impl<T> Cache<T> {
    fn new() -> Mutex<Self> {
        Mutex::new(Self {
            value: None,
            fetched: Instant::now(),
            refresh_after: Instant::now(),
        })
    }
}

/// release.yml writes `latest-<platform>.json` beside `latest.json` once the
/// store has the build (`build` as in the desktop manifest). iOS adds
/// `internal`, the newest build internal TestFlight testers have.
#[derive(Clone, Serialize, Deserialize)]
struct PhoneRelease {
    build: u64,
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    internal: Option<u64>,
}

#[derive(Clone, Serialize)]
struct Envelope {
    /// Base64 avoids changing the exact bytes covered by the signature.
    manifest: String,
    signature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mldsa65_signature: Option<String>,
}

impl Updates {
    pub(super) fn new() -> Self {
        Self {
            client: OnceLock::new(),
            upstream: MANIFEST_URL.into(),
            cache: Cache::new(),
            ios: Cache::new(),
            android: Cache::new(),
        }
    }

    fn client(&self) -> &reqwest::Client {
        self.client.get_or_init(|| {
            crate::http_client_builder()
                .https_only(true)
                .user_agent("caper-api-updates")
                .timeout(Duration::from_secs(5))
                .build()
                .expect("valid updater HTTP client")
        })
    }

    async fn response(&self) -> Result<Response, ApiError> {
        serve(&self.cache, || self.fetch()).await
    }

    async fn phone(&self, platform: &str) -> Result<Response, ApiError> {
        let cache = if platform == "ios" {
            &self.ios
        } else {
            &self.android
        };
        serve(cache, || self.fetch_phone(platform)).await
    }

    async fn fetch_phone(&self, platform: &str) -> Result<PhoneRelease, ApiError> {
        let folder = self
            .upstream
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        let bytes = self
            .fetch_limited(&format!("{folder}/latest-{platform}.json"), MAX_PHONE_BYTES)
            .await?;
        let release: PhoneRelease = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        if release.build == 0
            || release.version.trim().is_empty()
            || release
                .internal
                .is_some_and(|internal| internal < release.build)
        {
            return Err(unavailable());
        }
        Ok(release)
    }

    async fn fetch(&self) -> Result<Envelope, ApiError> {
        let sig_url = format!("{}.sig", self.upstream);
        let mldsa_url = format!("{}.mldsa65.sig", self.upstream);
        let (manifest, signature, mldsa_bytes) = tokio::try_join!(
            self.fetch_limited(&self.upstream, MAX_MANIFEST_BYTES),
            self.fetch_limited(&sig_url, MAX_SIGNATURE_BYTES),
            self.fetch_optional_limited(&mldsa_url, MAX_MLDSA_SIGNATURE_BYTES),
        )?;
        let mldsa65_signature = match mldsa_bytes {
            Some(bytes) => {
                let encoded = String::from_utf8(bytes).map_err(|_| unavailable())?;
                if !STANDARD
                    .decode(encoded.trim())
                    .is_ok_and(|decoded| decoded.len() == MLDSA65_SIGNATURE_BYTES)
                {
                    return Err(unavailable());
                }
                Some(encoded)
            }
            None => None,
        };
        let parsed: Value = serde_json::from_slice(&manifest).map_err(|_| unavailable())?;
        let signature = String::from_utf8(signature).map_err(|_| unavailable())?;
        if parsed["schema"] != 1
            || parsed["build"].as_u64().is_none_or(|build| build == 0)
            || parsed["version"]
                .as_str()
                .is_none_or(|version| version.trim().is_empty())
            || !parsed["platforms"].is_object()
            || !STANDARD
                .decode(signature.trim())
                .is_ok_and(|bytes| bytes.len() == 64)
        {
            return Err(unavailable());
        }
        // Structural checks only. Authenticity and release-race mismatches are
        // checked by the updater, never by trusting this site or its cache.
        Ok(Envelope {
            manifest: STANDARD.encode(manifest),
            signature,
            mldsa65_signature,
        })
    }

    async fn fetch_limited(&self, url: &str, limit: usize) -> Result<Vec<u8>, ApiError> {
        let response = self
            .client()
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|_| unavailable())?;
        read_limited(response, limit).await
    }

    async fn fetch_optional_limited(
        &self,
        url: &str,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        let response = self
            .client()
            .get(url)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response.error_for_status().map_err(|_| unavailable())?;
        read_limited(response, limit).await.map(Some)
    }
}

async fn read_limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, ApiError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > limit {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Hold the lock across the bounded refresh: concurrent misses share one
/// GitHub fetch per process, including during a release or upstream outage.
async fn serve<T: Clone + Serialize, F: Future<Output = Result<T, ApiError>>>(
    cache: &Mutex<Cache<T>>,
    fetch: impl FnOnce() -> F,
) -> Result<Response, ApiError> {
    let mut cache = cache.lock().await;
    if Instant::now() >= cache.refresh_after {
        cache.value = fetch().await.ok();
        cache.fetched = Instant::now();
        // Back off failed refreshes too. Do not serve indefinitely stale
        // releases: a 502 lets the desktop try GitHub directly instead.
        cache.refresh_after = cache.fetched + CACHE_TTL;
    }
    let value = cache.value.as_ref().ok_or_else(unavailable)?;
    let mut response = Json(value.clone()).into_response();
    response.headers_mut().insert(
        "cache-control",
        HeaderValue::from_static("public, max-age=60"),
    );
    response.headers_mut().insert(
        "age",
        HeaderValue::from_str(&cache.fetched.elapsed().as_secs().to_string()).unwrap(),
    );
    Ok(response)
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, "update metadata unavailable")
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/updates/native", get(metadata))
        .route(
            "/api/updates/ios",
            get(|State(state): State<AppState>| async move { state.updates.phone("ios").await }),
        )
        .route(
            "/api/updates/android",
            get(
                |State(state): State<AppState>| async move { state.updates.phone("android").await },
            ),
        )
}

async fn metadata(State(state): State<AppState>) -> Result<Response, ApiError> {
    state.updates.response().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    };
    use tower::ServiceExt;

    struct Upstream {
        build: AtomicU64,
        calls: AtomicUsize,
        signature_status: AtomicUsize,
        mldsa_status: AtomicUsize,
        manifest_override: Mutex<Option<String>>,
        signature_override: Mutex<Option<String>>,
        mldsa_override: Mutex<Option<String>>,
        ios: Mutex<String>,
    }

    fn manifest(build: u64) -> String {
        format!(
            "{{\n  \"schema\":1,\"build\":{build},\"version\":\"0.1.{build}\",\"platforms\":{{}}\n}}\n"
        )
    }

    async fn fixture() -> (Arc<Updates>, Arc<Upstream>) {
        let upstream = Arc::new(Upstream {
            build: AtomicU64::new(7),
            calls: AtomicUsize::new(0),
            signature_status: AtomicUsize::new(200),
            mldsa_status: AtomicUsize::new(404),
            manifest_override: Mutex::new(None),
            signature_override: Mutex::new(None),
            mldsa_override: Mutex::new(None),
            ios: Mutex::new(r#"{"build":2026111903,"version":"2026.11.19.3"}"#.into()),
        });
        let router =
            Router::new()
                .route(
                    "/latest.json",
                    get(|State(state): State<Arc<Upstream>>| async move {
                        state.calls.fetch_add(1, Ordering::SeqCst);
                        state
                            .manifest_override
                            .lock()
                            .await
                            .clone()
                            .unwrap_or_else(|| manifest(state.build.load(Ordering::SeqCst)))
                    }),
                )
                .route(
                    "/latest.json.sig",
                    get(|State(state): State<Arc<Upstream>>| async move {
                        state.calls.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::from_u16(
                                state.signature_status.load(Ordering::SeqCst) as u16
                            )
                            .unwrap(),
                            state
                                .signature_override
                                .lock()
                                .await
                                .clone()
                                .unwrap_or_else(|| {
                                    STANDARD.encode([state.build.load(Ordering::SeqCst) as u8; 64])
                                }),
                        )
                    }),
                )
                .route(
                    "/latest.json.mldsa65.sig",
                    get(|State(state): State<Arc<Upstream>>| async move {
                        let status =
                            StatusCode::from_u16(state.mldsa_status.load(Ordering::SeqCst) as u16)
                                .unwrap();
                        let body = state
                            .mldsa_override
                            .lock()
                            .await
                            .clone()
                            .unwrap_or_else(|| {
                                STANDARD.encode(vec![
                                    state.build.load(Ordering::SeqCst) as u8;
                                    MLDSA65_SIGNATURE_BYTES
                                ])
                            });
                        (status, body)
                    }),
                )
                .route(
                    "/latest-ios.json",
                    get(|State(state): State<Arc<Upstream>>| async move {
                        state.ios.lock().await.clone()
                    }),
                )
                .with_state(upstream.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let mut updates = Updates::new();
        // Insecure loopback is only injected by these tests, not by a request or env.
        updates.client = OnceLock::from(crate::test_http_client());
        updates.upstream = format!("http://{address}/latest.json");
        (Arc::new(updates), upstream)
    }

    async fn body(response: Response) -> Value {
        serde_json::from_slice(&to_bytes(response.into_body(), 128 * 1024).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn cache_coalesces_concurrent_misses_and_refreshes_the_whole_pair() {
        let (updates, upstream) = fixture().await;
        let (first, second) = tokio::join!(updates.response(), updates.response());
        let first = first.unwrap();
        assert_eq!(first.headers()["cache-control"], "public, max-age=60");
        assert_eq!(first.headers()["age"], "0");
        let first = body(first).await;
        assert_eq!(first, body(second.unwrap()).await);
        assert_eq!(
            STANDARD
                .decode(first["manifest"].as_str().unwrap())
                .unwrap(),
            manifest(7).as_bytes()
        );
        assert_eq!(first["signature"], STANDARD.encode([7; 64]));
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 2);

        upstream.build.store(8, Ordering::SeqCst);
        updates.cache.lock().await.fetched -= Duration::from_secs(9);
        let hit = updates.response().await.unwrap();
        assert_eq!(hit.headers()["age"], "9");
        assert_eq!(first, body(hit).await);
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 2);
        {
            let mut cache = updates.cache.lock().await;
            cache.fetched -= Duration::from_secs(60);
            cache.refresh_after = Instant::now();
        }
        let refreshed = body(updates.response().await.unwrap()).await;
        assert_eq!(
            STANDARD
                .decode(refreshed["manifest"].as_str().unwrap())
                .unwrap(),
            manifest(8).as_bytes()
        );
        assert_eq!(refreshed["signature"], STANDARD.encode([8; 64]));
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn failed_signature_fetch_never_serves_a_partial_or_stale_pair_and_backs_off() {
        let (updates, upstream) = fixture().await;
        updates.response().await.unwrap();
        upstream.build.store(8, Ordering::SeqCst);
        upstream.signature_status.store(503, Ordering::SeqCst);
        updates.cache.lock().await.refresh_after = Instant::now();
        assert_eq!(
            updates.response().await.unwrap_err().status,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            updates.response().await.unwrap_err().status,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 4);
        assert!(updates.cache.lock().await.value.is_none());
        upstream.signature_status.store(200, Ordering::SeqCst);
        updates.cache.lock().await.refresh_after = Instant::now();
        assert_eq!(updates.response().await.unwrap().status(), StatusCode::OK);
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 6);
    }

    #[tokio::test]
    async fn production_route_is_public_cacheable_and_not_an_arbitrary_proxy() {
        let (updates, upstream) = fixture().await;
        let mut state = AppState::new(
            crate::Config::from_env(&crate::RuntimeEnvironment::default()).unwrap(),
            Arc::new(crate::Cloudflare::new()),
        );
        state.updates = updates.clone();
        let router = crate::app(state);
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/updates/native?url=http://example.invalid/secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(response.headers()["cache-control"], "public, max-age=60");
        assert_eq!(upstream.calls.load(Ordering::SeqCst), 2);
        upstream.signature_status.store(502, Ordering::SeqCst);
        updates.cache.lock().await.refresh_after = Instant::now();
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/updates/native")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let private = router
            .oneshot(
                Request::builder()
                    .uri("/api/account/me")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(private.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(private.headers()["cache-control"], "no-store");
    }

    #[tokio::test]
    async fn enforces_upstream_metadata_size_boundaries_and_structure() {
        let (updates, upstream) = fixture().await;
        let mut at_limit = manifest(7);
        at_limit.push_str(&" ".repeat(MAX_MANIFEST_BYTES - at_limit.len()));
        *upstream.manifest_override.lock().await = Some(at_limit);
        let mut signature = STANDARD.encode([7; 64]);
        signature.push_str(&" ".repeat(MAX_SIGNATURE_BYTES - signature.len()));
        *upstream.signature_override.lock().await = Some(signature);
        let value = body(updates.response().await.unwrap()).await;
        assert_eq!(
            STANDARD
                .decode(value["manifest"].as_str().unwrap())
                .unwrap()
                .len(),
            65_536
        );
        assert_eq!(value["signature"].as_str().unwrap().len(), 1024);
        for invalid in [
            "not JSON".to_string(),
            "{}".to_string(),
            " ".repeat(MAX_MANIFEST_BYTES + 1),
        ] {
            *upstream.manifest_override.lock().await = Some(invalid);
            updates.cache.lock().await.refresh_after = Instant::now();
            assert_eq!(
                updates.response().await.unwrap_err().status,
                StatusCode::BAD_GATEWAY
            );
            assert!(updates.cache.lock().await.value.is_none());
        }
        *upstream.manifest_override.lock().await = None;
        for invalid in [
            "invalid base64".to_string(),
            STANDARD.encode([7; 63]),
            "a".repeat(MAX_SIGNATURE_BYTES + 1),
        ] {
            *upstream.signature_override.lock().await = Some(invalid);
            updates.cache.lock().await.refresh_after = Instant::now();
            assert_eq!(
                updates.response().await.unwrap_err().status,
                StatusCode::BAD_GATEWAY
            );
            assert!(updates.cache.lock().await.value.is_none());
        }
    }

    #[tokio::test]
    async fn phone_routes_serve_only_a_valid_store_build_for_their_platform() {
        let (updates, upstream) = fixture().await;
        let mut state = AppState::new(
            crate::Config::from_env(&crate::RuntimeEnvironment::default()).unwrap(),
            Arc::new(crate::Cloudflare::new()),
        );
        state.updates = updates.clone();
        let router = crate::app(state);
        let get = |path: &'static str| {
            let router = router.clone();
            async move {
                router
                    .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap()
            }
        };
        let ios = get("/api/updates/ios").await;
        assert_eq!(ios.status(), StatusCode::OK);
        assert_eq!(ios.headers()["cache-control"], "public, max-age=60");
        assert_eq!(
            body(ios).await,
            serde_json::json!({"build": 2026111903u64, "version": "2026.11.19.3"})
        );
        // No Android file upstream yet: unavailable, never the iPhone's build.
        assert_eq!(
            get("/api/updates/android").await.status(),
            StatusCode::BAD_GATEWAY
        );
        *upstream.ios.lock().await =
            r#"{"build":2026111903,"version":"2026.11.19.3","internal":2026112001}"#.into();
        updates.ios.lock().await.refresh_after = Instant::now();
        assert_eq!(
            body(get("/api/updates/ios").await).await,
            serde_json::json!({"build": 2026111903u64, "version": "2026.11.19.3", "internal": 2026112001u64})
        );
        for invalid in [
            r#"{"build":0,"version":"2026.11.19.3"}"#,
            r#"{"build":2026111903,"version":" "}"#,
            r#"{"build":"2026111903","version":"2026.11.19.3"}"#,
            r#"{"build":2026111903,"version":"2026.11.19.3","internal":2026111902}"#,
        ] {
            *upstream.ios.lock().await = invalid.into();
            updates.ios.lock().await.refresh_after = Instant::now();
            assert_eq!(
                get("/api/updates/ios").await.status(),
                StatusCode::BAD_GATEWAY
            );
        }
    }

    #[tokio::test]
    async fn optional_mldsa65_signature_is_served_when_valid_and_fails_closed_otherwise() {
        let (updates, upstream) = fixture().await;

        // 404 upstream -> omitted from JSON envelope for backward compatibility.
        let value = body(updates.response().await.unwrap()).await;
        assert!(value.get("mldsa65_signature").is_none());

        // 200 valid 3,309-byte ML-DSA-65 signature -> included in JSON envelope.
        upstream.mldsa_status.store(200, Ordering::SeqCst);
        updates.cache.lock().await.refresh_after = Instant::now();
        let value = body(updates.response().await.unwrap()).await;
        assert_eq!(
            value["mldsa65_signature"],
            STANDARD.encode(vec![7u8; MLDSA65_SIGNATURE_BYTES])
        );

        // 200 malformed or oversized ML-DSA-65 signature -> fails closed with 502.
        for invalid in [
            "not base64!".to_string(),
            STANDARD.encode([7u8; 64]),
            "a".repeat(MAX_MLDSA_SIGNATURE_BYTES + 1),
        ] {
            *upstream.mldsa_override.lock().await = Some(invalid);
            updates.cache.lock().await.refresh_after = Instant::now();
            assert_eq!(
                updates.response().await.unwrap_err().status,
                StatusCode::BAD_GATEWAY
            );
            assert!(updates.cache.lock().await.value.is_none());
        }
        *upstream.mldsa_override.lock().await = None;

        // Non-404 upstream failure (e.g. 503) -> fails closed with 502 instead of silently stripping.
        upstream.mldsa_status.store(503, Ordering::SeqCst);
        updates.cache.lock().await.refresh_after = Instant::now();
        assert_eq!(
            updates.response().await.unwrap_err().status,
            StatusCode::BAD_GATEWAY
        );
    }
}
