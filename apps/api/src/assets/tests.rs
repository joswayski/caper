use super::*;
use crate::{Cloudflare, Config, accounts::User, chat::Chat};
use axum::{body::Bytes, extract::Path as AxumPath, http::HeaderMap, response::IntoResponse};
use sqlx::{
    Connection, Executor,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    str::FromStr,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[test]
fn presigning_matches_the_aws_s3_documented_example() {
    // https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-query-string-auth.html
    let url = presign_v4(
        "GET",
        "https://examplebucket.s3.amazonaws.com",
        "/test.txt",
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "us-east-1",
        DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc),
        86400,
        &[],
    );
    assert_eq!(
        url,
        "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
    );
}

#[test]
fn header_signing_matches_botocore() {
    // Expected signatures from botocore's SigV4Auth (service s3, region auto,
    // UNSIGNED-PAYLOAD) for the same requests, credentials and time.
    let signer = Signer {
        scheme_host: "https://acct.r2.cloudflarestorage.com",
        access_key: "AKIAIOSFODNN7EXAMPLE",
        secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        region: "auto",
        now: DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc),
    };
    let signature = |method, path, query: &[(&str, &str)], headers: &[(&str, &str)]| {
        let (url, headers) = signer.authorize(method, path, query, headers);
        let authorization = headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .unwrap()
            .1
            .clone();
        (url, authorization)
    };
    let (url, authorization) = signature(
        "POST",
        "/bucket/staging/original/abc",
        &[("uploads", "")],
        &[],
    );
    assert_eq!(
        url,
        "https://acct.r2.cloudflarestorage.com/bucket/staging/original/abc?uploads="
    );
    assert!(authorization.ends_with(
        "SignedHeaders=host;x-amz-content-sha256;x-amz-date,Signature=0d945c371d65f86a5a7fa71ae5aae6bcba371f8394beda10e96cb927b377c178"
    ));
    let (_, authorization) = signature(
        "GET",
        "/bucket/staging/original/abc",
        &[
            ("uploadId", "xyz+1"),
            ("max-parts", "1000"),
            ("part-number-marker", "0"),
        ],
        &[],
    );
    assert!(
        authorization.ends_with(
            "Signature=b28ad472015754e8779d9452244af521bae6394aacf814f2e5a774784dc8ffd6"
        )
    );
    let (_, authorization) = signature(
        "PUT",
        "/bucket/original/abc",
        &[],
        &[
            ("x-amz-copy-source", "/bucket/staging/original/abc"),
            ("x-amz-metadata-directive", "REPLACE"),
            ("content-type", "application/pdf"),
        ],
    );
    assert!(authorization.ends_with(
        "SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-copy-source;x-amz-date;x-amz-metadata-directive,Signature=ac8bbd9d4e4ead3f2c8d34538ed07391f4d2545f71cc8d4f1a5f9c4d45808b8a"
    ));
}

#[test]
fn upload_urls_sign_the_exact_type_length_and_name() {
    let r2 = R2::new(
        "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com".into(),
        "production-caper".into(),
        "key".into(),
        "secret".into(),
    );
    let url = r2.presign(
        "PUT",
        "original/abc",
        900,
        &[
            ("content-type", "image/png"),
            ("content-length", "12"),
            ("content-disposition", "attachment"),
        ],
    );
    assert!(url.starts_with(
        "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com/production-caper/original/abc?"
    ));
    assert!(url.contains(
        "X-Amz-SignedHeaders=content-disposition%3Bcontent-length%3Bcontent-type%3Bhost"
    ));
    assert!(url.contains("X-Amz-Expires=900"));
    assert!(url.contains("%2Fauto%2Fs3%2Faws4_request"));
}

