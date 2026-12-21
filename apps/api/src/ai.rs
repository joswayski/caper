//! AI provider calls through one OpenAI-compatible gateway (OpenRouter by
//! default), or directly to the Gemini API for model names without a vendor
//! prefix. Features ask for a task; which models serve it is configuration,
//! so trying a newer model is an environment change, not a code change.
//! Every attempt is returned as a [`Call`] so callers can record it.
use crate::environment::RuntimeEnvironment;
use base64::Engine;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
const DEFAULT_GOOGLE_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Tried in order: a later model only runs when an earlier one fails.
const DEFAULT_TRANSCRIBE_MODELS: &str = "microsoft/mai-transcribe-2.5,elevenlabs/scribe-v2";
const DEFAULT_OPENROUTER_EMBED_MODELS: &str = "google/gemini-embedding-2";
const DEFAULT_GOOGLE_EMBED_MODELS: &str = "gemini-embedding-2";
pub(crate) const DEFAULT_EMBED_DIMS: usize = 768;
const MIN_EMBED_DIMS: usize = 128;
const MAX_EMBED_DIMS: usize = 3072;
const TIMEOUT: Duration = Duration::from_secs(180);
/// Bounds what is kept from a provider body that is not JSON.
const MAX_ERROR_TEXT: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmbedProvider {
    OpenRouter,
    Google,
}

impl EmbedProvider {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter",
            Self::Google => "google",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Embedder {
    http: reqwest::Client,
    provider: EmbedProvider,
    base_url: String,
    api_key: String,
    models: Vec<String>,
    dimensions: usize,
}

impl Embedder {
    /// Configurable multimodal embedder.
    /// - `AI_EMBED_PROVIDER`: `openrouter` (default) or `google`
    /// - `AI_EMBED_MODEL` / `AI_EMBED_MODELS`: comma-separated fallback list
    /// - `AI_EMBED_DIMS`: output dimensions (default 768)
    /// - `AI_EMBED_BASE_URL`: optional gateway override
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Self>, String> {
        let provider = match environment
            .get("AI_EMBED_PROVIDER")
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .as_deref()
        {
            None | Some("openrouter") => EmbedProvider::OpenRouter,
            Some("google") | Some("gemini") => EmbedProvider::Google,
            Some(_) => return Err("AI_EMBED_PROVIDER must be 'openrouter' or 'google'".into()),
        };

        let api_key = match provider {
            EmbedProvider::OpenRouter => environment
                .get("AI_EMBED_API_KEY")
                .or_else(|| environment.get("OPENROUTER_API_KEY")),
            EmbedProvider::Google => environment
                .get("AI_EMBED_API_KEY")
                .or_else(|| environment.get("GEMINI_API_KEY"))
                .or_else(|| environment.get("GOOGLE_API_KEY")),
        }
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());

        let Some(api_key) = api_key else {
            return Ok(None);
        };

        let base_url = environment
            .get("AI_EMBED_BASE_URL")
            .or_else(|| match provider {
                EmbedProvider::OpenRouter => environment.get("AI_BASE_URL"),
                EmbedProvider::Google => None,
            })
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| match provider {
                EmbedProvider::OpenRouter => DEFAULT_BASE_URL.into(),
                EmbedProvider::Google => DEFAULT_GOOGLE_BASE_URL.into(),
            });
        if !base_url.starts_with("https://") && !loopback(&base_url) {
            return Err("AI_EMBED_BASE_URL must use https".into());
        }

        let configured_models = environment
            .get("AI_EMBED_MODELS")
            .or_else(|| environment.get("AI_EMBED_MODEL"))
            .unwrap_or_default();
        let mut model_list = models(&configured_models);
        if model_list.is_empty() {
            model_list = models(match provider {
                EmbedProvider::OpenRouter => DEFAULT_OPENROUTER_EMBED_MODELS,
                EmbedProvider::Google => DEFAULT_GOOGLE_EMBED_MODELS,
            });
        }

