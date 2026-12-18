//! A loopback HTTP endpoint that lets the bundled FFmpeg (built without TLS)
//! stream a signed CDN URL for the player. Each request is forwarded with its
//! `Range`, so seeking reads only what it needs, through the app's own TLS.
//!
//! Only 127.0.0.1 is bound, and a route is an unguessable token mapped to one
//! URL, so other local programs cannot use it to reach arbitrary hosts.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Request heads larger than this are refused.
const MAX_HEAD_BYTES: usize = 16 * 1024;
/// Connections served at once, each on its own thread. FFmpeg holds one per
/// playing video; more are refused rather than each taking a thread.
const MAX_CONNECTIONS: usize = 8;
/// Largest single media file held in the loopback byte cache (16 MiB).
const MAX_CACHE_ENTRY_BYTES: usize = 16 * 1024 * 1024;
/// Total LRU budget across all cached media files (48 MiB).
const MAX_CACHE_TOTAL_BYTES: usize = 48 * 1024 * 1024;

struct CachedMedia {
    content_type: Option<String>,
    bytes: Arc<Vec<u8>>,
    used: u64,
}

enum CacheSlot {
    InFlight,
    Ready(CachedMedia),
    Uncacheable,
}

struct CacheState {
    entries: HashMap<String, CacheSlot>,
    total_bytes: usize,
    clock: u64,
    max_entry_bytes: usize,
    max_total_bytes: usize,
}

impl CacheState {
    fn new(max_entry_bytes: usize, max_total_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            clock: 0,
            max_entry_bytes,
            max_total_bytes,
        }
    }

    fn remove(&mut self, token: &str) {
        if let Some(CacheSlot::Ready(entry)) = self.entries.remove(token) {
            self.total_bytes = self.total_bytes.saturating_sub(entry.bytes.len());
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    fn insert_ready(&mut self, token: String, content_type: Option<String>, bytes: Arc<Vec<u8>>) {
        let len = bytes.len();
        if len > self.max_entry_bytes || len > self.max_total_bytes {
            // Bound `Uncacheable` markers so long sessions cannot grow the map forever.
            if self.entries.len() >= 256 {
                self.entries
                    .retain(|_, slot| !matches!(slot, CacheSlot::Uncacheable));
            }
            self.entries.insert(token, CacheSlot::Uncacheable);
            return;
        }
        if let Some(CacheSlot::Ready(old)) = self.entries.remove(&token) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        while self.total_bytes + len > self.max_total_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .filter_map(|(k, slot)| match slot {
                    CacheSlot::Ready(entry) => Some((entry.used, k)),
                    _ => None,
                })
                .min_by_key(|(used, _)| *used)
                .map(|(_, k)| k.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
        self.clock = self.clock.wrapping_add(1);
        let used = self.clock;
        self.total_bytes += len;
        self.entries.insert(
            token,
            CacheSlot::Ready(CachedMedia {
                content_type,
                bytes,
                used,
            }),
        );
    }
}

struct MediaCache {
    state: Mutex<CacheState>,
    ready: Condvar,
}

impl MediaCache {
    fn new(max_entry_bytes: usize, max_total_bytes: usize) -> Self {
        Self {
            state: Mutex::new(CacheState::new(max_entry_bytes, max_total_bytes)),
            ready: Condvar::new(),
        }
    }

    fn remove(&self, token: &str) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(token);
        self.ready.notify_all();
    }

    fn clear(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clear();
        self.ready.notify_all();
    }
}

/// Ensures an `InFlight` cache slot is always released and waiters notified,
/// even if the upstream fetch errors or panics.
struct InFlightGuard<'a> {
    cache: &'a MediaCache,
    token: String,
    active: bool,
}

impl<'a> InFlightGuard<'a> {
    fn new(cache: &'a MediaCache, token: String) -> Self {
        Self {
            cache,
            token,
            active: true,
        }
    }

    fn mark_uncacheable(mut self) {
        let mut guard = self
            .cache
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(guard.entries.get(&self.token), Some(CacheSlot::InFlight)) {
            guard
                .entries
                .insert(self.token.clone(), CacheSlot::Uncacheable);
        }
        self.active = false;
        self.cache.ready.notify_all();
    }

