//! Public API discovery (`GET /api`, `GET /`), OpenAPI 3.1 schema
//! (`GET /api/openapi.json`), and agent-readable summary (`GET /api/llms.txt`).
//!
//! All representations are derived from `shared/api/openapi.json` so human docs,
//! OpenAPI tooling, and agent summaries stay in sync with the router.
use crate::AppState;
use axum::{
    Router,
    extract::Query,
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, HOST, LINK, LOCATION, VARY},
    },
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::Write as _;
use std::sync::OnceLock;

const OPENAPI_JSON: &str = include_str!("../../../shared/api/openapi.json");
const BASE_URL: &str = "https://caper.chat";
const DOCS_PATH: &str = "/docs/api";
const DOCS_URL: &str = "https://caper.chat/docs/api";
const OPENAPI_URL: &str = "https://caper.chat/api/openapi.json";
const LLMS_TXT_URL: &str = "https://caper.chat/api/llms.txt";
const DISCOVERY_LINKS: &str =
    "</api/openapi.json>; rel=\"service-desc\", </docs/api>; rel=\"service-doc\"";

#[derive(Deserialize)]
struct OpenApiDoc {
    info: OpenApiInfo,
    #[serde(default)]
    tags: Vec<OpenApiTag>,
    paths: indexmap_or_map::Paths,
}

mod indexmap_or_map {
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(transparent)]
    pub(super) struct Paths(pub(super) serde_json::Map<String, serde_json::Value>);
}

#[derive(Deserialize)]
struct OpenApiInfo {
    title: String,
    version: String,
    description: String,
}

#[derive(Deserialize)]
struct OpenApiTag {
    name: String,
    description: String,
}