        let dimensions = match environment.get("AI_EMBED_DIMS") {
            None => DEFAULT_EMBED_DIMS,
            Some(value) if value.trim().is_empty() => DEFAULT_EMBED_DIMS,
            Some(value) => value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&d| (MIN_EMBED_DIMS..=MAX_EMBED_DIMS).contains(&d))
                .ok_or("AI_EMBED_DIMS must be an integer between 128 and 3072")?,
        };

        Ok(Some(Self::new(
            provider, base_url, api_key, model_list, dimensions,
        )))
    }

    pub(crate) fn new(
        provider: EmbedProvider,
        base_url: String,
        api_key: String,
        models: Vec<String>,
        dimensions: usize,
    ) -> Self {
        Self {
            http: crate::http_client_builder()
                .timeout(Duration::from_secs(60))
                .user_agent("caper-api")
                .build()
                .expect("valid embed HTTP client"),
            provider,
            base_url,
            api_key,
            models,
            dimensions,
        }
    }

    pub(crate) fn provider(&self) -> EmbedProvider {
        self.provider
    }

    pub(crate) fn primary_model(&self) -> &str {
        self.models.first().map(String::as_str).unwrap_or("")
    }

    pub(crate) fn dimensions(&self) -> usize {
        self.dimensions
    }

    /// Generates an L2-normalized embedding for text (query or document).
    pub(crate) async fn embed_text(
        &self,
        text: &str,
        is_query: bool,
        source: Value,
    ) -> (Option<Vec<f32>>, Vec<Call>) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return (None, Vec::new());
        }
        let clipped: String = trimmed.chars().take(16_000).collect();
        let mut calls = Vec::new();
        for model in &self.models {
            let (vec, call) = match self.provider {
                EmbedProvider::OpenRouter => {
                    let body = json!({
                        "model": model,
                        "input": clipped,
                        "dimensions": self.dimensions,
                        "encoding_format": "float",
                    });
                    let logged = json!({
                        "model": model,
                        "kind": if is_query { "query_text" } else { "doc_text" },
                        "chars": clipped.chars().count(),
                        "dimensions": self.dimensions,
                        "source": source,
                    });
                    self.post_openrouter_embed(model, &body, logged).await
                }
                EmbedProvider::Google => {
                    let task_type = if is_query {
                        "RETRIEVAL_QUERY"
                    } else {
                        "RETRIEVAL_DOCUMENT"
                    };
                    let body = json!({
                        "model": google_model_name(model),
                        "content": { "parts": [{ "text": clipped }] },
                        "taskType": task_type,
                        "outputDimensionality": self.dimensions,
                    });
                    let logged = json!({
                        "model": model,
                        "kind": if is_query { "query_text" } else { "doc_text" },
                        "chars": clipped.chars().count(),
                        "dimensions": self.dimensions,
                        "source": source,
                    });
                    self.post_google_embed(model, &body, logged).await
                }
            };
            calls.push(call);
            if let Some(vec) = vec {
                return (Some(vec), calls);
            }
        }
        (None, calls)
    }

    /// Generates a multimodal embedding for binary media (images, GIFs, PDFs,
    /// audio, or short video) in the same shared vector space as text queries.
    pub(crate) async fn embed_media(
        &self,
        bytes: &[u8],
        content_type: &str,
        hint: Option<&str>,
        source: Value,
    ) -> (Option<Vec<f32>>, Vec<Call>) {
        if bytes.is_empty() {
            return (None, Vec::new());
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let hint_text = hint.map(str::trim).filter(|v| !v.is_empty());
        let mut calls = Vec::new();
        for model in &self.models {
            let (vec, call) = match self.provider {
                EmbedProvider::OpenRouter => {
                    let data_url = format!("data:{content_type};base64,{encoded}");
                    let mut parts = Vec::new();
                    if let Some(text) = hint_text {
                        parts.push(json!({ "type": "text", "text": text }));
                    }
                    if content_type.starts_with("image/") {
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": { "url": data_url },
                        }));
                    } else {
                        parts.push(json!({
                            "type": "file",
                            "file": {
                                "filename": hint_text.unwrap_or("attachment"),
                                "file_data": data_url,
                            },
                        }));
                    }
                    let body = json!({
                        "model": model,
                        "input": [{ "content": parts }],
                        "dimensions": self.dimensions,
                        "encoding_format": "float",
                    });
                    let logged = json!({
                        "model": model,
                        "kind": "media",
                        "content_type": content_type,
                        "bytes": bytes.len(),
                        "dimensions": self.dimensions,
                        "source": source,
                    });
                    self.post_openrouter_embed(model, &body, logged).await
                }
                EmbedProvider::Google => {
                    let mut parts = Vec::new();
                    if let Some(text) = hint_text {
                        parts.push(json!({ "text": text }));
                    }
                    parts.push(json!({
                        "inline_data": {
                            "mime_type": content_type,
                            "data": encoded,
                        }
                    }));
                    let body = json!({
                        "model": google_model_name(model),
                        "content": { "parts": parts },
                        "taskType": "RETRIEVAL_DOCUMENT",
                        "outputDimensionality": self.dimensions,
                    });
                    let logged = json!({
                        "model": model,
                        "kind": "media",
                        "content_type": content_type,
                        "bytes": bytes.len(),
                        "dimensions": self.dimensions,
                        "source": source,
                    });
                    self.post_google_embed(model, &body, logged).await
                }
            };
            calls.push(call);
            if let Some(vec) = vec {
                return (Some(vec), calls);
            }
        }
        (None, calls)
    }

    async fn post_openrouter_embed(
        &self,
        model: &str,
        body: &Value,
        input: Value,
    ) -> (Option<Vec<f32>>, Call) {
        let started = Instant::now();
        let response = self
            .http
            .post(format!("{}/embeddings", self.base_url))
            .bearer_auth(&self.api_key)
            .header("X-Title", "Caper")
            .json(body)
            .send()
            .await;
        self.finish_embed_call(model, input, started, response, extract_openrouter_vector)
            .await
    }

    async fn post_google_embed(
        &self,
        model: &str,
        body: &Value,
        input: Value,
    ) -> (Option<Vec<f32>>, Call) {
        let started = Instant::now();
        let short_model = model.strip_prefix("google/").unwrap_or(model);
        let short_model = short_model.strip_prefix("models/").unwrap_or(short_model);
        let url = format!("{}/models/{short_model}:embedContent", self.base_url);
        let response = self
            .http
            .post(url)
            .header("x-goog-api-key", &self.api_key)
            .json(body)
            .send()
            .await;
        self.finish_embed_call(model, input, started, response, extract_google_vector)
            .await
    }

    async fn finish_embed_call(
        &self,
        model: &str,
        input: Value,
        started: Instant,
        response: Result<reqwest::Response, reqwest::Error>,
        extract: fn(&Value) -> Option<Vec<f32>>,
    ) -> (Option<Vec<f32>>, Call) {
        let mut call = Call {
            model: model.into(),
            succeeded: false,
            http_status: None,
            latency_ms: 0,
            input,
            output: None,
            error: None,
            cost_usd: None,
        };
        let mut vector = None;
        match response {
            Err(error) => {
                call.error = Some(if error.is_timeout() {
                    "timed out".into()
                } else {
                    "request failed".into()
                });
            }
            Ok(response) => {
                let status = response.status();
                call.http_status = Some(status.as_u16());
                // Allow slightly larger JSON for float embedding arrays.
                match read_body_limited(response, 4 * 1024 * 1024).await {
                    Err(error) => call.error = Some(error.into()),
                    Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                        Ok(value) => {
                            call.cost_usd = value
                                .pointer("/usage/cost")
                                .and_then(Value::as_f64)
                                .filter(|v| v.is_finite() && *v >= 0.0);
                            if !status.is_success() {
                                call.error = Some(
                                    value
                                        .pointer("/error/message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("provider error")
                                        .chars()
                                        .take(MAX_ERROR_TEXT)
                                        .collect(),
                                );
                                call.output = Some(value);
                            } else if let Some(mut v) = extract(&value) {
                                if v.len() > self.dimensions {
                                    v.truncate(self.dimensions);
                                }
                                if v.len() == self.dimensions && l2_normalize(&mut v) {
                                    call.succeeded = true;
                                    call.output = Some(json!({
                                        "dimensions": v.len(),
                                        "usage": value.get("usage").cloned().unwrap_or(Value::Null),
                                    }));
                                    vector = Some(v);
                                } else {
                                    call.error = Some(format!(
                                        "invalid embedding length {} (expected {})",
                                        v.len(),
                                        self.dimensions
                                    ));
                                }
                            } else {
                                call.error = Some("response had no embedding".into());
                            }
                        }
                        Err(_) => {
                            call.error = Some(
                                String::from_utf8_lossy(&bytes)
                                    .chars()
                                    .take(MAX_ERROR_TEXT)
                                    .collect(),
                            );
                        }
                    },
                }
            }
        }
        call.latency_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
        (vector, call)
    }
}