    fn finish_ready(
        mut self,
        routes: &Mutex<HashMap<String, String>>,
        content_type: Option<String>,
        bytes: Arc<Vec<u8>>,
    ) {
        let still_routed = routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&self.token);
        let mut guard = self
            .cache
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if still_routed && matches!(guard.entries.get(&self.token), Some(CacheSlot::InFlight)) {
            guard.insert_ready(self.token.clone(), content_type, bytes);
        } else if matches!(guard.entries.get(&self.token), Some(CacheSlot::InFlight)) {
            guard.entries.remove(&self.token);
        }
        self.active = false;
        self.cache.ready.notify_all();
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut guard = self
                .cache
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(guard.entries.get(&self.token), Some(CacheSlot::InFlight)) {
                guard.entries.remove(&self.token);
            }
            self.cache.ready.notify_all();
        }
    }
}

#[derive(Clone)]
pub struct MediaProxy {
    port: u16,
    routes: Arc<Mutex<HashMap<String, String>>>,
    cache: Arc<MediaCache>,
}

impl MediaProxy {
    pub fn start() -> std::io::Result<Self> {
        Self::start_with_limits(MAX_CACHE_ENTRY_BYTES, MAX_CACHE_TOTAL_BYTES)
    }

    fn start_with_limits(max_entry_bytes: usize, max_total_bytes: usize) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let routes: Arc<Mutex<HashMap<String, String>>> = Arc::default();
        let cache = Arc::new(MediaCache::new(max_entry_bytes, max_total_bytes));
        // No overall deadline (a long video streams for as long as it plays),
        // but an upstream that stops sending frees this thread: the blocking
        // `timeout` bounds the response head and then each body read, which
        // a paused player (not reading) never starts.
        crate::init_tls();
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(crate::api::MEDIA_STALL)
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(Duration::from_secs(30))
            .no_gzip()
            .no_brotli()
            .build()
            .map_err(std::io::Error::other)?;
        let shared = routes.clone();
        let shared_cache = cache.clone();
        let active = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new()
            .name("media-proxy".into())
            .spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let Some(slot) = Slot::take(&active) else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    };
                    let routes = shared.clone();
                    let cache = shared_cache.clone();
                    let client = client.clone();
                    std::thread::spawn(move || {
                        let _ = serve(stream, &routes, &cache, &client);
                        drop(slot);
                    });
                }
            })?;
        Ok(Self {
            port,
            routes,
            cache,
        })
    }

    /// A loopback URL for `url`; [`MediaProxy::update`] swaps in a refreshed one.
    pub fn route(&self, url: &str) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.update(&token, url);
        format!("http://127.0.0.1:{}/media/{token}", self.port)
    }

    pub fn update(&self, token: &str, url: &str) {
        self.routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(token.to_owned(), url.to_owned());
    }

    pub fn remove(&self, local: &str) {
        if let Some(token) = local.rsplit('/').next() {
            self.routes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(token);
            self.cache.remove(token);
        }
    }

    /// Drops all active routes and cached media bytes (e.g. on sign-out).
    pub fn clear(&self) {
        self.routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.cache.clear();
    }
}