#[derive(Deserialize)]
struct OpenApiOperation {
    #[serde(rename = "x-slug")]
    slug: String,
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    parameters: Vec<OpenApiParameter>,
    #[serde(default)]
    responses: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
struct OpenApiParameter {
    name: String,
    #[serde(rename = "in")]
    location: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    description: String,
    #[serde(default)]
    example: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiIndex {
    name: String,
    version: String,
    description: String,
    base_url: &'static str,
    docs_url: &'static str,
    open_api_url: &'static str,
    llms_txt_url: &'static str,
    authentication: &'static str,
    endpoints: Vec<ApiIndexEndpoint>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiIndexEndpoint {
    method: &'static str,
    path: String,
    tag: String,
    summary: String,
    docs_url: String,
    cache_control: String,
}

struct Catalog {
    index_json: String,
    llms_txt: String,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(build_catalog)
}

fn cache_control_for(operation: &OpenApiOperation) -> String {
    for status in ["200", "204"] {
        if let Some(value) = operation
            .responses
            .get(status)
            .and_then(|response| response.pointer("/headers/Cache-Control/schema/const"))
            .and_then(Value::as_str)
        {
            return value.to_owned();
        }
    }
    "no-store".to_owned()
}

fn example_curl_url(path: &str, params: &[OpenApiParameter]) -> String {
    let mut resolved = path.to_owned();
    let mut query_parts = Vec::new();
    for param in params {
        let sample = match &param.example {
            Some(Value::String(value)) => value.clone(),
            Some(value) => value.to_string(),
            None => continue,
        };
        if param.location == "path" {
            resolved = resolved.replace(&format!("{{{}}}", param.name), &sample);
        } else if param.location == "query" && param.required {
            query_parts.push(format!("{}={}", param.name, sample));
        }
    }
    if query_parts.is_empty() {
        format!("{BASE_URL}{resolved}")
    } else {
        format!("{BASE_URL}{resolved}?{}", query_parts.join("&"))
    }
}

fn build_catalog() -> Catalog {
    let doc: OpenApiDoc =
        serde_json::from_str(OPENAPI_JSON).expect("shared/api/openapi.json is valid");
    let mut endpoints = Vec::new();
    let mut detailed: Vec<(String, OpenApiOperation, String)> = Vec::new();

    for (path, item) in &doc.paths.0 {
        let Some(get_value) = item.get("get") else {
            continue;
        };
        let operation: OpenApiOperation =
            serde_json::from_value(get_value.clone()).expect("valid OpenAPI operation");
        let tag = operation
            .tags
            .first()
            .cloned()
            .unwrap_or_else(|| "General".to_owned());
        let cache_control = cache_control_for(&operation);
        let docs_url = format!("{DOCS_URL}/{}", operation.slug);
        endpoints.push(ApiIndexEndpoint {
            method: "GET",
            path: path.clone(),
            tag,
            summary: operation.summary.clone(),
            docs_url,
            cache_control: cache_control.clone(),
        });
        detailed.push((path.clone(), operation, cache_control));
    }

    let index = ApiIndex {
        name: doc.info.title.clone(),
        version: doc.info.version.clone(),
        description: doc.info.description.clone(),
        base_url: BASE_URL,
        docs_url: DOCS_URL,
        open_api_url: OPENAPI_URL,
        llms_txt_url: LLMS_TXT_URL,
        authentication: "none",
        endpoints,
    };
    let index_json = serde_json::to_string_pretty(&index).expect("ApiIndex serializes");

    let mut md = String::new();
    let _ = writeln!(md, "# {}\n", doc.info.title);
    let _ = writeln!(md, "> {}\n", doc.info.description);
    let _ = writeln!(md, "- Base URL: {BASE_URL} (also https://api.caper.chat)");
    let _ = writeln!(md, "- Human docs: {DOCS_URL}");
    let _ = writeln!(md, "- OpenAPI 3.1: {OPENAPI_URL}");
    let _ = writeln!(md, "- Site agent index: {BASE_URL}/llms.txt");
    let _ = writeln!(
        md,
        "- Authentication: None (read-only public endpoints; signed-in account and bot APIs are not public yet)\n"
    );

    let mut tag_order: Vec<(String, String)> = doc
        .tags
        .into_iter()
        .map(|tag| (tag.name, tag.description))
        .collect();
    for (_, op, _) in &detailed {
        let tag = op
            .tags
            .first()
            .cloned()
            .unwrap_or_else(|| "General".to_owned());
        if !tag_order.iter().any(|(name, _)| name == &tag) {
            tag_order.push((tag, String::new()));
        }
    }

    for (tag_name, tag_desc) in tag_order {
        let matching: Vec<&(String, OpenApiOperation, String)> = detailed
            .iter()
            .filter(|(_, op, _)| op.tags.first().map(String::as_str) == Some(tag_name.as_str()))
            .collect();
        if matching.is_empty() {
            continue;
        }
        let _ = writeln!(md, "## {tag_name}\n");
        if !tag_desc.is_empty() {
            let _ = writeln!(md, "{tag_desc}\n");
        }
        for (path, op, cache_control) in matching {
            let _ = writeln!(md, "### `GET {path}` — {}\n", op.summary);
            if !op.description.is_empty() {
                let _ = writeln!(md, "{}\n", op.description);
            }
            let _ = writeln!(md, "- Docs: {DOCS_URL}/{}", op.slug);
            let _ = writeln!(md, "- Cache: `{cache_control}`");
            if !op.parameters.is_empty() {
                let _ = writeln!(md, "- Parameters:");
                for param in &op.parameters {
                    let req = if param.required {
                        "required"
                    } else {
                        "optional"
                    };
                    let _ = writeln!(
                        md,
                        "  - `{}` ({}, {}): {}",
                        param.name, param.location, req, param.description
                    );
                }
            }
            let url = example_curl_url(path, &op.parameters);
            let _ = writeln!(md, "- Example: `curl -s \"{url}\"`\n");
        }
    }

    Catalog {
        index_json,
        llms_txt: md,
    }
}

#[derive(Deserialize, Default)]
struct IndexQuery {
    format: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Representation {
    Json,
    Markdown,
    OpenApi,
    HtmlRedirect,
}

fn parse_accept_quality(header: &str, target: &str) -> Option<u16> {
    let mut best: Option<u16> = None;
    for part in header.split(',') {
        let mut segments = part.split(';').map(str::trim);
        let Some(media_type) = segments.next() else {
            continue;
        };
        if !media_type.eq_ignore_ascii_case(target) {
            continue;
        }
        let mut quality: u16 = 1000;
        for param in segments {
            if let Some(raw) = param
                .strip_prefix("q=")
                .or_else(|| param.strip_prefix("Q="))
                && let Ok(parsed) = raw.trim().parse::<f32>()
                && parsed.is_finite()
            {
                quality = (parsed.clamp(0.0, 1.0) * 1000.0).round() as u16;
            }
        }
        if quality > 0 {
            best = Some(best.map_or(quality, |current| current.max(quality)));
        }
    }
    best
}

fn negotiate(headers: &HeaderMap, format: Option<&str>) -> Representation {
    if let Some(requested) = format.map(|value| value.trim().to_ascii_lowercase()) {
        return match requested.as_str() {
            "md" | "markdown" => Representation::Markdown,
            "openapi" | "spec" => Representation::OpenApi,
            "html" | "docs" => Representation::HtmlRedirect,
            _ => Representation::Json,
        };
    }
    let Some(accept) = headers.get(ACCEPT).and_then(|value| value.to_str().ok()) else {
        return Representation::Json;
    };
    let json_q = parse_accept_quality(accept, "application/json");
    let markdown_q = parse_accept_quality(accept, "text/markdown");
    let html_q = parse_accept_quality(accept, "text/html");

    if let Some(md) = markdown_q
        && md >= json_q.unwrap_or(0)
        && md >= html_q.unwrap_or(0)
    {
        return Representation::Markdown;
    }
    if let Some(html) = html_q
        && html > json_q.unwrap_or(0)
    {
        return Representation::HtmlRedirect;
    }
    Representation::Json
}

fn docs_location(headers: &HeaderMap) -> &'static str {
    let is_api_subdomain = headers
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| host.to_ascii_lowercase().starts_with("api."));
    if is_api_subdomain {
        DOCS_URL
    } else {
        DOCS_PATH
    }
}

async fn api_index(headers: HeaderMap, Query(query): Query<IndexQuery>) -> Response {
    let mut response = match negotiate(&headers, query.format.as_deref()) {
        Representation::HtmlRedirect => (
            StatusCode::SEE_OTHER,
            [(LOCATION, HeaderValue::from_static(docs_location(&headers)))],
        )
            .into_response(),
        Representation::Markdown => (
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/markdown; charset=utf-8"),
            )],
            catalog().llms_txt.as_str(),
        )
            .into_response(),
        Representation::OpenApi => (
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            )],
            OPENAPI_JSON,
        )
            .into_response(),
        Representation::Json => (
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            )],
            catalog().index_json.as_str(),
        )
            .into_response(),
    };
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static("Accept"));
    response
        .headers_mut()
        .insert(LINK, HeaderValue::from_static(DISCOVERY_LINKS));
    response
}