fn google_model_name(model: &str) -> String {
    let bare = model.strip_prefix("google/").unwrap_or(model);
    if bare.starts_with("models/") {
        bare.to_owned()
    } else {
        format!("models/{bare}")
    }
}

fn extract_openrouter_vector(value: &Value) -> Option<Vec<f32>> {
    let arr = value.pointer("/data/0/embedding")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let v = item.as_f64()? as f32;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
    }
    Some(out)
}

fn extract_google_vector(value: &Value) -> Option<Vec<f32>> {
    let arr = value.pointer("/embedding/values")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let v = item.as_f64()? as f32;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
    }
    Some(out)
}

pub(crate) fn l2_normalize(vec: &mut [f32]) -> bool {
    let norm_sq: f64 = vec.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
    if !norm_sq.is_finite() || norm_sq <= 0.0 {
        return false;
    }
    let inv = (1.0 / norm_sq.sqrt()) as f32;
    for v in vec.iter_mut() {
        *v *= inv;
    }
    true
}

#[derive(Clone)]
pub(crate) struct Ai {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    /// Gemini API base URL and key, used for models without a vendor prefix.
    google: Option<(String, String)>,
    transcribe_models: Vec<String>,
}

/// One provider request, as recorded in `ai_calls`.
#[derive(Debug)]
pub(crate) struct Call {
    pub model: String,
    pub succeeded: bool,
    pub http_status: Option<u16>,
    pub latency_ms: i32,
    /// The request with inline media replaced by a description of it.
    pub input: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub cost_usd: Option<f64>,
}