#[test]
fn delivery_urls_are_stable_for_a_day_and_expire_within_two() {
    let signer = CdnSigner::new("https://cdn.caper.chat".into(), vec![7; 32]);
    let morning = 1_790_000_000 - 1_790_000_000 % DAY + 60;
    let evening = morning + DAY - 120;
    let url = signer.url("original/abc", morning);
    assert_eq!(url, signer.url("original/abc", evening));
    assert_ne!(url, signer.url("original/abc", morning + DAY));
    assert_ne!(url, signer.url("original/abd", morning));
    let expires: i64 = url
        .split("exp=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(expires - morning > DAY && expires - morning <= 2 * DAY);
    // The Worker verifies HMAC-SHA256("{key}\n{exp}"); keep this vector in sync
    // with apps/cdn/worker.test.mjs.
    let fixed = CdnSigner::new(
        "https://cdn.test".into(),
        b"0123456789abcdef0123456789abcdef".to_vec(),
    );
    assert_eq!(
        fixed.url("original/abc", 0),
        "https://cdn.test/assets/abc?exp=172800&sig=2GDNk1-0tzBzLEfmuQIvaGGFQ3ItbeJMj8gWdbnL8Ck"
    );
}

#[test]
fn message_file_urls_are_stable_for_an_hour_and_expire_within_two() {
    let signer = CdnSigner::new("https://cdn.caper.chat".into(), vec![7; 32]);
    let hour = 60 * 60;
    let start = 1_790_000_000 - 1_790_000_000 % hour + 30;
    let url = signer.attachment_url("original/abc", start);
    assert_eq!(
        url,
        signer.attachment_url("original/abc", start + hour - 60)
    );
    assert_ne!(url, signer.attachment_url("original/abc", start + hour));
    let expires: i64 = url
        .split("exp=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(expires - start > hour && expires - start <= 2 * hour);
    assert_eq!(expires % hour, 0);
}

#[test]
fn messages_gain_urls_only_when_signed_and_available() {
    let signer = CdnSigner::new("https://cdn.test".into(), vec![1; 32]);
    let message = json!({"content":{"version":1,"type":"text","text":"","attachments":[
        {"id":"one","kind":"image","preview":{},"spoiler":true},
        {"id":"two","kind":"file"},
        {"id":"three","kind":"image","unavailable":true}
    ]}});
    assert_eq!(sign_attachments(message.clone(), None), message);
    let signed = sign_attachments(message, Some(&signer));
    let attachments = signed["content"]["attachments"].as_array().unwrap();
    assert_eq!(attachments[0]["spoiler"], true);
    assert!(
        attachments[0]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/assets/one?exp=")
    );
    assert!(
        attachments[0]["previewUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/preview/one?exp=")
    );
    assert!(attachments[1]["url"].is_string() && attachments[1].get("previewUrl").is_none());
    assert!(attachments[2].get("url").is_none());
    // A forward carries a snapshot of its source; its files are signed too.
    let forwarded = sign_attachments(
        json!({"type":"message.created","message":{"forward":{"message":{"content":{"attachments":[{"id":"src","kind":"image"}]}}}}}),
        Some(&signer),
    );
    assert!(
        forwarded["message"]["forward"]["message"]["content"]["attachments"][0]["url"]
            .as_str()
            .unwrap()
            .contains("/assets/src?")
    );
    let event = sign_attachments(
        json!({"type":"message.created","message":{"content":{"attachments":[{"id":"x","kind":"file"}]}}}),
        Some(&signer),
    );
    assert!(event["message"]["content"]["attachments"][0]["url"].is_string());
}

#[test]
fn sniffing_rejects_mislabelled_inline_media() {
    assert!(sniff("image/png", b"\x89PNG\r\n\x1a\n...."));
    assert!(!sniff("image/png", b"<svg onload=alert(1)>"));
    assert!(sniff("image/webp", b"RIFF\0\0\0\0WEBPVP8 "));
    assert!(!sniff("image/webp", b"RIFF\0\0\0\0WAVEfmt "));
    assert!(sniff("video/mp4", b"\0\0\0\x18ftypisom"));
    assert!(sniff("image/avif", b"\0\0\0\x1cftypavif"));
    assert!(!sniff("image/avif", b"\0\0\0\x1cftypisom"));
    assert!(sniff("video/webm", b"\x1a\x45\xdf\xa3\x01"));
    assert!(sniff("audio/mpeg", b"ID3\x04"));
    assert!(!sniff("image/gif", b"<html>"));
    assert!(sniff("application/pdf", b"%PDF-1.7\n"));
    assert!(!sniff("application/pdf", b"<html><script>"));
    assert!(opens_in_browser("application/pdf") && opens_in_browser("image/png"));
    assert!(!opens_in_browser("text/html") && !opens_in_browser("image/svg+xml"));
    assert_eq!(kind("image/svg+xml"), "file");
    assert_eq!(kind("text/html"), "file");
    assert_eq!(kind("image/heic"), "file");
    assert_eq!(kind("video/mp4"), "video");
}

#[test]
fn configuration_requires_complete_r2_and_cdn_settings() {
    use RuntimeEnvironment as E;
    const ACCOUNT: (&str, &str) = ("R2_ACCOUNT_ID", "0123456789abcdef0123456789abcdef");
    const BUCKET: (&str, &str) = ("R2_BUCKET", "staging-caper");
    const ID: (&str, &str) = ("R2_ACCESS_KEY_ID", "id");
    const SECRET: (&str, &str) = ("R2_SECRET_ACCESS_KEY", "secret");
    assert!(
        R2::from_env(&E::from_values_for_test([]))
            .unwrap()
            .is_none()
    );
    assert!(R2::from_env(&E::from_values_for_test([ACCOUNT, BUCKET])).is_err());
    let configured = R2::from_env(&E::from_values_for_test([ACCOUNT, BUCKET, ID, SECRET]))
        .unwrap()
        .unwrap();
    assert_eq!(
        configured.endpoint,
        "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com"
    );
    let local = R2::from_env(&E::from_values_for_test([
        ACCOUNT,
        BUCKET,
        ID,
        SECRET,
        ("R2_ENDPOINT", "http://127.0.0.1:9000/"),
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(local.endpoint, "http://127.0.0.1:9000");
    for endpoint in ["https://evil.example", "http://127.0.0.1.evil.example"] {
        assert!(
            R2::from_env(&E::from_values_for_test([
                ACCOUNT,
                BUCKET,
                ID,
                SECRET,
                ("R2_ENDPOINT", endpoint),
            ]))
            .is_err()
        );
    }
    let secret = (
        "ASSET_CDN_SIGNING_SECRET",
        "ssssssssssssssssssssssssssssssss",
    );
    assert!(
        CdnSigner::from_env(&E::from_values_for_test([
            ("ASSET_CDN_ORIGIN", "https://cdn.caper.chat/"),
            secret
        ]))
        .unwrap()
        .is_some()
    );
    for origin in ["http://cdn.caper.chat", "https://cdn.caper.chat?x=1"] {
        assert!(
            CdnSigner::from_env(&E::from_values_for_test([
                ("ASSET_CDN_ORIGIN", origin),
                secret
            ]))
            .is_err()
        );
    }
    assert!(
        CdnSigner::from_env(&E::from_values_for_test([
            ("ASSET_CDN_ORIGIN", "https://cdn.caper.chat"),
            ("ASSET_CDN_SIGNING_SECRET", "short"),
        ]))
        .is_err()
    );
    assert!(
        CdnSigner::from_env(&E::from_values_for_test([(
            "ASSET_CDN_ORIGIN",
            "https://cdn.caper.chat"
        )]))
        .is_err()
    );
}

#[test]
fn compression_settings_default_and_validate_from_configuration() {
    use RuntimeEnvironment as E;
    let defaults = Compression::from_env(&E::from_values_for_test([])).unwrap();
    assert_eq!(defaults, Compression::default());
    assert_eq!(
        serde_json::to_value(&defaults).unwrap(),
        json!({"imageFormat":"avif","avifQuality":85,"imageQuality":92,"imageMaxEdge":4096,"paletteColors":256,"previewEdge":640,
               "videoMaxHeight":1440,"videoBitrateKbps":8000,"videoSourceBitratePercent":200,
               "videoHighFpsBoostPercent":150,"audioBitrateKbps":128})
    );
    let tuned = Compression::from_env(&E::from_values_for_test([
        ("ASSET_IMAGE_QUALITY", "80"),
        ("ASSET_IMAGE_FORMAT", " WebP "),
        ("ASSET_AVIF_QUALITY", "70"),
        ("ASSET_VIDEO_MAX_HEIGHT", "0"),
        ("ASSET_PALETTE_COLORS", "0"),
        ("ASSET_VIDEO_SOURCE_BITRATE_PERCENT", "0"),
        ("ASSET_VIDEO_HIGH_FPS_BOOST_PERCENT", "200"),
    ]))
    .unwrap();
    assert_eq!(
        (
            tuned.video_source_bitrate_percent,
            tuned.video_high_fps_boost_percent
        ),
        (0, 200)
    );
    assert_eq!(
        (
            tuned.image_format,
            tuned.avif_quality,
            tuned.image_quality,
            tuned.video_max_height,
            tuned.palette_colors
        ),
        ("webp", 70, 80, 0, 0)
    );
    for (name, value) in [
        ("ASSET_IMAGE_QUALITY", "0"),
        ("ASSET_IMAGE_QUALITY", "high"),
        ("ASSET_IMAGE_FORMAT", "jxl"),
        ("ASSET_AVIF_QUALITY", "101"),
        ("ASSET_PALETTE_COLORS", "257"),
        ("ASSET_VIDEO_BITRATE_KBPS", "10"),
        ("ASSET_VIDEO_SOURCE_BITRATE_PERCENT", "1001"),
        ("ASSET_VIDEO_HIGH_FPS_BOOST_PERCENT", "99"),
    ] {
        assert!(
            Compression::from_env(&E::from_values_for_test([(name, value)])).is_err(),
            "{name}={value}"
        );
    }
}

#[test]
fn names_and_types_are_normalized() {
    assert_eq!(filename("C:\\Users\\me\\shot.png").unwrap(), "shot.png");
    assert_eq!(filename("../../etc/passwd").unwrap(), "passwd");
    assert!(filename("..").is_err());
    assert!(filename("a\nb").is_err());
    assert_eq!(
        filename("invoice\u{202E}fdp.exe").unwrap(),
        "invoicefdp.exe"
    );
    assert_eq!(filename("\u{200E}photo 👩🏽‍💻.png").unwrap(), "photo 👩🏽‍💻.png");
    assert!(filename("\u{200B}\u{2066}").is_err());
    assert!(filename(&"a".repeat(256)).is_err());
    assert_eq!(content_type("").unwrap(), "application/octet-stream");
    assert_eq!(content_type("Image/PNG; charset=x").unwrap(), "image/png");
    assert!(content_type("text/html\r\nx: y").is_err());
    assert!(content_type("nonsense").is_err());
    assert_eq!(
        disposition("résumé \"final\".pdf"),
        "attachment; filename=\"r_sum_ _final_.pdf\"; filename*=UTF-8''r%C3%A9sum%C3%A9%20%22final%22.pdf"
    );
}

type Store = Arc<Mutex<HashMap<String, Vec<u8>>>>;
type DeleteFailures = Arc<Mutex<std::collections::HashSet<String>>>;
type ReadDelays = Arc<Mutex<HashMap<String, Duration>>>;
/// Unfinished multipart uploads: upload ID to (key, parts by number).
type Uploads = Arc<Mutex<HashMap<String, (String, std::collections::BTreeMap<i64, Vec<u8>>)>>>;

/// Minimal path-style S3 stand-in. It records objects and multipart uploads
/// but does not verify signatures; live R2 validation is a separate
/// deployment check, and signing is checked against botocore above.
async fn fake_r2() -> (String, Store, DeleteFailures, ReadDelays) {
    let (endpoint, store, failures, delays, _) = fake_r2_with_uploads().await;
    (endpoint, store, failures, delays)
}

async fn fake_r2_with_uploads() -> (String, Store, DeleteFailures, ReadDelays, Uploads) {
    use axum::http::Method;
    let store: Store = Arc::default();
    let failures: DeleteFailures = Arc::default();
    let delays: ReadDelays = Arc::default();
    let uploads: Uploads = Arc::default();
    let copy_source = |headers: &HeaderMap, store: &Store| -> Option<Vec<u8>> {
        let source = headers.get("x-amz-copy-source")?.to_str().ok()?;
        let key = source.trim_start_matches('/').split_once('/')?.1;
        let body = store.lock().unwrap().get(key)?.clone();
        Some(
            match headers
                .get("x-amz-copy-source-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("bytes="))
                .and_then(|v| v.split_once('-'))
            {
                Some((start, end)) => {
                    body[start.parse::<usize>().unwrap()..=end.parse::<usize>().unwrap()].to_vec()
                }
                None => body,
            },
        )
    };
    let app = Router::new().route(
        "/{bucket}/{*key}",
        axum::routing::any({
            let (store, failures, delays, uploads) =
                (store.clone(), failures.clone(), delays.clone(), uploads.clone());
            move |AxumPath((_, key)): AxumPath<(String, String)>,
                  method: Method,
                  axum::extract::Query(query): axum::extract::Query<HashMap<String, String>>,
                  headers: HeaderMap,
                  body: Bytes| async move {
                let upload = query.get("uploadId").cloned();
                let part = query.get("partNumber").and_then(|n| n.parse::<i64>().ok());
                match (method, upload, part) {
                    (Method::POST, None, None) if query.contains_key("uploads") => {
                        let id = format!("upload-{}", Uuid::new_v4());
                        uploads.lock().unwrap().insert(id.clone(), (key, Default::default()));
                        format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>")
                            .into_response()
                    }
                    (Method::PUT, Some(upload), Some(number)) => {
                        let copied = copy_source(&headers, &store);
                        let bytes = copied.clone().unwrap_or_else(|| body.to_vec());
                        let etag = format!("\"{}-{}\"", number, bytes.len());
                        let mut all = uploads.lock().unwrap();
                        let Some((_, parts)) = all.get_mut(&upload) else {
                            return StatusCode::NOT_FOUND.into_response();
                        };
                        parts.insert(number, bytes);
                        if copied.is_some() {
                            format!("<CopyPartResult><ETag>{}</ETag></CopyPartResult>", etag.replace('"', "&quot;"))
                                .into_response()
                        } else {
                            ([("etag", etag)], "").into_response()
                        }
                    }
                    (Method::GET, Some(upload), None) => {
                        let all = uploads.lock().unwrap();
                        let Some((_, parts)) = all.get(&upload) else {
                            return StatusCode::NOT_FOUND.into_response();
                        };
                        let listed: String = parts
                            .iter()
                            .map(|(n, b)| format!("<Part><PartNumber>{n}</PartNumber><ETag>&quot;{n}-{}&quot;</ETag><Size>{}</Size></Part>", b.len(), b.len()))
                            .collect();
                        format!("<ListPartsResult><IsTruncated>false</IsTruncated>{listed}</ListPartsResult>").into_response()
                    }
                    (Method::POST, Some(upload), None) => {
                        let Some((target, parts)) = uploads.lock().unwrap().remove(&upload) else {
                            return StatusCode::NOT_FOUND.into_response();
                        };
                        let request = String::from_utf8_lossy(&body).to_string();
                        let mut object = Vec::new();
                        for number in request.split("<PartNumber>").skip(1) {
                            let number: i64 = number.split('<').next().unwrap().parse().unwrap();
                            object.extend(&parts[&number]);
                        }
                        store.lock().unwrap().insert(target, object);
                        "<CompleteMultipartUploadResult></CompleteMultipartUploadResult>".into_response()
                    }
                    (Method::DELETE, Some(upload), None) => {
                        if uploads.lock().unwrap().remove(&upload).is_some() {
                            StatusCode::NO_CONTENT.into_response()
                        } else {
                            StatusCode::NOT_FOUND.into_response()
                        }
                    }
                    (method @ (Method::GET | Method::HEAD), None, None) => {
                        if method == Method::GET && !headers.contains_key("range") {
                            let delay = delays.lock().unwrap().remove(&key);
                            if let Some(delay) = delay {
                                tokio::time::sleep(delay).await;
                            }
                        }
                        let Some(body) = store.lock().unwrap().get(&key).cloned() else {
                            return StatusCode::NOT_FOUND.into_response();
                        };
                        // Only the `bytes=0-{end}` prefixes the API asks for.
                        let end = headers
                            .get("range")
                            .and_then(|value| value.to_str().ok())
                            .and_then(|value| value.strip_prefix("bytes=0-"))
                            .and_then(|end| end.parse::<usize>().ok());
                        let body = match end {
                            Some(end) => body.into_iter().take(end + 1).collect(),
                            None => body,
                        };
                        ([("content-length", body.len().to_string())], body).into_response()
                    }
                    (Method::PUT, None, None) => {
                        let bytes = copy_source(&headers, &store).unwrap_or_else(|| body.to_vec());
                        store.lock().unwrap().insert(key, bytes);
                        StatusCode::OK.into_response()
                    }
                    (Method::DELETE, None, None) => {
                        if failures.lock().unwrap().remove(&key) {
                            return StatusCode::SERVICE_UNAVAILABLE.into_response();
                        }
                        store.lock().unwrap().remove(&key);
                        StatusCode::NO_CONTENT.into_response()
                    }
                    _ => StatusCode::BAD_REQUEST.into_response(),
                }
            }
        }),
    )
    .layer(axum::extract::DefaultBodyLimit::disable());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        format!("http://{address}"),
        store,
        failures,
        delays,
        uploads,
    )
}

fn principal(id: i64, external_id: &str) -> Principal {
    Principal {
        user: User {
            id,
            external_id: external_id.to_owned(),
            avatar_id: 1,
            avatar_asset: None,
            email: None,
            username: Some(external_id.to_lowercase()),
            display_name: Some(external_id.to_owned()),
            country: None,
        },
        token_hash: Vec::new(),
    }
}

async fn put(created: &Value, field: &str, body: &[u8]) {
    let upload = &created[field];
    let mut request = crate::test_http_client().put(upload["url"].as_str().unwrap());
    for (name, value) in upload["headers"].as_object().unwrap() {
        request = request.header(name, value.as_str().unwrap());
    }
    assert!(
        request
            .body(body.to_vec())
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
}

fn png(size: usize) -> Vec<u8> {
    assert!(size >= 67);
    fn chunk(kind: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = (payload.len() as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(payload);
        let mut crc = !0_u32;
        for byte in &out[4..] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320 & 0_u32.wrapping_sub(crc & 1));
            }
        }
        out.extend((!crc).to_be_bytes());
        out
    }
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]));
    // A real zlib stream for a black pixel, with padding inside IDAT so the
    // existing accounting cases can still request an exact fixture size.
    let mut data = vec![0x78, 0x9c, 0x63, 0x60, 0, 0, 0, 2, 0, 1];
    data.resize(size - 57, 0);
    bytes.extend(chunk(b"IDAT", &data));
    bytes.extend(chunk(b"IEND", &[]));
    bytes
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn uploads_reserve_quota_verify_bytes_attach_once_and_purge() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL")
        .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("assets_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    let mut ids = Vec::new();
    for name in ["Owner", "Outsider"] {
        let external = random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,lower($2),$2) RETURNING id")
            .bind(&external).bind(name).fetch_one(&pool).await.unwrap();
        ids.push((id, external));
    }
    let owner = principal(ids[0].0, &ids[0].1);
    let outsider = principal(ids[1].0, &ids[1].1);
    let space_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Friends',$2) RETURNING id",
    )
    .bind(random_id(12))
    .bind(owner.user.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space_id)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let channel = random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&channel)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let account_hash = Sha256::digest(b"owner-account").to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&account_hash).bind(owner.user.id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Owner',$4)")
        .bind(random_id(12)).bind(Sha256::digest(b"owner-chat").as_slice()).bind(owner.user.id).bind(&account_hash).execute(&pool).await.unwrap();

    let (endpoint, store, failures, delays) = fake_r2().await;
    let assets = Assets::new(
        pool.clone(),
        R2::new(endpoint, "test".into(), "key".into(), "secret".into()),
        1000,
    );
    let signer = Arc::new(CdnSigner::new("https://cdn.test".into(), vec![9; 32]));
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.assets = Some(assets.clone());
    let mut chat = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    chat.cdn = Some(signer.clone());
    state.chat = Some(chat);
    let input = |name: &str, content_type: &str, size: i64, preview: Option<i64>| {
        serde_json::from_value::<CreateInput>(json!({
            "channelId": channel, "filename": name, "contentType": content_type,
            "byteSize": size, "sourceByteSize": size * 3, "width": 40, "height": 30,
            "preview": preview.map(|size| json!({"contentType":"image/png","byteSize":size})),
        }))
        .unwrap()
    };
    let create_as = |who: &Principal, input: CreateInput| {
        create(State(state.clone()), Extension(who.clone()), Json(input))
    };

    // Outsiders cannot reserve uploads in channels they cannot read.
    assert_eq!(
        create_as(&outsider, input("a.png", "image/png", 10, None))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    // Quota counts the original and its preview.
    let full = create_as(&owner, input("a.png", "image/png", 990, Some(20)))
        .await
        .unwrap_err();
    assert_eq!(
        (full.status, full.code),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("storage_full"))
    );

    let (status, Json(shot)) = create_as(&owner, input("shot.png", "image/png", 100, Some(100)))
        .await
        .unwrap();
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(shot["kind"], "image");
    assert_eq!(shot["storage"], json!({"used":200,"limit":1000}));
    assert_eq!(shot["upload"]["headers"]["content-type"], "image/png");
    assert!(
        shot["upload"]["headers"]["content-disposition"]
            .as_str()
            .unwrap()
            .contains("shot.png")
    );
    let shot_id = shot["id"].as_str().unwrap().to_owned();
    let complete_as = |who: &Principal, id: &str| {
        complete(
            State(state.clone()),
            Extension(who.clone()),
            Path(id.to_owned()),
            Query(CompletionOptions::default()),
        )
    };
    assert_eq!(
        complete_as(&owner, &shot_id).await.unwrap_err().status,
        StatusCode::CONFLICT
    );
    put(&shot, "upload", &png(100)).await;
    put(&shot, "previewUpload", &png(100)).await;
    assert_eq!(
        complete_as(&outsider, &shot_id).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    let described = complete_as(&owner, &shot_id).await.unwrap().0;
    assert_eq!(described["size"], 100);
    assert_eq!(described["preview"], json!({}));
    assert_eq!(complete_as(&owner, &shot_id).await.unwrap().0, described);

    // A renamed HTML file is refused and its reservation is queued for purge.
    let (_, Json(fake)) = create_as(&owner, input("fake.png", "image/png", 6, None))
        .await
        .unwrap();
    put(&fake, "upload", b"<html>").await;
    let fake_id = fake["id"].as_str().unwrap().to_owned();
    assert_eq!(
        complete_as(&owner, &fake_id).await.unwrap_err().status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Attachments link once, keep order, and gain signed URLs on the way out.
    let notes = b"BM notes, not a bitmap.";
    let (_, Json(doc)) = create_as(
        &owner,
        input("notes.txt", "text/plain", notes.len() as i64, None),
    )
    .await
    .unwrap();
    put(&doc, "upload", notes).await;
    let doc_id = doc["id"].as_str().unwrap().to_owned();
    let _ = complete_as(&owner, &doc_id).await.unwrap();
    assert_eq!(store.lock().unwrap()[&original_key(&doc_id)], notes);
    let client_message_id = Uuid::new_v4();
    let message = crate::chat::send_message_with_spoilers(
        &pool,
        &channel,
        "owner-chat",
        client_message_id,
        "",
        &[shot_id.clone(), doc_id.clone()],
        std::slice::from_ref(&shot_id),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    let attachments = &message["content"]["attachments"];
    assert_eq!(attachments[0]["id"], shot_id.as_str());
    assert_eq!(attachments[1]["kind"], "file");
    assert_eq!(attachments[0]["spoiler"], true);
    assert!(attachments[1].get("spoiler").is_none());
    assert!(
        attachments[0].get("url").is_none(),
        "stored payloads never contain URLs"
    );
    // An accepted but unacknowledged Send still retries successfully after the
    // unsent lifetime. Expiry must not run before idempotency lookup.
    sqlx::query(
        "UPDATE public.assets SET uploaded_at=now()-interval '25 hours' WHERE external_id=ANY($1)",
    )
    .bind([&shot_id, &doc_id])
    .execute(&pool)
    .await
    .unwrap();
    let retry = crate::chat::send_message_with_spoilers(
        &pool,
        &channel,
        "owner-chat",
        client_message_id,
        "",
        &[shot_id.clone(), doc_id.clone()],
        std::slice::from_ref(&shot_id),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(retry, message);
    for (spoilers, expected) in [
        (vec![], StatusCode::CONFLICT),
        (vec![doc_id.clone()], StatusCode::CONFLICT),
        (
            vec![shot_id.clone(), shot_id.clone()],
            StatusCode::BAD_REQUEST,
        ),
        (vec!["not-attached".into()], StatusCode::BAD_REQUEST),
    ] {
        let error = crate::chat::send_message_with_spoilers(
            &pool,
            &channel,
            "owner-chat",
            client_message_id,
            "",
            &[shot_id.clone(), doc_id.clone()],
            &spoilers,
            None,
            false,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.status, expected);
    }
    assert_eq!(
        crate::chat::send_message(
            &pool,
            &channel,
            "owner-chat",
            Uuid::new_v4(),
            "again",
            std::slice::from_ref(&doc_id),
            None,
            false,
            None
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        crate::chat::send_message(
            &pool,
            &channel,
            "owner-chat",
            Uuid::new_v4(),
            "",
            &[],
            None,
            false,
            None
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::BAD_REQUEST
    );
    let history =
        crate::chat::history_with(&pool, &channel, None, Some(owner.user.id), Some(&signer))
            .await
            .unwrap();
    let listed = &history["messages"][0]["content"]["attachments"];
    assert_eq!(listed[0]["spoiler"], true);
    assert!(
        listed[0]["previewUrl"]
            .as_str()
            .unwrap()
            .contains("/preview/")
    );
    assert!(
        listed[1]["url"]
            .as_str()
            .unwrap()
            .contains(&format!("/assets/{doc_id}?exp="))
    );
    // Pin and forward responses carry the message with fresh URLs too, like
    // a send's: clients keep them for the pinned list and the new forward.
    let app = crate::app(state.clone());
    let chat_request = |method: &str, path: String, body: Value| {
        let app = app.clone();
        let request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("x-caper-chat-token", "owner-chat")
            .header("authorization", "Bearer owner-account")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        async move {
            let response = tower::ServiceExt::oneshot(app, request).await.unwrap();
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
                .await
                .unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    let message_id = message["id"].as_str().unwrap();
    for (spoilers, expected) in [
        (json!([shot_id]), StatusCode::OK),
        (json!([]), StatusCode::CONFLICT),
    ] {
        let (status, response) = chat_request(
            "POST",
            format!("/api/chat/channels/{channel}/messages"),
            json!({"clientMessageId":client_message_id,"attachmentIds":[shot_id,doc_id],"spoilerAttachmentIds":spoilers}),
        ).await;
        assert_eq!(status, expected, "{response}");
        if status == StatusCode::OK {
            assert_eq!(response["content"]["attachments"][0]["spoiler"], true);
        }
    }
    let (status, edited) = chat_request(
        "PUT",
        format!("/api/chat/channels/{channel}/messages/{message_id}"),
        json!({"text":"edited files", "expectedRevision":1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["content"]["attachments"][0]["spoiler"], true);
    let (status, pinned) = chat_request(
        "PUT",
        format!("/api/chat/channels/{channel}/messages/{message_id}/pin"),
        json!({"active": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pinned}");
    assert!(
        pinned["message"]["content"]["attachments"][1]["url"]
            .as_str()
            .unwrap()
            .contains(&format!("/assets/{doc_id}?exp="))
    );
    let (status, forwarded) = chat_request(
        "POST",
        format!("/api/chat/channels/{channel}/forwards"),
        json!({"sourceChannelId": channel, "sourceMessageId": message_id,
            "clientMessageId": Uuid::new_v4()}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{forwarded}");
    assert_eq!(
        forwarded["forward"]["message"]["content"]["attachments"][0]["spoiler"],
        true
    );
    assert!(
        forwarded["forward"]["message"]["content"]["attachments"][1]["url"]
            .as_str()
            .unwrap()
            .contains(&format!("/assets/{doc_id}?exp="))
    );
    // So does the forwarded conversation the forward opens.
    let (status, conversation) = chat_request(
        "GET",
        format!(
            "/api/chat/channels/{channel}/forwards/{}/thread",
            forwarded["id"].as_str().unwrap()
        ),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{conversation}");
    for shown in [&conversation["root"], &conversation["source"]["message"]] {
        assert_eq!(shown["content"]["attachments"][0]["spoiler"], true);
        assert!(
            shown["content"]["attachments"][0]["previewUrl"]
                .as_str()
                .unwrap()
                .contains("/preview/"),
            "{shown}"
        );
    }

    let refreshed = urls(
        State(state.clone()),
        Extension(owner.clone()),
        Json(UrlsInput {
            ids: vec![shot_id.clone(), fake_id.clone()],
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(refreshed["urls"][&shot_id]["previewUrl"].is_string());
    assert!(
        refreshed["urls"][&shot_id]["url"]
            .as_str()
            .unwrap()
            .contains(&format!("/assets/{shot_id}?exp="))
    );
    assert!(refreshed["urls"].get(&fake_id).is_none());
    let hidden = urls(
        State(state.clone()),
        Extension(outsider.clone()),
        Json(UrlsInput {
            ids: vec![shot_id.clone()],
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(hidden["urls"], json!({}));

    // Readers of a channel the message was forwarded into can refresh its
    // files too, until that forward is deleted.
    let elsewhere_space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Elsewhere',$2) RETURNING id",
    )
    .bind(random_id(12))
    .bind(owner.user.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let elsewhere = random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&elsewhere)
        .bind(elsewhere_space)
        .execute(&pool)
        .await
        .unwrap();
    for user in [owner.user.id, outsider.user.id] {
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(elsewhere_space)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
            .bind(&elsewhere)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let (status, shared) = chat_request(
        "POST",
        format!("/api/chat/channels/{elsewhere}/forwards"),
        json!({"sourceChannelId": channel, "sourceMessageId": message_id,
            "clientMessageId": Uuid::new_v4()}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shared}");
    let refresh_as_outsider = || {
        urls(
            State(state.clone()),
            Extension(outsider.clone()),
            Json(UrlsInput {
                ids: vec![shot_id.clone(), fake_id.clone()],
            }),
        )
    };
    let forwarded_urls = refresh_as_outsider().await.unwrap().0;
    assert!(
        forwarded_urls["urls"][&shot_id]["url"]
            .as_str()
            .unwrap()
            .contains(&format!("/assets/{shot_id}?exp="))
    );
    assert!(forwarded_urls["urls"].get(&fake_id).is_none());
    sqlx::query("UPDATE public.messages SET deleted_at=now() WHERE external_id=$1")
        .bind(shared["id"].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(refresh_as_outsider().await.unwrap().0["urls"], json!({}));

    // Rejected and abandoned uploads are purged; quota is released only then.
    let before = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(before["used"], 100 + 100 + 6 + notes.len());
    let (_, Json(stale)) = create_as(&owner, input("stale.png", "image/png", 100, None))
        .await
        .unwrap();
    put(&stale, "upload", &png(100)).await;
    let _ = complete_as(&owner, stale["id"].as_str().unwrap())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE public.assets SET created_at = now() - interval '25 hours', uploaded_at = now() - interval '25 hours' WHERE external_id=$1",
    )
    .bind(stale["id"].as_str().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    // Expiry is enforced on Send even before the next cleanup tick.
    let expired = crate::chat::send_message(
        &pool,
        &channel,
        "owner-chat",
        Uuid::new_v4(),
        "keep this text",
        &[stale["id"].as_str().unwrap().to_owned()],
        None,
        false,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(
        (expired.status, expired.code),
        (StatusCode::CONFLICT, Some("attachment_unavailable"))
    );
    // A rejected upload keeps its reservation until its upload URL has
    // expired, so reusing the URL can't store bytes the quota stops counting.
    let fake_source = privacy::staged(&original_key(&fake_id));
    assert_eq!(purge(&assets).await.unwrap(), 1);
    assert!(store.lock().unwrap().contains_key(&fake_source));
    let held = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(held["used"], 100 + 100 + 6 + notes.len());
    sqlx::query(
        "UPDATE public.assets SET created_at = now() - interval '31 minutes' WHERE external_id=$1",
    )
    .bind(&fake_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(purge(&assets).await.unwrap(), 1);
    assert!(!store.lock().unwrap().contains_key(&fake_source));
    assert!(store.lock().unwrap().contains_key(&original_key(&shot_id)));
    let after = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(after["used"], 100 + 100 + notes.len());

    // Deleting a sent file hides it at once and purges after the delay; rows stay.
    sqlx::query("UPDATE public.assets SET deleted_at = now() WHERE external_id=$1")
        .bind(&doc_id)
        .execute(&pool)
        .await
        .unwrap();
    let history =
        crate::chat::history_with(&pool, &channel, None, Some(owner.user.id), Some(&signer))
            .await
            .unwrap();
    let listed = &history["messages"][0]["content"]["attachments"];
    assert_eq!(listed[1]["unavailable"], true);
    assert_eq!(listed[0]["spoiler"], true);
    assert!(listed[1].get("url").is_none());
    assert_eq!(purge(&assets).await.unwrap(), 0);
    sqlx::query(
        "UPDATE public.assets SET deleted_at = now() - interval '25 hours' WHERE external_id=$1",
    )
    .bind(&doc_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(purge(&assets).await.unwrap(), 1);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM public.assets")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 4);

    let cancel_as = |who: &Principal, id: &str| {
        cancel(
            State(state.clone()),
            Extension(who.clone()),
            Path(id.to_owned()),
        )
    };
    assert_eq!(
        cancel_as(&owner, &shot_id).await.unwrap_err().status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        cancel_as(&outsider, &shot_id).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        cancel_as(&owner, "missing").await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );

    // Both completed and incomplete removals release quota once their upload
    // URLs have expired, not a day later. Cancellation is idempotent and
    // prevents completion/Send.
    for completed in [false, true] {
        let (_, Json(removed)) =
            create_as(&owner, input("remove.png", "image/png", 100, Some(100)))
                .await
                .unwrap();
        let id = removed["id"].as_str().unwrap();
        put(&removed, "upload", &png(100)).await;
        put(&removed, "previewUpload", &png(100)).await;
        if completed {
            let _ = complete_as(&owner, id).await.unwrap();
        }
        assert_eq!(
            cancel_as(&outsider, id).await.unwrap_err().status,
            StatusCode::NOT_FOUND
        );
        for _ in 0..2 {
            assert_eq!(cancel_as(&owner, id).await.unwrap(), StatusCode::NO_CONTENT);
        }
        assert_eq!(
            complete_as(&owner, id).await.unwrap_err().status,
            StatusCode::NOT_FOUND
        );
        let refused = crate::chat::send_message(
            &pool,
            &channel,
            "owner-chat",
            Uuid::new_v4(),
            "unsent",
            &[id.to_owned()],
            None,
            false,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(refused.code, Some("attachment_unavailable"));
        assert_eq!(
            usage(State(state.clone()), Extension(owner.clone()))
                .await
                .unwrap()
                .0["used"],
            400
        );
        // The upload URL could still store bytes again until it expires.
        assert_eq!(purge(&assets).await.unwrap(), 0);
        assert!(store.lock().unwrap().contains_key(&original_key(id)) || !completed);
        sqlx::query(
            "UPDATE public.assets SET created_at = now() - interval '31 minutes' WHERE external_id=$1",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        let failed_key = if completed {
            preview_key(id)
        } else {
            privacy::staged(&original_key(id))
        };
        failures.lock().unwrap().insert(failed_key.clone());
        assert_eq!(purge(&assets).await.unwrap(), 0);
        assert!(store.lock().unwrap().contains_key(&failed_key));
        assert_eq!(
            usage(State(state.clone()), Extension(owner.clone()))
                .await
                .unwrap()
                .0["used"],
            400,
            "both objects must be deleted before quota is released"
        );
        assert_eq!(purge(&assets).await.unwrap(), 1);
        assert!(!store.lock().unwrap().contains_key(&original_key(id)));
        assert!(!store.lock().unwrap().contains_key(&preview_key(id)));
        assert_eq!(
            usage(State(state.clone()), Extension(owner.clone()))
                .await
                .unwrap()
                .0["used"],
            200
        );
        // Even a very late PUT must not recreate a permanently forgotten orphan.
        sqlx::query("UPDATE public.assets SET deleted_at=now()-interval '30 days', purged_at=now()-interval '29 days' WHERE external_id=$1")
            .bind(id).execute(&pool).await.unwrap();
        let purged_at: DateTime<Utc> =
            sqlx::query_scalar("SELECT purged_at FROM public.assets WHERE external_id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        put(&removed, "upload", &png(100)).await;
        put(&removed, "previewUpload", &png(100)).await;
        PurgeSweep::default().run(&assets).await.unwrap();
        assert!(
            !store
                .lock()
                .unwrap()
                .contains_key(&privacy::staged(&original_key(id)))
        );
        assert!(
            !store
                .lock()
                .unwrap()
                .contains_key(&privacy::staged(&preview_key(id)))
        );
        assert!(!store.lock().unwrap().contains_key(&original_key(id)));
        assert!(!store.lock().unwrap().contains_key(&preview_key(id)));
        assert_eq!(
            sqlx::query_scalar::<_, DateTime<Utc>>(
                "SELECT purged_at FROM public.assets WHERE external_id=$1"
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap(),
            purged_at
        );
        assert!(
            store.lock().unwrap().contains_key(&original_key(&shot_id)),
            "sweeps never delete sent objects"
        );
    }

    // Concurrent Send and removal have exactly one winner; cancellation must
    // never make an accepted message's attachment unavailable.
    let (_, Json(racing)) = create_as(&owner, input("race.txt", "text/plain", 5, None))
        .await
        .unwrap();
    let race_id = racing["id"].as_str().unwrap();
    put(&racing, "upload", b"hello").await;
    let _ = complete_as(&owner, race_id).await.unwrap();
    let ids = [race_id.to_owned()];
    let (sent, cancelled) = tokio::join!(
        crate::chat::send_message(
            &pool,
            &channel,
            "owner-chat",
            Uuid::new_v4(),
            "racing",
            &ids,
            None,
            false,
            None
        ),
        cancel_as(&owner, race_id)
    );
    match sent {
        Ok(_) => {
            assert_eq!(cancelled.unwrap_err().status, StatusCode::CONFLICT);
            assert_eq!(purge(&assets).await.unwrap(), 0);
            assert!(store.lock().unwrap().contains_key(&original_key(race_id)));
            // Fixture cleanup follows sent-file retention, not cancellation.
            sqlx::query("UPDATE public.assets SET deleted_at=now()-interval '25 hours' WHERE external_id=$1")
                .bind(race_id).execute(&pool).await.unwrap();
        }
        Err(error) => {
            assert_eq!(error.code, Some("attachment_unavailable"));
            assert_eq!(cancelled.unwrap(), StatusCode::NO_CONTENT);
            // Fixture cleanup waits for the upload URL to expire.
            sqlx::query("UPDATE public.assets SET created_at=now()-interval '31 minutes' WHERE external_id=$1")
                .bind(race_id).execute(&pool).await.unwrap();
        }
    }
    assert_eq!(purge(&assets).await.unwrap(), 1);

    // Reconciliation progresses beyond a full batch and wraps to revisit old
    // keys; arrivals during a pass must not extend its fixed ceiling.
    sqlx::query("INSERT INTO public.assets (external_id,owner_id,purpose,channel_id,kind,content_type,filename,byte_size,deleted_at,purged_at)
        SELECT 'sweep-' || n,$1,'attachment',c.id,'file','text/plain','sweep.txt',1,now(),now()
        FROM public.channels c CROSS JOIN generate_series(1,30) n WHERE c.external_id=$2")
        .bind(owner.user.id).bind(&channel).execute(&pool).await.unwrap();
    for n in 1..=30 {
        store
            .lock()
            .unwrap()
            .insert(original_key(&format!("sweep-{n}")), vec![1]);
    }
    let mut sweep = PurgeSweep::default();
    failures.lock().unwrap().insert(original_key("sweep-1"));
    sweep.run(&assets).await.unwrap();
    assert!(
        store
            .lock()
            .unwrap()
            .contains_key(&original_key("sweep-30"))
    );
    sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,channel_id,kind,content_type,filename,byte_size,deleted_at,purged_at)
        SELECT 'sweep-new',owner_id,purpose,channel_id,kind,content_type,filename,byte_size,deleted_at,purged_at
        FROM public.assets WHERE external_id='sweep-1'")
        .execute(&pool).await.unwrap();
    store
        .lock()
        .unwrap()
        .insert(original_key("sweep-new"), vec![1]);
    // Recreate an early key after it was already visited in this pass.
    store
        .lock()
        .unwrap()
        .insert(original_key("sweep-1"), vec![2]);
    sweep.run(&assets).await.unwrap();
    assert!(
        !store
            .lock()
            .unwrap()
            .contains_key(&original_key("sweep-30"))
    );
    assert!(store.lock().unwrap().contains_key(&original_key("sweep-1")));
    assert!(
        store
            .lock()
            .unwrap()
            .contains_key(&original_key("sweep-new")),
        "new arrivals wait for the next pass"
    );
    sweep.run(&assets).await.unwrap();
    assert!(!store.lock().unwrap().contains_key(&original_key("sweep-1")));
    sweep.run(&assets).await.unwrap();
    assert!(
        !store
            .lock()
            .unwrap()
            .contains_key(&original_key("sweep-new"))
    );

    exercise_media_privacy(state.clone(), &owner, &channel, &store, &delays).await;

    // Scripted floods hit the pending and per-minute reservation limits.
    sqlx::query("UPDATE public.assets SET created_at = now() - interval '2 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    let mut accepted = 0;
    let limited = loop {
        match create_as(&owner, input("tiny.txt", "text/plain", 1, None)).await {
            Ok(_) => accepted += 1,
            Err(error) => break error,
        }
    };
    assert_eq!(accepted, MAX_PENDING);
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    let usage = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(usage["compression"]["imageQuality"], 92);

    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

fn media_tool(program: &str, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn image_fixture(extension: &str, width: u16, height: u16) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join(format!("image.{extension}"));
    media_tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={width}x{height}:rate=5"),
            "-frames:v",
            "1",
            "-threads",
            "1",
            output.to_str().unwrap(),
        ],
    );
    std::fs::read(output).unwrap()
}

/// Exercise the same reservation/PUT/completion contract every client uses,
/// with actual codecs and tag writers, not mocked sanitizer results.
async fn exercise_media_privacy(
    mut state: AppState,
    owner: &Principal,
    channel: &str,
    store: &Store,
    delays: &ReadDelays,
) {
    state.assets.as_mut().unwrap().quota_bytes = 64 * 1024 * 1024;
    let assets = state.assets.as_ref().unwrap();
    sqlx::query("UPDATE public.assets SET created_at=now()-interval '2 minutes'")
        .execute(&assets.pool)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let private = "PRIVATE_CAPER_LOCATION_40N";
    let mut fixtures = Vec::new();
    for (extension, mime) in [
        ("jpg", "image/jpeg"),
        ("png", "image/png"),
        ("webp", "image/webp"),
        ("avif", "image/avif"),
    ] {
        let path = dir.path().join(format!("source.{extension}"));
        std::fs::write(&path, image_fixture(extension, 32, 24)).unwrap();
        media_tool(
            "exiftool",
            &[
                "-overwrite_original",
                &format!("-XMP:Description={private}"),
                path.to_str().unwrap(),
            ],
        );
        if extension == "jpg" {
            media_tool(
                "exiftool",
                &[
                    "-overwrite_original",
                    "-GPSLatitude=40.6892",
                    "-GPSLongitude=74.0445",
                    "-Orientation#=6",
                    path.to_str().unwrap(),
                ],
            );
        }
        fixtures.push((mime, path));
    }
    // TIFF-based raws, JPEG 2000 and the like keep their own tags; only the
    // identifying ones go, and the pixels stay identical.
    for (extension, mime) in [("tif", "image/tiff"), ("jp2", "image/jp2")] {
        let path = dir.path().join(format!("tagged.{extension}"));
        std::fs::write(&path, image_fixture(extension, 32, 24)).unwrap();
        media_tool(
            "exiftool",
            &[
                "-overwrite_original",
                &format!("-XMP:Description={private}"),
                &format!("-SerialNumber={private}"),
                &format!("-Artist={private}"),
                "-GPSLatitude=40.6892",
                "-GPSLatitudeRef=N",
                "-Make=Caper Test Camera",
                path.to_str().unwrap(),
            ],
        );
        fixtures.push((mime, path));
    }
    let gif = dir.path().join("animated.gif");
    media_tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=32x24:rate=5",
            "-t",
            "0.6",
            "-threads",
            "1",
            "-loop",
            "3",
            gif.to_str().unwrap(),
        ],
    );
    media_tool(
        "exiftool",
        &[
            "-overwrite_original",
            &format!("-Comment={private}"),
            gif.to_str().unwrap(),
        ],
    );
    fixtures.push(("image/gif", gif));
    for (extension, mime, video, audio) in [
        ("mp4", "video/mp4", "libx264", "aac"),
        ("mov", "video/quicktime", "libx264", "aac"),
        ("webm", "video/webm", "libvpx-vp9", "libopus"),
    ] {
        let path = dir.path().join(format!("video.{extension}"));
        media_tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=32x24:rate=5",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=730:sample_rate=48000",
                "-t",
                "0.6",
                "-threads",
                "1",
                "-c:v",
                video,
                "-c:a",
                audio,
                "-metadata",
                &format!("title={private}"),
                "-metadata",
                "creation_time=2021-04-03T01:02:03Z",
                "-metadata:s:v:0",
                &format!("title={private}"),
                path.to_str().unwrap(),
            ],
        );
        if extension == "mov" {
            // iPhone-like location, rotated video, a timed GPS/data track and
            // top-level UUID payload: global-tag deletion alone misses these.
            let gps = dir.path().join("gps.bin");
            std::fs::write(&gps, private).unwrap();
            let tagged = dir.path().join("timed.mov");
            media_tool(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-i",
                    path.to_str().unwrap(),
                    "-f",
                    "data",
                    "-i",
                    gps.to_str().unwrap(),
                    "-map",
                    "0",
                    "-map",
                    "1",
                    "-c",
                    "copy",
                    "-tag:d",
                    "gpmd",
                    "-metadata:s:v:0",
                    "rotate=90",
                    "-metadata",
                    "location=+40.6892-074.0445/",
                    tagged.to_str().unwrap(),
                ],
            );
            let mut bytes = std::fs::read(&tagged).unwrap();
            bytes.extend(((8 + 16 + private.len()) as u32).to_be_bytes());
            bytes.extend(b"uuid");
            bytes.extend([9; 16]);
            bytes.extend(private.as_bytes());
            std::fs::write(&path, bytes).unwrap();
        }
        fixtures.push((mime, path));
    }
    for (extension, mime, codec) in [
        ("mp3", "audio/mpeg", "libmp3lame"),
        ("m4a", "audio/mp4", "aac"),
        ("aac", "audio/aac", "aac"),
        ("ogg", "audio/ogg", "libvorbis"),
        ("wav", "audio/wav", "pcm_s16le"),
        ("flac", "audio/flac", "flac"),
        ("aiff", "audio/aiff", "pcm_s16be"),
    ] {
        let path = dir.path().join(format!("audio.{extension}"));
        let title = format!("title={private}");
        let mut args = vec![
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=730:sample_rate=48000",
            "-t",
            "0.6",
            "-threads",
            "1",
            "-c:a",
            codec,
            "-metadata",
            &title,
        ];
        if extension == "aac" {
            args.extend(["-write_id3v2", "1"]);
        }
        args.push(path.to_str().unwrap());
        media_tool("ffmpeg", &args);
        fixtures.push((mime, path));
    }
    fixtures.push(("application/octet-stream", fixtures[0].1.clone()));
    let before = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0["used"]
        .as_i64()
        .unwrap();
    let mut stored = 0;
    let mut ids = Vec::new();
    for (mime, path) in fixtures {
        let source = std::fs::read(&path).unwrap();
        assert!(
            String::from_utf8_lossy(&source).contains(private),
            "{mime}: fixture must contain private metadata"
        );
        let preview =
            (mime == "video/mp4").then(|| std::fs::read(dir.path().join("source.jpg")).unwrap());
        let input = serde_json::from_value(json!({"channelId":channel,"filename":"upload.bin","contentType":mime,"byteSize":source.len(),
            "preview":preview.as_ref().map(|p|json!({"contentType":"image/jpeg","byteSize":p.len()}))})).unwrap();
        let (_, Json(reserved)) =
            create(State(state.clone()), Extension(owner.clone()), Json(input))
                .await
                .unwrap();
        let id = reserved["id"].as_str().unwrap();
        ids.push(id.to_owned());
        put(&reserved, "upload", &source).await;
        if let Some(p) = &preview {
            put(&reserved, "previewUpload", p).await;
        }
        assert!(
            !store.lock().unwrap().contains_key(&original_key(id)),
            "no downloadable source before completion"
        );
        if mime == "video/mp4" {
            delays
                .lock()
                .unwrap()
                .insert(privacy::staged(&original_key(id)), Duration::from_secs(12));
        }
        let first = complete(
            State(state.clone()),
            Extension(owner.clone()),
            Path(id.to_owned()),
            Query(CompletionOptions::default()),
        )
        .await;
        let completed = if mime == "video/mp4" {
            assert_eq!(first.unwrap_err().status, StatusCode::CONFLICT);
            // The HTTP response must not cancel the worker. Let it publish
            // without another complete request restarting the work; wait for
            // the DB commit that follows the object upload too.
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if store.lock().unwrap().contains_key(&original_key(id)) {
                        match complete(
                            State(state.clone()),
                            Extension(owner.clone()),
                            Path(id.to_owned()),
                            Query(CompletionOptions::default()),
                        )
                        .await
                        {
                            Err(err) if err.status == StatusCode::CONFLICT => {}
                            other => return other,
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("background cleaning must survive its HTTP response")
        } else {
            first
        };
        let Json(done) = completed.unwrap_or_else(|error| panic!("{mime}: {error:?}"));
        let cleaned = store.lock().unwrap()[&original_key(id)].clone();
        assert_eq!(done["size"], cleaned.len());
        stored += cleaned.len() as i64;
        assert!(
            !String::from_utf8_lossy(&cleaned).contains(private),
            "{mime}: raw private bytes removed"
        );
        assert!(
            !store
                .lock()
                .unwrap()
                .contains_key(&privacy::staged(&original_key(id)))
        );
        let output = dir.path().join(format!(
            "clean-{}",
            path.file_name().unwrap().to_str().unwrap()
        ));
        std::fs::write(&output, &cleaned).unwrap();
        // ExifTool does not recognise raw ADTS AAC after its ID3 is removed.
        // That case is checked by the raw marker and packet hashes below.
        if mime != "audio/aac" {
            let tags = media_tool(
                "exiftool",
                &[
                    "-j",
                    "-a",
                    "-GPS:all",
                    "-XMP:all",
                    "-Comment",
                    "-Title",
                    "-CreationDate",
                    "-CreateDate",
                    output.to_str().unwrap(),
                ],
            );
            let tags = String::from_utf8(tags).unwrap();
            assert!(
                !tags.contains(private)
                    && !tags.contains("GPSLatitude")
                    && !tags.contains("2021:04:03"),
                "{mime}: {tags}"
            );
        }
        if matches!(mime, "image/tiff" | "image/jp2") {
            // A targeted strip, not a wipe: the camera's own tags survive.
            let make = media_tool("exiftool", &["-s3", "-Make", output.to_str().unwrap()]);
            assert_eq!(String::from_utf8(make).unwrap().trim(), "Caper Test Camera");
        }
        if mime.starts_with("image/") || mime == "application/octet-stream" {
            let frames = |p: &std::path::Path| {
                let data = media_tool(
                    "ffmpeg",
                    &[
                        "-nostdin",
                        "-v",
                        "error",
                        "-threads",
                        "1",
                        "-i",
                        p.to_str().unwrap(),
                        "-threads",
                        "1",
                        "-f",
                        "framemd5",
                        "-",
                    ],
                );
                String::from_utf8(data)
                    .unwrap()
                    .lines()
                    .filter(|l| !l.starts_with('#'))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                frames(&path),
                frames(&output),
                "{mime}: pixels, frames and timing unchanged"
            );
            if mime == "image/gif" {
                let loops = |p: &std::path::Path| {
                    media_tool(
                        "exiftool",
                        &["-s3", "-AnimationIterations", p.to_str().unwrap()],
                    )
                };
                assert_eq!(loops(&path), loops(&output));
            }
        } else {
            let probe = |p: &std::path::Path| -> Value {
                serde_json::from_slice(&media_tool(
                    "ffprobe",
                    &[
                        "-v",
                        "error",
                        "-show_streams",
                        "-show_packets",
                        "-show_data_hash",
                        "sha256",
                        "-of",
                        "json",
                        p.to_str().unwrap(),
                    ],
                ))
                .unwrap()
            };
            let original = probe(&path);
            let result = probe(&output);
            for stream in original["streams"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["codec_type"] == "video" || s["codec_type"] == "audio")
            {
                let index = stream["index"].as_u64().unwrap();
                let hashes = |p: &Value| {
                    p["packets"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|packet| packet["stream_index"] == index)
                        .map(|packet| packet["data_hash"].clone())
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    hashes(&original),
                    hashes(&result),
                    "{mime}: compressed samples unchanged"
                );
                assert_eq!(
                    stream.get("side_data_list"),
                    result["streams"][index as usize].get("side_data_list"),
                    "{mime}: rotation/colour preserved"
                );
            }
            assert!(
                result["streams"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|s| s["codec_type"] == "video" || s["codec_type"] == "audio")
            );
        }
        if preview.is_some() {
            let bytes = store.lock().unwrap()[&preview_key(id)].clone();
            assert!(
                !String::from_utf8_lossy(&bytes).contains(private),
                "preview is cleaned too"
            );
            stored += bytes.len() as i64;
        }
        // An upload URL still lives for 15 minutes. Replaying it must not
        // replace the published object, even if completion is retried.
        put(&reserved, "upload", &source).await;
        let _ = complete(
            State(state.clone()),
            Extension(owner.clone()),
            Path(id.to_owned()),
            Query(CompletionOptions::default()),
        )
        .await
        .unwrap();
        assert_eq!(store.lock().unwrap()[&original_key(id)], cleaned);
        eprintln!(
            "privacy {mime}: {} -> {} bytes; media preserved, private tags removed",
            source.len(),
            cleaned.len()
        );
    }
    assert_eq!(
        usage(State(state.clone()), Extension(owner.clone()))
            .await
            .unwrap()
            .0["used"],
        before + stored
    );
    sqlx::query(
        "UPDATE public.assets SET created_at=now()-interval '31 minutes' WHERE external_id=ANY($1)",
    )
    .bind(&ids)
    .execute(&assets.pool)
    .await
    .unwrap();
    let mut sweep = PurgeSweep::default();
    loop {
        sweep.run(assets).await.unwrap();
        if sweep.ceiling.is_none() {
            break;
        }
    }
    for id in &ids {
        assert!(
            !store
                .lock()
                .unwrap()
                .contains_key(&privacy::staged(&original_key(id)))
        );
        assert!(store.lock().unwrap().contains_key(&original_key(id)));
    }
    let bitmap = image_fixture("bmp", 32, 24);
    for (mime, source) in [
        ("video/mp4", b"\0\0\0\x10ftypisom\0\0\0\0".as_slice()),
        (
            "image/svg+xml",
            b"<svg><metadata>private</metadata></svg>".as_slice(),
        ),
        (
            "application/octet-stream",
            b"II\x2a\0private TIFF metadata".as_slice(),
        ),
        (
            "application/octet-stream",
            b"IIU\0private RW2 metadata".as_slice(),
        ),
        ("application/octet-stream", bitmap.as_slice()),
    ] {
        let input = serde_json::from_value(json!({"channelId":channel,"filename":"bad.bin","contentType":mime,"byteSize":source.len()})).unwrap();
        let (_, Json(reserved)) =
            create(State(state.clone()), Extension(owner.clone()), Json(input))
                .await
                .unwrap();
        let id = reserved["id"].as_str().unwrap();
        ids.push(id.to_owned());
        put(&reserved, "upload", source).await;
        assert_eq!(
            complete(
                State(state.clone()),
                Extension(owner.clone()),
                Path(id.to_owned()),
                Query(CompletionOptions::default()),
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert!(
            !store.lock().unwrap().contains_key(&original_key(id)),
            "never fall back to an unsafe source"
        );
    }
    sqlx::query("UPDATE public.assets SET deleted_at=now() WHERE external_id=ANY($1)")
        .bind(&ids)
        .execute(&assets.pool)
        .await
        .unwrap();
    // Unsent files are purged once their upload URLs have expired.
    sqlx::query("UPDATE public.assets SET created_at=now()-interval '31 minutes' WHERE deleted_at IS NOT NULL AND message_id IS NULL")
        .execute(&assets.pool)
        .await
        .unwrap();
    while purge(assets).await.unwrap() > 0 {}
}

fn gif(width: u16, height: u16, size: usize) -> Vec<u8> {
    let mut bytes = image_fixture("gif", width, height);
    assert_eq!(bytes.pop(), Some(0x3b));
    bytes.extend([0x21, 0xfe]); // comment extension
    for block in vec![b'x'; size].chunks(255) {
        bytes.push(block.len() as u8);
        bytes.extend(block);
    }
    bytes.extend([0, 0x3b]);
    bytes
}

fn sized_png(width: u32, height: u32, size: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.resize(size, 0);
    bytes
}

/// A real camera-like JPEG: its frame header sits behind a large APP1 segment.
fn camera_jpeg(width: u16, height: u16) -> Vec<u8> {
    let original = image_fixture("jpg", width, height);
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1, 0x4e, 0x22];
    bytes.resize(bytes.len() + 0x4e20, b'x');
    bytes.extend(&original[2..]);
    bytes
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn pictures_apply_on_completion_are_kept_outside_quota_and_sign_on_the_way_out() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL")
        .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("pictures_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();

    let mut people = Vec::new();
    for name in ["Owner", "Outsider"] {
        let external = random_id(12);
        let (id, avatar): (i64, i16) = sqlx::query_as("INSERT INTO public.users(external_id,username,display_name) VALUES($1,lower($2),$2) RETURNING id,avatar_id")
            .bind(&external).bind(name).fetch_one(&pool).await.unwrap();
        people.push((principal(id, &external), avatar));
    }
    let (owner, mascot) = people[0].clone();
    let outsider = people[1].0.clone();
    let space_external = random_id(12);
    let space_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Friends',$2) RETURNING id",
    )
    .bind(&space_external)
    .bind(owner.user.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space_id)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();

    let (endpoint, store, _, _) = fake_r2().await;
    // A tiny file quota: pictures must not count against it.
    let assets = Assets::new(
        pool.clone(),
        R2::new(endpoint, "test".into(), "key".into(), "secret".into()),
        100,
    );
    let signer = Arc::new(CdnSigner::new("https://cdn.test".into(), vec![9; 32]));
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.assets = Some(assets.clone());
    let mut chat = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    chat.cdn = Some(signer.clone());
    state.chat = Some(chat);

    let picture = |purpose: &str, content_type: &str, size: usize, side: i32| {
        let mut input = json!({"purpose": purpose, "filename": "picture", "contentType": content_type,
            "byteSize": size, "width": side, "height": side});
        if purpose == "spaceIcon" || purpose == "emoji" {
            input["spaceId"] = json!(space_external);
        }
        serde_json::from_value::<CreateInput>(input).unwrap()
    };
    let create_as = |who: &Principal, input: CreateInput| {
        create(State(state.clone()), Extension(who.clone()), Json(input))
    };
    let complete_as = |who: &Principal, id: &str| {
        complete(
            State(state.clone()),
            Extension(who.clone()),
            Path(id.to_owned()),
            Query(CompletionOptions::default()),
        )
    };
    let code = |error: ApiError| (error.status, error.code);
    let select = |who: &Principal, target: &str, current: Option<&str>| {
        crate::pictures::select_avatar(
            State(state.clone()),
            Extension(who.clone()),
            Json(crate::pictures::SelectAvatar {
                avatar_asset: target.to_owned(),
                expected_avatar_asset: json!(current),
            }),
        )
    };
    let gallery = |who: &Principal, cursor: Option<String>| {
        crate::pictures::avatar_history(
            State(state.clone()),
            Extension(who.clone()),
            axum::extract::Query(crate::pictures::AvatarHistoryQuery { cursor }),
        )
    };
    assert_eq!(
        gallery(&owner, None).await.unwrap().0,
        json!({"pictures": [], "nextCursor": null})
    );
    assert_eq!(
        select(&owner, "missing", None).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );

    // Reservations: type, size, dimensions and targets are checked first.
    assert_eq!(
        code(
            create_as(&owner, picture("avatar", "image/avif", 10, 10))
                .await
                .unwrap_err()
        ),
        (StatusCode::BAD_REQUEST, Some("picture_type"))
    );
    // Still and animated pictures share the 5 MiB ceiling.
    for (content_type, size) in [
        ("image/jpeg", crate::pictures::STILL_MAX_BYTES + 1),
        ("image/png", crate::pictures::ANIMATED_MAX_BYTES + 1),
    ] {
        assert_eq!(
            code(
                create_as(&owner, picture("avatar", content_type, size as usize, 10))
                    .await
                    .unwrap_err()
            ),
            (StatusCode::PAYLOAD_TOO_LARGE, Some("picture_too_large")),
            "{content_type}"
        );
    }
    assert_eq!(
        create_as(&owner, picture("avatar", "image/gif", 100, 1025))
            .await
            .unwrap_err()
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        create_as(&outsider, picture("spaceIcon", "image/gif", 100, 100))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    let with_channel: CreateInput =
        serde_json::from_value(json!({"purpose":"avatar","channelId":"x",
        "filename":"a","contentType":"image/png","byteSize":10,"width":1,"height":1}))
        .unwrap();
    assert_eq!(
        create_as(&owner, with_channel).await.unwrap_err().status,
        StatusCode::BAD_REQUEST
    );

    // A GIF far larger than the file quota keeps its frames and applies on completion.
    let first_gif = gif(480, 480, 4000);
    let (status, Json(first)) =
        create_as(&owner, picture("avatar", "image/gif", first_gif.len(), 480))
            .await
            .unwrap();
    assert_eq!(status, StatusCode::CREATED);
    assert!(first.get("storage").is_none());
    let first_id = first["id"].as_str().unwrap().to_owned();
    assert_eq!(first_id.len(), crate::pictures::ID_LENGTH);
    assert_eq!(first["upload"]["headers"]["content-type"], "image/gif");
    put(&first, "upload", &first_gif).await;
    let done = complete_as(&owner, &first_id).await.unwrap().0;
    assert_eq!(done["account"]["avatarAsset"], first_id.as_str());
    assert_eq!(done["account"]["avatarId"], mascot);
    assert!(done["account"].get("canRestoreAvatar").is_none());
    assert_eq!(
        gallery(&owner, None).await.unwrap().0["pictures"],
        json!([{"avatarAsset": first_id}])
    );
    let usage_now = usage(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(usage_now["used"], 0);

    // A newer picture wins; a late retry of the older completion never undoes it.
    let photo = camera_jpeg(640, 480);
    let (_, Json(second)) = create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
        .await
        .unwrap();
    let second_id = second["id"].as_str().unwrap().to_owned();
    put(&second, "upload", &photo).await;
    assert_eq!(
        complete_as(&owner, &second_id).await.unwrap().0["account"]["avatarAsset"],
        second_id.as_str()
    );
    assert_eq!(
        complete_as(&owner, &first_id).await.unwrap().0["account"]["avatarAsset"],
        second_id.as_str()
    );
    // Select a nonadjacent picture, not an inferred previous candidate.
    let (_, Json(third)) = create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
        .await
        .unwrap();
    let third_id = third["id"].as_str().unwrap();
    put(&third, "upload", &photo).await;
    assert_eq!(
        complete_as(&owner, third_id).await.unwrap().0["account"]["avatarAsset"],
        third_id
    );
    assert_eq!(
        select(&owner, &first_id, Some(third_id)).await.unwrap().0["avatarAsset"],
        first_id
    );
    assert_eq!(
        select(&owner, &second_id, Some(third_id))
            .await
            .unwrap_err()
            .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        select(&outsider, &first_id, None).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        gallery(&outsider, None).await.unwrap().0["pictures"],
        json!([])
    );
    // A reservation predating a selection may finish, but must not apply.
    let (_, Json(late)) = create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
        .await
        .unwrap();
    put(&late, "upload", &photo).await;
    assert_eq!(
        select(&owner, third_id, Some(&first_id)).await.unwrap().0["avatarAsset"],
        third_id
    );
    assert_eq!(
        complete_as(&owner, late["id"].as_str().unwrap())
            .await
            .unwrap()
            .0["account"]["avatarAsset"],
        third_id
    );
    let (_, Json(pending_remove)) =
        create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
            .await
            .unwrap();
    put(&pending_remove, "upload", &photo).await;
    let removed = crate::pictures::remove_avatar(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert!(removed.get("avatarAsset").is_none());
    assert!(
        complete_as(&owner, pending_remove["id"].as_str().unwrap())
            .await
            .unwrap()
            .0["account"]
            .get("avatarAsset")
            .is_none()
    );
    assert_eq!(
        select(&owner, third_id, None).await.unwrap().0["avatarAsset"],
        third_id
    );
    // Invalid retained pictures are neither listed nor selectable.
    for column in ["deleted_at", "purged_at", "uploaded_at"] {
        let value = if column == "uploaded_at" {
            "NULL"
        } else {
            "now()"
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE public.assets SET {column}={value} WHERE external_id=$1"
        )))
        .bind(&first_id)
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            !gallery(&owner, None).await.unwrap().0["pictures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["avatarAsset"] == first_id)
        );
        assert_eq!(
            select(&owner, &first_id, Some(third_id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let value = if column == "uploaded_at" {
            "now()"
        } else {
            "NULL"
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE public.assets SET {column}={value} WHERE external_id=$1"
        )))
        .bind(&first_id)
        .execute(&pool)
        .await
        .unwrap();
    }
    let history_channel: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'history') RETURNING id",
    ).bind(random_id(12)).bind(space_id).fetch_one(&pool).await.unwrap();
    for purpose in ["attachment", "space_icon"] {
        sqlx::query(
            "UPDATE public.assets SET purpose=$2,space_id=$3,channel_id=$4 WHERE external_id=$1",
        )
        .bind(&first_id)
        .bind(purpose)
        .bind(space_id)
        .bind(history_channel)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            select(&owner, &first_id, Some(third_id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert!(
            !gallery(&owner, None).await.unwrap().0["pictures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["avatarAsset"] == first_id)
        );
    }
    sqlx::query("UPDATE public.assets SET purpose='avatar',space_id=NULL,channel_id=NULL WHERE external_id=$1")
        .bind(&first_id)
        .execute(&pool)
        .await
        .unwrap();
    // Uploads finishing out of order: the later choice wins even when the
    // earlier one completes last, and the earlier one is kept, not discarded.
    let mut chosen = Vec::new();
    for _ in 0..2 {
        let (_, Json(reserved)) =
            create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
                .await
                .unwrap();
        put(&reserved, "upload", &photo).await;
        chosen.push(reserved["id"].as_str().unwrap().to_owned());
    }
    let [earlier, later] = chosen.as_slice() else {
        unreachable!()
    };
    assert_eq!(
        complete_as(&owner, later).await.unwrap().0["account"]["avatarAsset"],
        later.as_str()
    );
    let done = complete_as(&owner, earlier).await.unwrap().0;
    assert_eq!(done["id"], earlier.as_str());
    assert_eq!(done["account"]["avatarAsset"], later.as_str());
    let (current, kept): (Option<String>, bool) = sqlx::query_as(
        "SELECT u.avatar_asset, a.uploaded_at IS NOT NULL AND a.deleted_at IS NULL
         FROM public.users u, public.assets a WHERE u.id=$1 AND a.external_id=$2",
    )
    .bind(owner.user.id)
    .bind(earlier)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(current.as_deref(), Some(later.as_str()));
    assert!(kept);
    // The rest of this test follows the current picture.
    let second_id = later.clone();
    // Applied pictures cannot be cancelled; pending ones can.
    assert_eq!(
        cancel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(second_id.clone())
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::CONFLICT
    );
    let (_, Json(dropped)) = create_as(&owner, picture("avatar", "image/png", 50, 10))
        .await
        .unwrap();
    assert_eq!(
        cancel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(dropped["id"].as_str().unwrap().to_owned())
        )
        .await
        .unwrap(),
        StatusCode::NO_CONTENT
    );

    // Real pixel size comes from the stored bytes, not the reservation.
    let (_, Json(huge)) = create_as(&owner, picture("avatar", "image/png", 64, 100))
        .await
        .unwrap();
    put(&huge, "upload", &sized_png(4000, 10, 64)).await;
    let huge_id = huge["id"].as_str().unwrap().to_owned();
    assert_eq!(
        code(complete_as(&owner, &huge_id).await.unwrap_err()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("picture_invalid"))
    );
    let (_, Json(fake)) = create_as(&owner, picture("avatar", "image/png", 6, 10))
        .await
        .unwrap();
    put(&fake, "upload", b"<html>").await;
    assert_eq!(
        code(
            complete_as(&owner, fake["id"].as_str().unwrap())
                .await
                .unwrap_err()
        ),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("picture_invalid"))
    );
    let current: Option<String> =
        sqlx::query_scalar("SELECT avatar_asset FROM public.users WHERE id=$1")
            .bind(owner.user.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current.as_deref(), Some(second_id.as_str()));

    // Space icons apply to spaces the uploader still owns.
    let icon_bytes = image_fixture("png", 256, 256);
    let (_, Json(icon)) = create_as(
        &owner,
        picture("spaceIcon", "image/png", icon_bytes.len(), 256),
    )
    .await
    .unwrap();
    put(&icon, "upload", &icon_bytes).await;
    let icon_id = icon["id"].as_str().unwrap().to_owned();
    let applied = complete_as(&owner, &icon_id).await.unwrap().0;
    assert_eq!(applied["space"]["iconAsset"], icon_id.as_str());
    assert_eq!(applied["space"]["id"], space_external.as_str());
    let (_, Json(late)) = create_as(
        &owner,
        picture("spaceIcon", "image/png", icon_bytes.len(), 256),
    )
    .await
    .unwrap();
    put(&late, "upload", &icon_bytes).await;
    sqlx::query("UPDATE public.spaces SET owner_id=$2 WHERE id=$1")
        .bind(space_id)
        .bind(outsider.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let late_id = late["id"].as_str().unwrap().to_owned();
    assert_eq!(
        complete_as(&owner, &late_id).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE public.spaces SET owner_id=$2 WHERE id=$1")
        .bind(space_id)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let icon_now: Option<String> =
        sqlx::query_scalar("SELECT icon_asset FROM public.spaces WHERE id=$1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(icon_now.as_deref(), Some(icon_id.as_str()));

    // Applied pictures outlive the unsent-file lifetime, including replaced
    // ones; abandoned, rejected and orphaned uploads are purged.
    sqlx::query("UPDATE public.assets SET uploaded_at=now()-interval '3 days', created_at=now()-interval '3 days'")
        .execute(&pool)
        .await
        .unwrap();
    let (_, Json(abandoned)) = create_as(&owner, picture("avatar", "image/png", 64, 10))
        .await
        .unwrap();
    put(&abandoned, "upload", &sized_png(10, 10, 64)).await;
    sqlx::query(
        "UPDATE public.assets SET created_at=now()-interval '2 hours' WHERE external_id=$1",
    )
    .bind(abandoned["id"].as_str().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    // Two rejected, one cancelled, one orphaned by ownership, one abandoned.
    assert_eq!(purge(&assets).await.unwrap(), 5);
    for kept in [&first_id, &second_id, &icon_id] {
        assert!(store.lock().unwrap().contains_key(&original_key(kept)));
        let deleted: bool = sqlx::query_scalar(
            "SELECT deleted_at IS NOT NULL FROM public.assets WHERE external_id=$1",
        )
        .bind(kept)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!deleted, "applied pictures are kept");
    }
    assert!(!store.lock().unwrap().contains_key(&original_key(&late_id)));

    // Responses sign picture IDs on the way out, in people and spaces alike.
    // The router's test sign-in is account ID 1 (the seeded Caper account).
    let router = crate::app(state.clone());
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,1)")
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    let get = |path: String| {
        let router = router.clone();
        async move {
            use tower::ServiceExt;
            let response = router
                .oneshot(
                    axum::http::Request::get(path)
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };
    let now = Utc::now().timestamp();
    let signed = |id: &str| json!(signer.url(&original_key(id), now));
    let listed = get("/api/spaces".into()).await;
    assert_eq!(listed["spaces"][0]["iconAsset"], icon_id.as_str());
    assert_eq!(listed["spaces"][0]["iconUrl"], signed(&icon_id));
    let detail = get(format!("/api/spaces/{space_external}")).await;
    assert_eq!(detail["space"]["iconUrl"], signed(&icon_id));
    let members = detail["members"].as_array().unwrap();
    let owner_entry = members
        .iter()
        .find(|member| member["id"] == owner.user.external_id.as_str())
        .unwrap();
    assert_eq!(owner_entry["avatarAsset"], second_id.as_str());
    assert_eq!(owner_entry["avatarUrl"], signed(&second_id));
    let team = members
        .iter()
        .find(|member| member["id"] != owner.user.external_id.as_str())
        .unwrap();
    assert!(team.get("avatarAsset").is_none() && team.get("avatarUrl").is_none());

    // Message authors show their current picture; messages never store one.
    let channel = random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&channel)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let account_hash = Sha256::digest(b"picture-account").to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&account_hash).bind(owner.user.id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Owner',$4)")
        .bind(random_id(12)).bind(Sha256::digest(b"picture-chat").as_slice()).bind(owner.user.id).bind(&account_hash).execute(&pool).await.unwrap();
    let sent = crate::chat::send_message(
        &pool,
        &channel,
        "picture-chat",
        Uuid::new_v4(),
        "hello",
        &[],
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert!(sent["author"].get("avatarAsset").is_none());
    let author = |history: Value| history["messages"][0]["author"].clone();
    let history =
        crate::chat::history_with(&pool, &channel, None, Some(owner.user.id), Some(&signer))
            .await
            .unwrap();
    assert_eq!(author(history)["avatarAsset"], second_id.as_str());

    // Removing returns to the same saved mascot; only owners clear icons.
    let removed = crate::pictures::remove_avatar(State(state.clone()), Extension(owner.clone()))
        .await
        .unwrap()
        .0;
    assert!(removed.get("avatarAsset").is_none());
    assert_eq!(removed["avatarId"], mascot);
    let history =
        crate::chat::history_with(&pool, &channel, None, Some(owner.user.id), Some(&signer))
            .await
            .unwrap();
    assert!(author(history).get("avatarAsset").is_none());
    assert_eq!(
        crate::pictures::remove_icon(
            State(state.clone()),
            Extension(outsider.clone()),
            Path(space_external.clone())
        )
        .await
        .unwrap_err()
        .status,
        StatusCode::NOT_FOUND
    );
    let cleared = crate::pictures::remove_icon(
        State(state.clone()),
        Extension(owner.clone()),
        Path(space_external.clone()),
    )
    .await
    .unwrap()
    .0;
    assert!(cleared.get("iconAsset").is_none());
    assert_eq!(cleared["name"], "Friends");

    // A profile draft is verified without becoming the public avatar. Even
    // a legacy completion retry must not publish it afterwards.
    let (_, Json(draft)) = create_as(&owner, picture("avatar", "image/jpeg", photo.len(), 640))
        .await
        .unwrap();
    let draft_id = draft["id"].as_str().unwrap();
    put(&draft, "upload", &photo).await;
    let Json(completed_draft) = complete(
        State(state.clone()),
        Extension(owner.clone()),
        Path(draft_id.to_owned()),
        Query(CompletionOptions { draft: true }),
    )
    .await
    .unwrap();
    assert!(completed_draft["account"].get("avatarAsset").is_none());
    assert!(
        complete_as(&owner, draft_id).await.unwrap().0["account"]
            .get("avatarAsset")
            .is_none()
    );
    let verified: bool = sqlx::query_scalar(
        "SELECT uploaded_at IS NOT NULL FROM public.assets WHERE external_id=$1",
    )
    .bind(draft_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(verified);
    assert_eq!(
        select(&owner, draft_id, None).await.unwrap().0["avatarAsset"],
        draft_id
    );

    // Picture changes are limited per day, separately from file uploads.
    sqlx::query("UPDATE public.assets SET created_at=now() WHERE owner_id=$1")
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO public.assets(external_id,owner_id,purpose,kind,content_type,filename,byte_size,uploaded_at,created_at)
         SELECT 'limit' || n, $1, 'avatar', 'image', 'image/png', 'a', 1, now()-interval '2 minutes', now()-interval '2 minutes' FROM generate_series(1, 50) n",
    )
    .bind(owner.user.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        code(
            create_as(&owner, picture("avatar", "image/png", 50, 10))
                .await
                .unwrap_err()
        ),
        (StatusCode::TOO_MANY_REQUESTS, Some("picture_rate_limited"))
    );

    // Walk all retained history across page boundaries, including timestamp
    // ties. Compare with the retained set, not just the number of results.
    let expected: Vec<String> = sqlx::query_scalar(
        "SELECT external_id FROM public.assets WHERE owner_id=$1 AND purpose='avatar'
         AND uploaded_at IS NOT NULL AND deleted_at IS NULL AND purged_at IS NULL
         ORDER BY created_at DESC,id DESC",
    )
    .bind(owner.user.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut listed = Vec::new();
    let mut cursor = None;
    loop {
        let page = gallery(&owner, cursor).await.unwrap().0;
        let items = page["pictures"].as_array().unwrap();
        assert!(items.len() <= 40);
        listed.extend(
            items
                .iter()
                .map(|p| p["avatarAsset"].as_str().unwrap().to_owned()),
        );
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
        assert_eq!(items.len(), 40);
        assert_eq!(cursor.as_ref(), listed.last());
    }
    assert!(listed.len() > 40);
    assert_eq!(listed, expected);
    assert_eq!(
        listed
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        listed.len()
    );

    // Emoji: only for people who may add emoji to the space, at most 256 KB
    // and 256 px, and completing one applies nothing until it is named.
    let emoji =
        |content_type: &str, size: usize, side: i32| picture("emoji", content_type, size, side);
    assert_eq!(
        create_as(&outsider, emoji("image/gif", 100, 100))
            .await
            .unwrap_err()
            .status,
        StatusCode::NOT_FOUND
    );
    let limit = crate::emojis::MAX_BYTES as usize;
    assert_eq!(
        code(
            create_as(&owner, emoji("image/gif", limit + 1, 128))
                .await
                .unwrap_err()
        ),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("picture_too_large"))
    );
    assert_eq!(
        create_as(&owner, emoji("image/gif", 100, 257))
            .await
            .unwrap_err()
            .status,
        StatusCode::BAD_REQUEST
    );
    // Uploads beyond today's picture limit still go: emoji are counted apart.
    let parrot = gif(128, 128, 2000);
    let (_, Json(reserved)) = create_as(&owner, emoji("image/gif", parrot.len(), 128))
        .await
        .unwrap();
    put(&reserved, "upload", &parrot).await;
    let id = reserved["id"].as_str().unwrap();
    assert_eq!(id.len(), crate::pictures::ID_LENGTH);
    let done = complete_as(&owner, id).await.unwrap().0;
    assert!(done.get("account").is_none() && done.get("space").is_none());
    // Real pixels, not the reservation, decide: a 512 px GIF claimed as 128 is refused.
    let wide = gif(512, 512, 2000);
    let (_, Json(lying)) = create_as(&owner, emoji("image/gif", wide.len(), 128))
        .await
        .unwrap();
    put(&lying, "upload", &wide).await;
    assert_eq!(
        code(
            complete_as(&owner, lying["id"].as_str().unwrap())
                .await
                .unwrap_err()
        ),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("picture_invalid"))
    );

    drop(pool);
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn multipart_uploads_assemble_parts_copy_documents_and_abort_on_cancel() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL")
        .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("assets_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let mut people = Vec::new();
    for name in ["Owner", "Outsider"] {
        let external = random_id(12);
        let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,lower($2),$2) RETURNING id")
            .bind(&external).bind(name).fetch_one(&pool).await.unwrap();
        people.push(principal(id, &external));
    }
    let (owner, outsider) = (&people[0], &people[1]);
    let space: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Friends',$2) RETURNING id",
    )
    .bind(random_id(12))
    .bind(owner.user.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let channel = random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&channel)
        .bind(space)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .bind(owner.user.id)
        .execute(&pool)
        .await
        .unwrap();
    let (endpoint, store, _, _, uploads) = fake_r2_with_uploads().await;
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.assets = Some(Assets::new(
        pool.clone(),
        R2::new(endpoint, "test".into(), "key".into(), "secret".into()),
        20 * 1024 * 1024 * 1024,
    ));
    let mut chat = Chat::new(
        pool.clone(),
        redis::Client::open("redis://127.0.0.1:1").unwrap(),
    );
    chat.cdn = Some(Arc::new(CdnSigner::new(
        "https://cdn.test".into(),
        vec![9; 32],
    )));
    state.chat = Some(chat);
    let reserve = |who: &Principal, content_type: &str, size: i64, multipart: bool| {
        let input = serde_json::from_value::<CreateInput>(json!({
            "channelId": channel, "filename": "big.bin", "contentType": content_type,
            "byteSize": size, "multipart": multipart,
        }))
        .unwrap();
        create(State(state.clone()), Extension(who.clone()), Json(input))
    };
    let part_urls = |who: &Principal, id: &str, numbers: Vec<i64>| {
        parts(
            State(state.clone()),
            Extension(who.clone()),
            Path(id.to_owned()),
            Json(PartsInput { parts: numbers }),
        )
    };
    let finish = |id: &str| {
        complete(
            State(state.clone()),
            Extension(owner.clone()),
            Path(id.to_owned()),
            Query(CompletionOptions::default()),
        )
    };
    let send_part = |url: &str, bytes: &[u8]| {
        let request = crate::test_http_client().put(url).body(bytes.to_vec());
        async move { assert!(request.send().await.unwrap().status().is_success()) }
    };
    let five_gib = multipart::MAX_SINGLE_BYTES;

    // Clients that can't upload in parts keep the single-PUT limit, and media
    // stays within what the scratch disk can clean.
    let old = reserve(owner, "application/zip", five_gib + 1, false)
        .await
        .unwrap_err();
    assert_eq!(
        (old.status, old.code),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("file_too_large"))
    );
    let video = reserve(owner, "video/mp4", five_gib + 1, true)
        .await
        .unwrap_err();
    assert_eq!(
        (video.status, video.code),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("media_too_large"))
    );
    // A large document that fits the owner's storage reserves in parts.
    let (_, Json(big)) = reserve(owner, "application/zip", five_gib * 2, true)
        .await
        .unwrap();
    assert!(big.get("upload").is_none());
    assert_eq!(big["multipart"]["partBytes"], multipart::PART_BYTES);
    assert_eq!(big["multipart"]["partCount"], 160);
    // Small files still use one PUT, even from clients that can do parts.
    let (_, Json(small)) = reserve(owner, "application/zip", 10, true).await.unwrap();
    assert!(small.get("multipart").is_none() && small.get("upload").is_some());

    // A document just over one part: two parts, assembled and then copied.
    let size = multipart::PART_BYTES + 100;
    let mut document = b"%PDF-1.7 multipart".to_vec();
    document.resize(size as usize, b'x');
    let (_, Json(reserved)) = reserve(owner, "application/pdf", size, true).await.unwrap();
    let id = reserved["id"].as_str().unwrap();
    assert_eq!(reserved["multipart"]["partCount"], 2);
    assert_eq!(
        part_urls(outsider, id, vec![1]).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    for invalid in [vec![], vec![0], vec![3], (1..=101).collect()] {
        assert_eq!(
            part_urls(owner, id, invalid).await.unwrap_err().status,
            StatusCode::BAD_REQUEST
        );
    }
    let Json(urls) = part_urls(owner, id, vec![2, 1, 1]).await.unwrap();
    let urls = urls["parts"].as_array().unwrap();
    assert_eq!(urls.len(), 2);
    assert_eq!(urls[0]["number"], 1);
    let first = &document[..multipart::PART_BYTES as usize];
    let second = &document[multipart::PART_BYTES as usize..];
    send_part(urls[0]["url"].as_str().unwrap(), first).await;
    let early = finish(id).await.unwrap_err();
    assert_eq!(
        (early.status, early.code),
        (StatusCode::CONFLICT, Some("upload_incomplete"))
    );
    send_part(urls[1]["url"].as_str().unwrap(), second).await;
    let Json(done) = finish(id).await.unwrap();
    assert_eq!(done["size"], size);
    assert_eq!(store.lock().unwrap()[&original_key(id)], document);
    let upload_id: String =
        sqlx::query_scalar("SELECT multipart_upload_id FROM public.assets WHERE external_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !uploads.lock().unwrap().contains_key(&upload_id),
        "the upload was completed"
    );
    // Retrying completion is idempotent, and finished uploads issue no URLs.
    assert_eq!(finish(id).await.unwrap().0["size"], size);
    assert_eq!(
        part_urls(owner, id, vec![1]).await.unwrap_err().status,
        StatusCode::NOT_FOUND
    );

    // A part with the wrong size can't match the reservation.
    let (_, Json(reserved)) = reserve(owner, "application/pdf", size, true).await.unwrap();
    let id = reserved["id"].as_str().unwrap();
    let Json(urls) = part_urls(owner, id, vec![1, 2]).await.unwrap();
    send_part(urls["parts"][0]["url"].as_str().unwrap(), first).await;
    send_part(urls["parts"][1]["url"].as_str().unwrap(), &second[1..]).await;
    assert_eq!(
        finish(id).await.unwrap_err().status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Cancelling aborts the upload, so its part URLs stop working.
    let (_, Json(reserved)) = reserve(owner, "application/pdf", size, true).await.unwrap();
    let id = reserved["id"].as_str().unwrap().to_owned();
    let Json(urls) = part_urls(owner, &id, vec![1]).await.unwrap();
    let upload_id: String =
        sqlx::query_scalar("SELECT multipart_upload_id FROM public.assets WHERE external_id=$1")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(uploads.lock().unwrap().contains_key(&upload_id));
    cancel(
        State(state.clone()),
        Extension(owner.clone()),
        Path(id.clone()),
    )
    .await
    .unwrap();
    assert!(!uploads.lock().unwrap().contains_key(&upload_id));
    let late = crate::test_http_client()
        .put(urls["parts"][0]["url"].as_str().unwrap())
        .body(first.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(late.status(), reqwest::StatusCode::NOT_FOUND);

    // Media sent in parts is still cleaned, not copied.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.png");
    std::fs::write(&path, png(size as usize)).unwrap();
    media_tool(
        "exiftool",
        &[
            "-overwrite_original",
            "-Comment=PRIVATE_MULTIPART_MARKER",
            path.to_str().unwrap(),
        ],
    );
    let image = std::fs::read(&path).unwrap();
    let marker = |bytes: &[u8]| bytes.windows(24).any(|w| w == b"PRIVATE_MULTIPART_MARKER");
    assert!(marker(&image));
    let (_, Json(reserved)) = reserve(owner, "image/png", image.len() as i64, true)
        .await
        .unwrap();
    let id = reserved["id"].as_str().unwrap();
    let Json(urls) = part_urls(owner, id, vec![1, 2]).await.unwrap();
    let split = multipart::PART_BYTES as usize;
    send_part(urls["parts"][0]["url"].as_str().unwrap(), &image[..split]).await;
    send_part(urls["parts"][1]["url"].as_str().unwrap(), &image[split..]).await;
    assert!(finish(id).await.unwrap().0["size"].as_i64().unwrap() > 0);
    let published = store.lock().unwrap()[&original_key(id)].clone();
    assert!(published.starts_with(b"\x89PNG"));
    assert!(!marker(&published), "the comment was removed");
}

#[tokio::test]
#[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
async fn voice_messages_store_aac_and_deliver_transcripts() {
    let url = std::env::var("CHAT_TEST_DATABASE_URL")
        .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
    let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let database = format!("voice_test_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options.database(&database))
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let external = random_id(12);
    let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,'speaker','Speaker') RETURNING id")
        .bind(&external).fetch_one(&pool).await.unwrap();
    let owner = principal(user, &external);
    let space_id: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Friends',$2) RETURNING id",
    )
    .bind(random_id(12))
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(space_id)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let channel = random_id(12);
    sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')")
        .bind(&channel)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE external_id=$1")
        .bind(&channel)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let account_hash = Sha256::digest(b"voice-account").to_vec();
    sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
        .bind(&account_hash).bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO public.chat_sessions(external_id,token_hash,user_id,name,account_session_hash) VALUES($1,$2,$3,'Speaker',$4)")
        .bind(random_id(12)).bind(Sha256::digest(b"voice-chat").as_slice()).bind(user).bind(&account_hash).execute(&pool).await.unwrap();

    let (endpoint, store, _, _) = fake_r2().await;
    let mut assets = Assets::new(
        pool.clone(),
        R2::new(endpoint, "test".into(), "key".into(), "secret".into()),
        10_000_000,
    );
    assets.enable_transcripts(true);
    let mut state = AppState::with_database(
        Config::test(false),
        Arc::new(Cloudflare::new()),
        Some(pool.clone()),
    );
    state.assets = Some(assets.clone());
    let recording = media_tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=1",
            "-c:a",
            "libopus",
            "-f",
            "webm",
            "-",
        ],
    );
    let record = |waveform: Option<&str>, duration: i64| {
        serde_json::from_value::<CreateInput>(json!({
            "channelId": channel, "filename": "voice-message.webm", "contentType": "audio/webm",
            "byteSize": recording.len(), "durationMs": duration, "voice": true, "waveform": waveform,
        }))
        .unwrap()
    };
    let upload = |input: CreateInput| {
        let state = state.clone();
        let owner = owner.clone();
        let recording = recording.clone();
        async move {
            let (_, Json(created)) =
                create(State(state.clone()), Extension(owner.clone()), Json(input))
                    .await
                    .unwrap();
            put(&created, "upload", &recording).await;
            complete(
                State(state),
                Extension(owner),
                Path(created["id"].as_str().unwrap().to_owned()),
                Query(CompletionOptions::default()),
            )
            .await
            .unwrap()
            .0
        }
    };

    // Voice uploads must be short audio with a sane waveform.
    for bad in [
        record(Some("@@"), 1_000),
        record(None, 0),
        record(None, 600_001),
    ] {
        let error = create(State(state.clone()), Extension(owner.clone()), Json(bad))
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
    }

    // Completion stores AAC in MP4 under a fixed name and queues a transcript.
    let early = upload(record(Some("AQID"), 1_000)).await;
    assert_eq!(early["contentType"], "audio/mp4");
    assert_eq!(early["name"], "Voice message.m4a");
    assert_eq!(early["voice"], true);
    assert_eq!(early["waveform"], "AQID");
    assert_eq!(early["transcript"], json!({"status": "pending"}));
    let early_id = early["id"].as_str().unwrap().to_owned();
    let stored = store
        .lock()
        .unwrap()
        .iter()
        .find(|(key, _)| key.ends_with(&original_key(&early_id)) && !key.contains("staging"))
        .map(|(_, bytes)| bytes.clone())
        .unwrap();
    assert_eq!(&stored[4..8], b"ftyp");
    assert_eq!(early["size"], stored.len());
    let queued: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.ai_jobs WHERE task='transcribe' AND finished_at IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(queued, 1);

    // A transcript that finishes before sending goes into the message itself.
    let asset_row = |id: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM public.assets WHERE external_id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    voice::store(
        &pool,
        asset_row(early_id.clone()).await,
        "ready",
        Some("before sending"),
    )
    .await
    .unwrap();
    let sent = crate::chat::send_message(
        &pool,
        &channel,
        "voice-chat",
        Uuid::new_v4(),
        "",
        std::slice::from_ref(&early_id),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        sent["content"]["attachments"][0]["transcript"],
        json!({"status": "ready", "text": "before sending"})
    );
    assert_eq!(sent["content"]["attachments"][0]["voice"], true);

    // One sent while pending is updated by the worker, with an event for the channel.
    sqlx::query("UPDATE public.ai_jobs SET finished_at=now()")
        .execute(&pool)
        .await
        .unwrap();
    let late = upload(record(None, 1_000)).await;
    let late_id = late["id"].as_str().unwrap().to_owned();
    assert!(late.get("waveform").is_none());
    let sent = crate::chat::send_message(
        &pool,
        &channel,
        "voice-chat",
        Uuid::new_v4(),
        "",
        std::slice::from_ref(&late_id),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        sent["content"]["attachments"][0]["transcript"]["status"],
        "pending"
    );
    let provider = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/audio/transcriptions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["input_audio"]["format"], "flac");
                let audio = base64::engine::general_purpose::STANDARD
                    .decode(body["input_audio"]["data"].as_str().unwrap())
                    .unwrap();
                assert_eq!(&audio[..4], b"fLaC");
                if body["model"] == "flaky/model" {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({"error": {"code": 502, "message": "down"}})),
                    );
                }
                (
                    StatusCode::OK,
                    Json(json!({"text": "  after sending  ", "usage": {"cost": 0.00002}})),
                )
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    };
    let ai = crate::ai::Ai::new(
        provider,
        "key".into(),
        vec!["flaky/model".into(), "good/model".into()],
    );
    assert!(voice::next(&assets, &ai).await.unwrap());
    assert!(!voice::next(&assets, &ai).await.unwrap());
    let (payload, last_seq): (Value, i64) = sqlx::query_as(
        "SELECT m.payload, c.last_seq FROM public.messages m JOIN public.channels c ON c.id=m.channel_id
         WHERE m.external_id=$1",
    )
    .bind(sent["id"].as_str().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        payload["content"]["attachments"][0]["transcript"],
        json!({"status": "ready", "text": "after sending"})
    );
    assert_eq!(payload["attachmentsSeq"], last_seq.to_string());
    let event: Value = sqlx::query_scalar(
        "SELECT e.payload FROM public.channel_events e JOIN public.channels c ON c.id=e.channel_id
         WHERE c.external_id=$1 ORDER BY e.seq DESC LIMIT 1",
    )
    .bind(&channel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(event["type"], "message.attachments");
    assert_eq!(event["messageId"], sent["id"]);
    assert_eq!(
        event["attachments"][0]["transcript"]["text"],
        "after sending"
    );
    // Events are signed on the way out like messages.
    let signer = CdnSigner::new("https://cdn.test".into(), vec![9; 32]);
    let signed = sign_attachments(event, Some(&signer));
    assert!(
        signed["attachments"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/")
    );
    // Both attempts are recorded with their outcome and cost, never the audio.
    let calls: Vec<(String, bool, Option<i16>, Value)> = sqlx::query_as(
        "SELECT model, succeeded, http_status, input FROM public.ai_calls ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0].0.as_str(), calls[0].1, calls[0].2),
        ("flaky/model", false, Some(502))
    );
    assert_eq!((calls[1].0.as_str(), calls[1].1), ("good/model", true));
    assert_eq!(
        calls[1].3["input_audio"]["source"]["asset"],
        late_id.as_str()
    );
    assert!(calls[1].3["input_audio"].get("data").is_none());
    let cost: f64 = sqlx::query_scalar("SELECT sum(cost_usd)::float8 FROM public.ai_calls")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!((cost - 0.00002).abs() < 1e-9);

    pool.close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {database} WITH (FORCE)"
        )))
        .await
        .unwrap();
}