async fn openapi_spec() -> Response {
    (
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            ),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=300"),
            ),
        ],
        OPENAPI_JSON,
    )
        .into_response()
}

async fn llms_txt() -> Response {
    (
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=300"),
            ),
        ],
        catalog().llms_txt.as_str(),
    )
        .into_response()
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(api_index))
        .route("/api", get(api_index))
        .route("/api/", get(api_index))
        .route("/api/openapi.json", get(openapi_spec))
        .route("/api/llms.txt", get(llms_txt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppState, Cloudflare, Config, app};
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::sync::Arc;
    use tower::ServiceExt;

    fn test_state() -> AppState {
        AppState::new(Config::test(false), Arc::new(Cloudflare::new()))
    }

    #[tokio::test]
    async fn api_index_negotiates_json_markdown_and_browser_redirect() {
        let router = app(test_state());

        // Default / curl -> JSON discovery index
        let json_res = router
            .clone()
            .oneshot(
                Request::get("/api")
                    .header(ACCEPT, "*/*")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(json_res.status(), StatusCode::OK);
        assert_eq!(
            json_res.headers().get(CONTENT_TYPE),
            Some(&HeaderValue::from_static("application/json; charset=utf-8"))
        );
        assert_eq!(
            json_res.headers().get(VARY),
            Some(&HeaderValue::from_static("Accept"))
        );
        assert_eq!(
            json_res.headers().get(CACHE_CONTROL),
            Some(&HeaderValue::from_static("no-store"))
        );
        let body: Value =
            serde_json::from_slice(&to_bytes(json_res.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["docsUrl"], DOCS_URL);
        assert_eq!(body["openApiUrl"], OPENAPI_URL);
        assert_eq!(body["authentication"], "none");
        assert!(
            body["endpoints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["path"] == "/api/limits")
        );

        // Browser navigation (even cross-site) -> 303 redirect to /docs/api
        let html_res = router
            .clone()
            .oneshot(
                Request::get("/api")
                    .header(
                        ACCEPT,
                        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    )
                    .header("sec-fetch-site", "cross-site")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(html_res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            html_res.headers().get(LOCATION),
            Some(&HeaderValue::from_static("/docs/api"))
        );

        // Direct api.caper.chat host redirects to canonical https://caper.chat/docs/api
        let subdomain_res = router
            .clone()
            .oneshot(
                Request::get("/")
                    .header(HOST, "api.caper.chat")
                    .header(ACCEPT, "text/html")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(subdomain_res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            subdomain_res.headers().get(LOCATION),
            Some(&HeaderValue::from_static("https://caper.chat/docs/api"))
        );

        // Explicit Markdown Accept or ?format=md -> Markdown summary
        let md_res = router
            .clone()
            .oneshot(
                Request::get("/api/")
                    .header(ACCEPT, "text/markdown, text/html;q=0.8")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(md_res.status(), StatusCode::OK);
        assert_eq!(
            md_res.headers().get(CONTENT_TYPE),
            Some(&HeaderValue::from_static("text/markdown; charset=utf-8"))
        );
        let md_text = String::from_utf8(
            to_bytes(md_res.into_body(), 64 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(md_text.contains("# Caper API"));
        assert!(md_text.contains("`GET /api/limits`"));
        assert!(md_text.contains("https://caper.chat/docs/api/limits"));

        // Explicit JSON preferred over HTML -> JSON
        let weighted_res = router
            .oneshot(
                Request::get("/api")
                    .header(ACCEPT, "application/json, text/html;q=0.5")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(weighted_res.status(), StatusCode::OK);
        assert_eq!(
            weighted_res.headers().get(CONTENT_TYPE),
            Some(&HeaderValue::from_static("application/json; charset=utf-8"))
        );
    }

    #[tokio::test]
    async fn openapi_and_llms_txt_are_cacheable_and_cross_site_safe() {
        let router = app(test_state());

        let spec_res = router
            .clone()
            .oneshot(
                Request::get("/api/openapi.json")
                    .header("sec-fetch-site", "cross-site")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(spec_res.status(), StatusCode::OK);
        assert_eq!(
            spec_res.headers().get(CACHE_CONTROL),
            Some(&HeaderValue::from_static("public, max-age=300"))
        );
        let parsed: Value =
            serde_json::from_slice(&to_bytes(spec_res.into_body(), 256 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(parsed["openapi"], "3.1.0");

        let llms_res = router
            .oneshot(
                Request::get("/api/llms.txt")
                    .header("sec-fetch-site", "cross-site")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(llms_res.status(), StatusCode::OK);
        assert_eq!(
            llms_res.headers().get(CONTENT_TYPE),
            Some(&HeaderValue::from_static("text/plain; charset=utf-8"))
        );
        assert_eq!(
            llms_res.headers().get(CACHE_CONTROL),
            Some(&HeaderValue::from_static("public, max-age=300"))
        );
    }

    #[tokio::test]
    async fn every_documented_openapi_route_is_mounted_in_router() {
        let doc: Value = serde_json::from_str(OPENAPI_JSON).expect("valid openapi.json");
        assert_eq!(doc["openapi"], "3.1.0");
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(!paths.is_empty());

        let router = app(test_state());
        let mut seen_slugs = std::collections::HashSet::new();
        for (path, item) in paths {
            assert!(
                path == "/api" || path.starts_with("/api/"),
                "documented path must live under /api: {path}"
            );
            let get_op = item
                .get("get")
                .unwrap_or_else(|| panic!("expected GET operation on {path}"));
            let slug = get_op["x-slug"]
                .as_str()
                .unwrap_or_else(|| panic!("missing x-slug on {path}"));
            assert!(
                !slug.is_empty()
                    && slug
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "invalid x-slug '{slug}' on {path}"
            );
            assert!(
                seen_slugs.insert(slug.to_owned()),
                "duplicate x-slug '{slug}' in openapi.json"
            );
            assert!(
                get_op["operationId"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "missing operationId on {path}"
            );
            assert!(
                get_op["summary"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "missing summary on {path}"
            );

            // Substitute example path params so Axum routes to the handler rather than 404ing.
            let uri = path.replace("{code}", "caper");
            let response = router
                .clone()
                .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_ne!(
                response.status(),
                StatusCode::NOT_FOUND,
                "documented route {path} (requested {uri}) returned 404"
            );
            assert_ne!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "documented route {path} (requested {uri}) returned 405"
            );
        }
    }
}