/// Maximum AI provider response body buffered into memory (1 MiB).
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

#[derive(serde::Serialize)]
struct TranscribeBody<'a> {
    model: &'a str,
    input_audio: TranscribeAudio<'a>,
}

#[derive(serde::Serialize)]
struct TranscribeAudio<'a> {
    data: &'a str,
    format: &'a str,
}

async fn read_body_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "response body failed")? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err("response body too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl Ai {
    /// Enabled by `OPENROUTER_API_KEY`. `AI_BASE_URL` points at another
    /// OpenAI-compatible gateway; `AI_TRANSCRIBE_MODELS` is a comma-separated
    /// list in fallback order. Models without a vendor prefix (such as
    /// `gemini-transcribe-1`) call the Gemini API with `GEMINI_API_KEY`.
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Self>, String> {
        let Some(api_key) = environment
            .get("OPENROUTER_API_KEY")
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
        else {
            return Ok(None);
        };
        let base_url = environment
            .get("AI_BASE_URL")
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.into());
        if !base_url.starts_with("https://") && !loopback(&base_url) {
            return Err("AI_BASE_URL must use https".into());
        }
        let transcribe_models =
            models(&environment.get("AI_TRANSCRIBE_MODELS").unwrap_or_default());
        let mut ai = Self::new(base_url, api_key, transcribe_models);
        if let Some(key) = environment
            .get("GEMINI_API_KEY")
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
        {
            ai = ai.with_google(DEFAULT_GOOGLE_BASE_URL.into(), key);
        }
        Ok(Some(ai))
    }

    pub(crate) fn with_google(mut self, base_url: String, api_key: String) -> Self {
        self.google = Some((base_url, api_key));
        self
    }

    pub(crate) fn new(base_url: String, api_key: String, transcribe_models: Vec<String>) -> Self {
        let transcribe_models = if transcribe_models.is_empty() {
            models(DEFAULT_TRANSCRIBE_MODELS)
        } else {
            transcribe_models
        };
        Self {
            http: crate::http_client_builder()
                .timeout(TIMEOUT)
                .user_agent("caper-api")
                .build()
                .expect("valid AI HTTP client"),
            base_url,
            api_key,
            google: None,
            transcribe_models,
        }
    }

    /// Speech to text with each configured model in turn until one succeeds.
    /// `source` describes the audio for the call log in place of its bytes.
    pub(crate) async fn transcribe(
        &self,
        audio: &[u8],
        format: &str,
        source: Value,
    ) -> (Option<String>, Vec<Call>) {
        let data = base64::engine::general_purpose::STANDARD.encode(audio);
        let mut calls = Vec::new();
        for model in &self.transcribe_models {
            let logged = json!({
                "model": model,
                "input_audio": {"format": format, "bytes": audio.len(), "source": source},
            });
            let call = if model.contains('/') {
                let body = TranscribeBody {
                    model,
                    input_audio: TranscribeAudio {
                        data: &data,
                        format,
                    },
                };
                let request = self
                    .http
                    .post(format!("{}/audio/transcriptions", self.base_url))
                    .bearer_auth(&self.api_key)
                    .header("X-Title", "Caper");
                self.post(request, model, &body, logged).await
            } else if let Some((base_url, key)) = &self.google {
                // Gemini Transcribe takes the audio as inline data and answers
                // in candidate parts; the default VERBATIM mode never applies
                // spoken edits to the words.
                let body = json!({
                    "contents": [{"parts": [{"inlineData": {
                        "mimeType": format!("audio/{format}"),
                        "data": data,
                    }}]}],
                });
                let request = self
                    .http
                    .post(format!("{base_url}/models/{model}:generateContent"))
                    .header("x-goog-api-key", key);
                let mut call = self.post(request, model, &body, logged).await;
                // Keep the OpenAI-compatible `{"text": …}` shape, so call logs
                // read alike and dictation can replace the words with their length.
                if call.succeeded
                    && let Some(output) = &call.output
                {
                    call.output = Some(json!({
                        "text": transcript_text(output),
                        "usage": output.get("usageMetadata"),
                    }));
                }
                call
            } else {
                Call {
                    model: model.clone(),
                    succeeded: false,
                    http_status: None,
                    latency_ms: 0,
                    input: logged,
                    output: None,
                    error: Some("GEMINI_API_KEY is not set".into()),
                    cost_usd: None,
                }
            };
            let text = call
                .succeeded
                .then(|| transcript_text(call.output.as_ref()?))
                .flatten();
            calls.push(call);
            if let Some(text) = text {
                return (Some(text), calls);
            }
            if let Some(last) = calls.last_mut() {
                // A 2xx body without text counts as a failure for fallback.
                if last.succeeded {
                    last.succeeded = false;
                    last.error = Some("response had no text".into());
                }
            }
        }
        (None, calls)
    }

    async fn post<B: serde::Serialize + ?Sized>(
        &self,
        request: reqwest::RequestBuilder,
        model: &str,
        body: &B,
        input: Value,
    ) -> Call {
        let started = Instant::now();
        let response = request.json(body).send().await;
        let mut call = Call {
            model: model.into(),
            succeeded: false,
            http_status: None,
            latency_ms: 0,
            input,
            output: None,
            error: None,
            cost_usd: None,
        };
        match response {
            Err(error) => {
                call.error = Some(if error.is_timeout() {
                    "timed out".into()
                } else {
                    "request failed".into()
                });
            }
            Ok(response) => {
                let status = response.status();
                call.http_status = Some(status.as_u16());
                match read_body_limited(response, MAX_RESPONSE_BYTES).await {
                    Err(error) => call.error = Some(error.into()),
                    Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                        Ok(value) => {
                            call.cost_usd = value
                                .pointer("/usage/cost")
                                .and_then(Value::as_f64)
                                .filter(|v| v.is_finite() && *v >= 0.0);
                            if !status.is_success() {
                                call.error = Some(
                                    value
                                        .pointer("/error/message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("provider error")
                                        .chars()
                                        .take(MAX_ERROR_TEXT)
                                        .collect(),
                                );
                            }
                            call.output = Some(value);
                            call.succeeded = status.is_success();
                        }
                        Err(_) => {
                            call.error = Some(
                                String::from_utf8_lossy(&bytes)
                                    .chars()
                                    .take(MAX_ERROR_TEXT)
                                    .collect(),
                            );
                        }
                    },
                }
            }
        }
        call.latency_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
        call
    }
}

