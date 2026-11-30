use super::*;
use std::io::Write;
use tower::ServiceExt;

#[derive(Clone)]
struct LogWriter(Option<Arc<std::sync::Mutex<Vec<u8>>>>);
impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(buffer) = &self.0 {
            buffer.lock().unwrap().extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn http_logs_include_route_status_and_numeric_timing_but_not_request_secrets() {
    let buffer = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = buffer.clone();
    let test_thread = std::thread::current().id();
    // Match production's process-lifetime subscriber. Callsite interest is
    // shared with parallel router tests; capture only this current-thread runtime.
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(move || {
            LogWriter((std::thread::current().id() == test_thread).then(|| writer.clone()))
        })
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let state = AppState::new(Config::test(false), Arc::new(Cloudflare::new()));
    let request = axum::http::Request::builder()
        .uri("/api/media/status?token=SECRET_QUERY")
        .header("authorization", "Bearer SECRET_HEADER")
        .header("x-caper-client", "android/2026.11.19.3")
        .body(axum::body::Body::from("SECRET_BODY"))
        .unwrap();
    let response = test_app(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    // A client label that isn't platform/version never reaches the logs.
    let request = axum::http::Request::builder()
        .uri("/api/media/status")
        .header("x-caper-client", "web/SECRET label")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = test_app(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    // Kubernetes probes each pod every few seconds: only a failing probe is logged.
    let probe = |path: &'static str| {
        let app = test_app(state.clone());
        async move {
            let request = axum::http::Request::builder()
                .uri(path)
                .body(axum::body::Body::empty())
                .unwrap();
            app.oneshot(request).await.unwrap().status()
        }
    };
    assert_eq!(probe("/health").await, StatusCode::NO_CONTENT);
    assert_eq!(probe("/readyz").await, StatusCode::NO_CONTENT);
    state.begin_shutdown();
    assert_eq!(probe("/readyz").await, StatusCode::SERVICE_UNAVAILABLE);
    let text = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
    assert!(!text.contains("SECRET"));
    let responses: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|value| value["fields"]["event_name"] == "http_response")
        .collect();
    let logged: Vec<_> = responses
        .iter()
        .map(|event| {
            (
                event["span"]["http_route"].as_str().unwrap(),
                &event["fields"]["status"],
            )
        })
        .collect();
    assert_eq!(
        logged,
        [
            ("/api/media/status", &json!(200)),
            ("/api/media/status", &json!(200)),
            ("/readyz", &json!(503))
        ]
    );
    assert_eq!(responses[1]["span"]["client"], "unknown");
    let event = &responses[0];
    assert_eq!(event["span"]["http_route"], "/api/media/status");
    assert_eq!(event["span"]["http_method"], "GET");
    assert!(event["span"]["request_id"].as_str().is_some());
    assert_eq!(event["span"]["client"], "android/2026.11.19.3");
    assert_eq!(event["fields"]["status"], 200);
    assert!(event["fields"]["duration_ms"].is_number());
}