/// One of the `MAX_CONNECTIONS` places, given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(active: &Arc<AtomicUsize>) -> Option<Self> {
        active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_CONNECTIONS).then_some(count + 1)
            })
            .ok()
            .map(|_| Self(active.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Request {
    head: bool,
    token: String,
    range: Option<String>,
}

fn parse(reader: &mut impl BufRead) -> Option<Request> {
    // `read_line` buffers a whole line before it can be counted: cap the head
    // itself, so a local client cannot grow one endless line without bound.
    let mut reader = reader.take(MAX_HEAD_BYTES as u64 + 1);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?;
    let token = parts.next()?.strip_prefix("/media/")?.to_owned();
    let mut range = None;
    let mut read = line.len();
    loop {
        let mut header = String::new();
        let count = reader.read_line(&mut header).ok()?;
        read += count;
        if count == 0 || read > MAX_HEAD_BYTES {
            return None;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    matches!(method, "GET" | "HEAD").then_some(Request {
        head: method == "HEAD",
        token,
        range,
    })
}

enum ParsedRange {
    /// Inclusive `(start, end)` byte range within `0..len`.
    Satisfiable(usize, usize),
    /// Byte range cannot be satisfied for `len` (send 416).
    Unsatisfiable,
    /// Multi-range or non-byte range: ignore and send full 200.
    Unsupported,
}

fn parse_byte_range(header: &str, len: usize) -> ParsedRange {
    let Some(spec) = header
        .trim()
        .strip_prefix("bytes=")
        .or_else(|| header.trim().strip_prefix("BYTES="))
    else {
        return ParsedRange::Unsupported;
    };
    if spec.contains(',') {
        return ParsedRange::Unsupported;
    }
    let Some((start_str, end_str)) = spec.trim().split_once('-') else {
        return ParsedRange::Unsupported;
    };
    let (start_str, end_str) = (start_str.trim(), end_str.trim());
    if len == 0 {
        return ParsedRange::Unsatisfiable;
    }
    if start_str.is_empty() {
        let Ok(suffix) = end_str.parse::<usize>() else {
            return ParsedRange::Unsupported;
        };
        if suffix == 0 {
            return ParsedRange::Unsatisfiable;
        }
        let start = len.saturating_sub(suffix);
        return ParsedRange::Satisfiable(start, len - 1);
    }
    let Ok(start) = start_str.parse::<usize>() else {
        return ParsedRange::Unsupported;
    };
    if start >= len {
        return ParsedRange::Unsatisfiable;
    }
    if end_str.is_empty() {
        return ParsedRange::Satisfiable(start, len - 1);
    }
    let Ok(end) = end_str.parse::<usize>() else {
        return ParsedRange::Unsupported;
    };
    if end < start {
        return ParsedRange::Unsatisfiable;
    }
    ParsedRange::Satisfiable(start, end.min(len - 1))
}

fn serve_cached(
    request: &Request,
    content_type: Option<&str>,
    bytes: &[u8],
    writer: &mut TcpStream,
) -> std::io::Result<()> {
    let len = bytes.len();
    if let Some(range) = &request.range {
        match parse_byte_range(range, len) {
            ParsedRange::Satisfiable(start, end) => {
                let slice = &bytes[start..=end];
                let mut head = String::from(
                    "HTTP/1.1 206 Partial Content\r\nConnection: close\r\nAccept-Ranges: bytes\r\n",
                );
                if let Some(ct) = content_type {
                    head.push_str(&format!("content-type: {ct}\r\n"));
                }
                head.push_str(&format!(
                    "content-length: {}\r\ncontent-range: bytes {start}-{end}/{len}\r\n\r\n",
                    slice.len()
                ));
                writer.write_all(head.as_bytes())?;
                if !request.head {
                    let _ = writer.write_all(slice);
                }
                return Ok(());
            }
            ParsedRange::Unsatisfiable => {
                let head = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nConnection: close\r\nContent-Length: 0\r\nContent-Range: bytes */{len}\r\n\r\n"
                );
                return writer.write_all(head.as_bytes());
            }
            ParsedRange::Unsupported => {}
        }
    }
    let mut head = String::from("HTTP/1.1 200 OK\r\nConnection: close\r\nAccept-Ranges: bytes\r\n");
    if let Some(ct) = content_type {
        head.push_str(&format!("content-type: {ct}\r\n"));
    }
    head.push_str(&format!("content-length: {len}\r\n\r\n"));
    writer.write_all(head.as_bytes())?;
    if !request.head {
        let _ = writer.write_all(bytes);
    }
    Ok(())
}

fn forward_response(
    mut response: reqwest::blocking::Response,
    head_only: bool,
    writer: &mut TcpStream,
) -> std::io::Result<()> {
    let status = response.status();
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\nAccept-Ranges: bytes\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("")
    );
    for name in [
        reqwest::header::CONTENT_TYPE,
        reqwest::header::CONTENT_LENGTH,
        reqwest::header::CONTENT_RANGE,
    ] {
        if let Some(value) = response
            .headers()
            .get(&name)
            .and_then(|value| value.to_str().ok())
        {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    if !head_only {
        // The player closing the connection (a seek) ends this copy.
        let _ = std::io::copy(&mut response as &mut dyn Read, writer);
    }
    Ok(())
}

fn proxy_direct(
    request: &Request,
    url: &str,
    client: &reqwest::blocking::Client,
    writer: &mut TcpStream,
) -> std::io::Result<()> {
    let mut upstream = if request.head {
        client.head(url)
    } else {
        client.get(url)
    };
    if let Some(range) = &request.range {
        upstream = upstream.header(reqwest::header::RANGE, range);
    }
    let Ok(response) = upstream.send() else {
        return writer.write_all(
            b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    forward_response(response, request.head, writer)
}

enum Lookup {
    Hit(Option<String>, Arc<Vec<u8>>),
    Uncacheable,
    /// Caller owns `InFlight` and should fetch the full file into the cache.
    Fetch(usize),
}

fn lookup_cache(cache: &MediaCache, token: &str, allow_fetch: bool) -> Lookup {
    let mut guard = cache
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        match guard.entries.get_mut(token) {
            Some(CacheSlot::InFlight) => {
                guard = cache
                    .ready
                    .wait(guard)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            Some(CacheSlot::Ready(_)) => {
                let next_clock = guard.clock.wrapping_add(1);
                guard.clock = next_clock;
                let Some(CacheSlot::Ready(entry)) = guard.entries.get_mut(token) else {
                    unreachable!();
                };
                entry.used = next_clock;
                return Lookup::Hit(entry.content_type.clone(), entry.bytes.clone());
            }
            Some(CacheSlot::Uncacheable) => return Lookup::Uncacheable,
            None => {
                if !allow_fetch {
                    return Lookup::Uncacheable;
                }
                let max_entry = guard.max_entry_bytes;
                guard.entries.insert(token.to_owned(), CacheSlot::InFlight);
                return Lookup::Fetch(max_entry);
            }
        }
    }
}

fn serve(
    stream: TcpStream,
    routes: &Mutex<HashMap<String, String>>,
    cache: &MediaCache,
    client: &reqwest::blocking::Client,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let Some(request) = parse(&mut reader) else {
        return writer.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let url = routes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&request.token)
        .cloned();
    let Some(url) = url else {
        return writer.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };

    match lookup_cache(cache, &request.token, !request.head) {
        Lookup::Hit(content_type, bytes) => {
            serve_cached(&request, content_type.as_deref(), &bytes, &mut writer)
        }
        Lookup::Uncacheable => proxy_direct(&request, &url, client, &mut writer),
        Lookup::Fetch(max_entry_bytes) => {
            let guard = InFlightGuard::new(cache, request.token.clone());
            let Ok(mut response) = client.get(&url).send() else {
                drop(guard);
                return writer.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            };
            if response.status() != reqwest::StatusCode::OK {
                drop(guard);
                if request.range.is_none() {
                    return forward_response(response, false, &mut writer);
                }
                return proxy_direct(&request, &url, client, &mut writer);
            }
            if response
                .content_length()
                .is_some_and(|length| length > max_entry_bytes as u64)
            {
                guard.mark_uncacheable();
                if request.range.is_none() {
                    return forward_response(response, false, &mut writer);
                }
                return proxy_direct(&request, &url, client, &mut writer);
            }
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let prealloc = response
                .content_length()
                .map_or(0, |n| (n as usize).min(max_entry_bytes));
            let mut body = Vec::with_capacity(prealloc);
            let read = (&mut response)
                .take(max_entry_bytes as u64 + 1)
                .read_to_end(&mut body);
            if read.is_err() {
                drop(guard);
                return writer.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
            if body.len() > max_entry_bytes {
                guard.mark_uncacheable();
                if request.range.is_none() {
                    let mut head = String::from(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nAccept-Ranges: bytes\r\n",
                    );
                    if let Some(ct) = &content_type {
                        head.push_str(&format!("content-type: {ct}\r\n"));
                    }
                    head.push_str("\r\n");
                    writer.write_all(head.as_bytes())?;
                    let _ = writer.write_all(&body);
                    let _ = std::io::copy(&mut response as &mut dyn Read, &mut writer);
                    return Ok(());
                }
                return proxy_direct(&request, &url, client, &mut writer);
            }
            let bytes = Arc::new(body);
            guard.finish_ready(routes, content_type.clone(), bytes.clone());
            serve_cached(&request, content_type.as_deref(), &bytes, &mut writer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-file origin that honours `Range: bytes=a-b`.
    fn origin(body: &'static [u8]) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                let mut range = None;
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        let (start, end) = value.trim().split_once('-').unwrap();
                        range = Some((
                            start.parse::<usize>().unwrap(),
                            end.parse::<usize>().unwrap(),
                        ));
                    }
                    line.clear();
                }
                let response = match range {
                    Some((start, end)) => [
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\n\r\n",
                            end - start + 1,
                            body.len()
                        )
                        .into_bytes(),
                        body[start..=end].to_vec(),
                    ]
                    .concat(),
                    None => [
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\r\n",
                            body.len()
                        )
                        .into_bytes(),
                        body.to_vec(),
                    ]
                    .concat(),
                };
                let _ = writer.write_all(&response);
            }
        });
        format!("http://127.0.0.1:{port}/original/x?exp=1&sig=s")
    }

    fn get(url: &str, range: Option<&str>) -> (u16, String, Vec<u8>) {
        crate::init_tls();
        let client = reqwest::blocking::Client::new();
        let mut request = client.get(url);
        if let Some(range) = range {
            request = request.header("range", range);
        }
        let response = request.send().unwrap();
        let status = response.status().as_u16();
        let content_range = response
            .headers()
            .get("content-range")
            .map(|value| value.to_str().unwrap().to_owned())
            .unwrap_or_default();
        (status, content_range, response.bytes().unwrap().to_vec())
    }

    #[test]
    fn endless_request_heads_are_refused_without_buffering_them() {
        let mut endless = BufReader::new(std::io::repeat(b'a'));
        assert!(parse(&mut endless).is_none());
        let mut header = BufReader::new(
            std::io::Cursor::new(&b"GET /media/token HTTP/1.1\r\nRange: "[..])
                .chain(std::io::repeat(b'b')),
        );
        assert!(parse(&mut header).is_none());
        let mut valid =
            BufReader::new(&b"HEAD /media/token HTTP/1.1\r\nRange: bytes=0-1\r\n\r\n"[..]);
        let request = parse(&mut valid).unwrap();
        assert!(request.head);
        assert_eq!(request.token, "token");
        assert_eq!(request.range.as_deref(), Some("bytes=0-1"));
    }

    #[test]
    fn routes_forward_ranges_and_unknown_tokens_are_refused() {
        let proxy = MediaProxy::start().unwrap();
        let local = proxy.route(&origin(b"0123456789"));
        assert!(local.starts_with("http://127.0.0.1:"));
        assert_eq!(
            get(&local, None),
            (200, String::new(), b"0123456789".to_vec())
        );
        assert_eq!(
            get(&local, Some("bytes=2-5")),
            (206, "bytes 2-5/10".into(), b"2345".to_vec())
        );
        let unknown = format!("{}/media/nope", local.rsplit_once("/media/").unwrap().0);
        assert_eq!(get(&unknown, None).0, 404);
        proxy.remove(&local);
        assert_eq!(get(&local, None).0, 404);
    }

    #[test]
    fn connections_beyond_the_limit_are_refused_until_places_free() {
        let proxy = MediaProxy::start().unwrap();
        let local = proxy.route(&origin(b"0123456789"));
        let address = local
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap()
            .0
            .to_owned();
        // Idle connections that never send a request hold every place.
        let held: Vec<TcpStream> = (0..MAX_CONNECTIONS)
            .map(|_| TcpStream::connect(&address).unwrap())
            .collect();
        // A request still waiting to be sent, so refusing it cannot reset
        // the connection before the answer arrives.
        let mut refused = String::new();
        TcpStream::connect(&address)
            .unwrap()
            .read_to_string(&mut refused)
            .unwrap();
        assert!(refused.starts_with("HTTP/1.1 503 "), "{refused}");
        drop(held);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while get(&local, None).0 != 200 {
            assert!(std::time::Instant::now() < deadline, "places come back");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn counted_origin(body: &'static [u8], delay: Duration) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let _ = writer.write_all(head.as_bytes());
                let _ = writer.write_all(body);
            }
        });
        (
            format!("http://127.0.0.1:{port}/original/cached?exp=1&sig=s"),
            hits,
        )
    }

    #[test]
    fn caches_downloads_deduplicates_in_flight_and_serves_ranges_and_head() {
        let proxy = MediaProxy::start().unwrap();
        let (url, hits) = counted_origin(b"abcdefghij", Duration::from_millis(40));
        let local = proxy.route(&url);

        // Two concurrent requests share one upstream download (single-flight).
        let (a, b) = (local.clone(), local.clone());
        let t1 = std::thread::spawn(move || get(&a, None));
        let t2 = std::thread::spawn(move || get(&b, Some("bytes=2-5")));
        assert_eq!(
            t1.join().unwrap(),
            (200, String::new(), b"abcdefghij".to_vec())
        );
        assert_eq!(
            t2.join().unwrap(),
            (206, "bytes 2-5/10".into(), b"cdef".to_vec())
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Open-ended, suffix, out-of-range, and HEAD requests all hit the cache.
        assert_eq!(
            get(&local, Some("bytes=7-")),
            (206, "bytes 7-9/10".into(), b"hij".to_vec())
        );
        assert_eq!(
            get(&local, Some("bytes=-3")),
            (206, "bytes 7-9/10".into(), b"hij".to_vec())
        );
        assert_eq!(get(&local, Some("bytes=20-25")).0, 416);

        let client = reqwest::blocking::Client::new();
        let head = client.head(&local).send().unwrap();
        assert_eq!(head.status().as_u16(), 200);
        assert_eq!(head.headers().get("content-length").unwrap(), "10");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Removing the route frees cached bytes and returns 404.
        proxy.remove(&local);
        assert_eq!(proxy.cache.state.lock().unwrap().total_bytes, 0);
        assert_eq!(get(&local, None).0, 404);
    }

    #[test]
    fn cache_evicts_lru_entries_and_streams_oversized_files_directly() {
        // Max 10 bytes per entry, 16 bytes total cache budget.
        let proxy = MediaProxy::start_with_limits(10, 16).unwrap();
        let (u1, h1) = counted_origin(b"11111111", Duration::ZERO); // 8 bytes
        let (u2, h2) = counted_origin(b"22222222", Duration::ZERO); // 8 bytes
        let (u3, h3) = counted_origin(b"33333333", Duration::ZERO); // 8 bytes
        let (big_u, big_h) = counted_origin(b"0123456789abcdef", Duration::ZERO); // 16 bytes > 10

        let l1 = proxy.route(&u1);
        let l2 = proxy.route(&u2);
        let l3 = proxy.route(&u3);
        let lbig = proxy.route(&big_u);

        assert_eq!(get(&l1, None).2, b"11111111");
        assert_eq!(get(&l2, None).2, b"22222222");
        // Touch l1 so l2 is the LRU entry.
        assert_eq!(get(&l1, None).2, b"11111111");
        assert_eq!(h1.load(Ordering::SeqCst), 1);
        assert_eq!(h2.load(Ordering::SeqCst), 1);

        // Inserting l3 evicts l2 (LRU), keeping l1 and l3 (16 bytes total).
        assert_eq!(get(&l3, None).2, b"33333333");
        assert_eq!(proxy.cache.state.lock().unwrap().total_bytes, 16);
        assert_eq!(get(&l1, None).2, b"11111111");
        assert_eq!(h1.load(Ordering::SeqCst), 1, "l1 remained cached");
        assert_eq!(get(&l2, None).2, b"22222222");
        assert_eq!(h2.load(Ordering::SeqCst), 2, "l2 was evicted and refetched");
        assert_eq!(h3.load(Ordering::SeqCst), 1);

        // Oversized entry bypasses cache without consuming budget.
        assert_eq!(get(&lbig, None).2, b"0123456789abcdef");
        assert_eq!(get(&lbig, None).2, b"0123456789abcdef");
        assert_eq!(big_h.load(Ordering::SeqCst), 2);

        proxy.clear();
        assert_eq!(proxy.cache.state.lock().unwrap().total_bytes, 0);
        assert_eq!(get(&l1, None).0, 404);
    }
}