/// The transcript from an OpenAI-compatible `{"text": …}` body, or from the
/// Gemini API's candidate parts, which split speaker turns and language
/// switches without spaces between them.
fn transcript_text(output: &Value) -> Option<String> {
    if let Some(text) = output.get("text").and_then(Value::as_str) {
        return Some(text.to_owned());
    }
    let parts = output.pointer("/candidates/0/content/parts")?.as_array()?;
    let text = parts
        .iter()
        .filter_map(|part| {
            part.pointer("/audioTranscription/text")
                .or_else(|| part.get("text"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

fn models(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

fn loopback(value: &str) -> bool {
    ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    }

    #[test]
    fn models_are_trimmed_and_default_when_unset() {
        assert_eq!(models(" a/b , ,c/d,"), vec!["a/b", "c/d"]);
        let ai = Ai::new("http://127.0.0.1:1".into(), "k".into(), Vec::new());
        assert_eq!(
            ai.transcribe_models,
            vec!["microsoft/mai-transcribe-2.5", "elevenlabs/scribe-v2"]
        );
    }

    #[tokio::test]
    async fn transcription_falls_back_and_logs_every_call_without_audio() {
        let base = serve(Router::new().route(
            "/audio/transcriptions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["input_audio"]["format"], "flac");
                assert_eq!(body["input_audio"]["data"], "AQID");
                if body["model"] == "first/model" {
                    (
                        axum::http::StatusCode::BAD_GATEWAY,
                        Json(json!({"error": {"code": 502, "message": "upstream failed"}})),
                    )
                } else {
                    (
                        axum::http::StatusCode::OK,
                        Json(json!({"text": "hello there", "usage": {"seconds": 1.5, "cost": 0.0001}})),
                    )
                }
            }),
        ))
        .await;
        let ai = Ai::new(
            base,
            "key".into(),
            vec!["first/model".into(), "second/model".into()],
        );
        let (text, calls) = ai
            .transcribe(&[1, 2, 3], "flac", json!({"asset": "abc"}))
            .await;
        assert_eq!(text.as_deref(), Some("hello there"));
        assert_eq!(calls.len(), 2);
        assert!(!calls[0].succeeded);
        assert_eq!(calls[0].http_status, Some(502));
        assert_eq!(calls[0].error.as_deref(), Some("upstream failed"));
        assert!(calls[1].succeeded);
        assert_eq!(calls[1].cost_usd, Some(0.0001));
        // The log keeps the request shape and source, never the audio itself.
        assert_eq!(calls[1].input["input_audio"]["bytes"], 3);
        assert_eq!(calls[1].input["input_audio"]["source"]["asset"], "abc");
        assert!(calls[1].input["input_audio"].get("data").is_none());
    }

    #[tokio::test]
    async fn models_without_a_vendor_go_to_gemini_and_fall_back_to_the_gateway() {
        let base = serve(
            Router::new()
                .route(
                    "/models/gemini-transcribe-1:generateContent",
                    post(
                        |headers: axum::http::HeaderMap, Json(body): Json<Value>| async move {
                            assert_eq!(headers["x-goog-api-key"], "goog");
                            let audio = &body["contents"][0]["parts"][0]["inlineData"];
                            assert_eq!(audio["mimeType"], "audio/wav");
                            assert_eq!(audio["data"], "AQID");
                            // Code-switched speech comes back as parts with no space between.
                            Json(json!({
                                "candidates": [{"content": {"parts": [
                                    {"text": "Hola,", "audioTranscription": {"text": "Hola,", "languageCode": "es"}},
                                    {"text": "how are you", "audioTranscription": {"text": "how are you", "languageCode": "en"}},
                                ]}}],
                                "usageMetadata": {"promptTokenCount": 25},
                            }))
                        },
                    ),
                )
                .route(
                    "/audio/transcriptions",
                    post(|| async { Json(json!({"text": "from the gateway"})) }),
                ),
        )
        .await;
        let models = vec!["gemini-transcribe-1".into(), "second/model".into()];

        let ai = Ai::new(base.clone(), "key".into(), models.clone())
            .with_google(base.clone(), "goog".into());
        let (text, calls) = ai.transcribe(&[1, 2, 3], "wav", Value::Null).await;
        assert_eq!(text.as_deref(), Some("Hola, how are you"));
        assert_eq!(calls.len(), 1);
        // Logged like a gateway answer, so dictation can replace the words.
        assert_eq!(
            calls[0].output,
            Some(json!({"text": "Hola, how are you", "usage": {"promptTokenCount": 25}}))
        );

        let without_key = Ai::new(base, "key".into(), models);
        let (text, calls) = without_key.transcribe(&[1, 2, 3], "wav", Value::Null).await;
        assert_eq!(text.as_deref(), Some("from the gateway"));
        assert_eq!(calls[0].error.as_deref(), Some("GEMINI_API_KEY is not set"));
        assert!(calls[1].succeeded);
    }

    #[tokio::test]
    async fn a_body_without_text_is_a_failure() {
        let base = serve(Router::new().route(
            "/audio/transcriptions",
            post(|| async { Json(json!({"usage": {}})) }),
        ))
        .await;
        let ai = Ai::new(base, "key".into(), vec!["only/model".into()]);
        let (text, calls) = ai.transcribe(&[0], "flac", Value::Null).await;
        assert!(text.is_none());
        assert!(!calls[0].succeeded);
        assert_eq!(calls[0].error.as_deref(), Some("response had no text"));
    }

    #[tokio::test]
    async fn oversized_provider_response_is_rejected() {
        let base = serve(Router::new().route(
            "/audio/transcriptions",
            post(|| async { "a".repeat(MAX_RESPONSE_BYTES + 1) }),
        ))
        .await;
        let ai = Ai::new(base, "key".into(), vec!["only/model".into()]);
        let (text, calls) = ai.transcribe(&[0], "flac", Value::Null).await;
        assert!(text.is_none());
        assert!(!calls[0].succeeded);
        assert_eq!(calls[0].error.as_deref(), Some("response body too large"));
    }

    #[tokio::test]
    async fn openrouter_multimodal_embedder_normalizes_vectors() {
        let base = serve(Router::new().route(
            "/embeddings",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["model"], "google/gemini-embedding-2");
                assert_eq!(body["dimensions"], 4);
                Json(json!({
                    "data": [{ "embedding": [3.0, 4.0, 0.0, 0.0] }],
                    "usage": { "cost": 0.00001 }
                }))
            }),
        ))
        .await;
        let embedder = Embedder::new(
            EmbedProvider::OpenRouter,
            base,
            "k".into(),
            vec!["google/gemini-embedding-2".into()],
            4,
        );
        let (vec, calls) = embedder
            .embed_media(
                b"img",
                "image/jpeg",
                Some("red car.jpg"),
                json!({"asset": "a1"}),
            )
            .await;
        let vec = vec.expect("expected embedding");
        assert_eq!(vec.len(), 4);
        assert!((vec[0] - 0.6).abs() < 1e-5);
        assert!((vec[1] - 0.8).abs() < 1e-5);
        assert!(calls[0].succeeded);
        assert_eq!(calls[0].input["bytes"], 3);
    }

    #[tokio::test]
    async fn google_direct_embedder_posts_inline_data_and_normalizes() {
        let base = serve(Router::new().route(
            "/models/gemini-embedding-2:embedContent",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["outputDimensionality"], 4);
                assert_eq!(body["taskType"], "RETRIEVAL_QUERY");
                Json(json!({
                    "embedding": { "values": [0.0, 3.0, 4.0, 0.0] }
                }))
            }),
        ))
        .await;
        let embedder = Embedder::new(
            EmbedProvider::Google,
            base,
            "goog-key".into(),
            vec!["gemini-embedding-2".into()],
            4,
        );
        let (vec, calls) = embedder.embed_text("red car", true, Value::Null).await;
        let vec = vec.expect("expected google embedding");
        assert!((vec[1] - 0.6).abs() < 1e-5);
        assert!((vec[2] - 0.8).abs() < 1e-5);
        assert!(calls[0].succeeded);
    }
}
