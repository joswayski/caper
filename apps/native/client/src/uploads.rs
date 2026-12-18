//! Sending attachments: prepare a file (compressing stills with the server's
//! settings, see `compress`), reserve its exact size, PUT the bytes and any
//! preview straight to storage, confirm, and return the description sent
//! with `attachmentIds` (docs/media.md, "Uploads and attachments").
//! Videos are compressed with the bundled FFmpeg (`ffmpeg`) by the same rules
//! as web and phones. A video that needs no compression, or a build without
//! FFmpeg, uploads the original with dimensions and duration read from
//! MP4/QuickTime headers and their metadata boxes blanked (`metadata`), so
//! common location tags are removed locally. The server independently cleans
//! the uploaded media before sharing.

use crate::api::Api;
use crate::compress::{self, Compression};
use crate::model::{Attachment, AttachmentKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_ATTACHMENTS: usize = 10;
/// Stills larger than this upload unchanged instead of being read for decoding.
const MAX_IMAGE_READ_BYTES: u64 = 200 * 1024 * 1024;
/// Allow ten queued files to finish metadata processing (409 while queued).
const COMPLETE_RETRY_DELAYS: [Duration; 240] = [Duration::from_secs(5); 240];
/// Parts of a large file in flight at once, and part URLs asked for at a
/// time (web `PART_CONCURRENCY`, `PART_BATCH`). Asking as parts go also keeps
/// a long upload alive on the server.
const PART_CONCURRENCY: u64 = 4;
const PART_BATCH: usize = 4;
/// A failed part is sent again with a fresh URL after each of these pauses.
const PART_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadError {
    pub message: String,
    pub storage_full: bool,
    pub status: Option<u16>,
    /// The server's machine-readable `code`, such as `picture_too_large`.
    pub code: Option<String>,
}

impl UploadError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            storage_full: false,
            status: None,
            code: None,
        }
    }
}

#[derive(Clone)]
pub enum Body {
    Memory(Arc<[u8]>),
    /// Streamed from disk so large files never sit in memory, with metadata
    /// boxes blanked on the way.
    File {
        path: PathBuf,
        patches: Vec<crate::metadata::Patch>,
    },
    /// A compressed copy in the temp directory, removed once uploaded or dropped.
    Scratch(Arc<Scratch>),
}

/// A file this app wrote and owns; deleted on drop.
#[derive(Debug, PartialEq, Eq)]
pub struct Scratch(PathBuf);

impl Scratch {
    /// A fresh path in the temp directory with the given extension.
    pub fn new(extension: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("caper-upload-{}.{extension}", uuid::Uuid::new_v4()));
        // Linux's /tmp is shared and listable: create the file owner-only now,
        // so the private photos, videos and pictures later written here (which
        // truncate it, keeping its mode) are never readable by other accounts.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
        }
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Reads a scratch file, keeping it until the upload has read it.
struct ScratchReader {
    file: std::io::Take<std::fs::File>,
    _scratch: Arc<Scratch>,
}

impl Read for ScratchReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.file.read(buffer)
    }
}

#[derive(Clone)]
pub struct Prepared {
    pub name: String,
    pub content_type: String,
    pub kind: AttachmentKind,
    /// The picked file's size, sent as `sourceByteSize`.
    pub source_size: u64,
    /// What is stored: the compressed bytes or the unchanged original.
    pub size: u64,
    pub body: Body,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// Always JPEG, at most 512 KiB.
    pub preview: Option<Vec<u8>>,
    pub thumbnail: Option<image::RgbaImage>,
    /// A recorded voice message: reserved with `voice: true` and its
    /// waveform, and uploaded exactly as recorded (never compressed here).
    pub voice: Option<VoiceUpload>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceUpload {
    /// Standard base64 of the 64 normalised peaks, when there are any.
    pub waveform: Option<String>,
}

impl Prepared {
    /// Own the exact uploaded bytes until delivery: the picked path may change
    /// or disappear while the composer is idle. Large files stay on disk.
    pub fn retain_file(&mut self) -> Result<(), String> {
        if let Body::File { .. } = &self.body {
            self.body = Body::Scratch(self.on_disk()?);
        }
        Ok(())
    }

    /// Exactly the bytes sent, in a file this app owns, as the draft
    /// preview opens them in another app: the stored copy itself, or one
    /// written now, named with the file's extension.
    pub fn on_disk(&self) -> Result<Arc<Scratch>, String> {
        let mut source: Box<dyn Read> = match &self.body {
            Body::Scratch(scratch) => return Ok(scratch.clone()),
            Body::Memory(bytes) => Box::new(std::io::Cursor::new(bytes.clone())),
            Body::File { path, patches } => Box::new(crate::metadata::Patched::new(
                std::fs::File::open(path)
                    .map_err(|_| "Failed to upload.")?
                    .take(self.size),
                patches.clone(),
            )),
        };
        let extension = Path::new(&self.name)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("draft");
        let scratch = Scratch::new(extension);
        let copied = std::fs::File::create(scratch.path())
            .and_then(|mut target| std::io::copy(&mut source, &mut target));
        if copied.map_err(|_| "Failed to upload.")? != self.size {
            return Err("Failed to upload.".into());
        }
        Ok(Arc::new(scratch))
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "file".into())
}

/// Read, classify and compress one picked or dropped file. Runs off the UI thread.
#[cfg(test)]
pub fn prepare_path(path: &Path, settings: &Compression) -> Result<Prepared, String> {
    prepare_path_with(path, settings, &|_| {}, &AtomicBool::new(false))
}

/// [`prepare_path`], reporting video compression progress (0–1) and stopping
/// a compression as soon as `cancel` is set.
pub fn prepare_path_with(
    path: &Path,
    settings: &Compression,
    compressing: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let name = file_name(path);
    let metadata = std::fs::metadata(path).map_err(|_| format!("Could not read {name}."))?;
    if !metadata.is_file() {
        return Err(format!("{name} is not a file."));
    }
    let size = metadata.len();
    if size == 0 {
        return Err(format!("{name} is empty."));
    }
    let mut file = std::fs::File::open(path).map_err(|_| format!("Could not read {name}."))?;
    let mut head = [0; 64];
    let read = file.read(&mut head).unwrap_or(0);
    let content_type = compress::content_type_for(&name, &head[..read]);
    if content_type.starts_with("image/") && size <= MAX_IMAGE_READ_BYTES {
        let bytes = std::fs::read(path).map_err(|_| format!("Could not read {name}."))?;
        return Ok(prepare_bytes(&name, bytes, settings));
    }
    if content_type.starts_with("video/")
        && let Some(binary) = crate::ffmpeg::binary()
        && let Some(prepared) = prepare_video(
            binary,
            path,
            &name,
            &content_type,
            size,
            settings,
            compressing,
            cancel,
        )
    {
        return Ok(prepared);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    let mut prepared = Prepared {
        kind: compress::attachment_kind(&content_type),
        name,
        content_type,
        source_size: size,
        size,
        body: Body::File {
            path: path.to_owned(),
            patches: Vec::new(),
        },
        width: None,
        height: None,
        duration_ms: None,
        preview: None,
        thumbnail: None,
        voice: None,
    };
    if matches!(
        prepared.content_type.as_str(),
        "video/mp4" | "video/quicktime"
    ) {
        let info = compress::probe_mp4(&mut file);
        prepared.width = info.width;
        prepared.height = info.height;
        prepared.duration_ms = info.duration_ms;
        if let Body::File { patches, .. } = &mut prepared.body {
            *patches = crate::metadata::mp4_metadata_patches(&mut file);
        }
    }
    Ok(prepared)
}

/// The picked original with the sender's edit applied, named `name` with the
/// output's extension (docs/media.md, "Editing attachments before sending").
/// Stills render at their native resolution and are always re-encoded
/// (`compress::prepare_edited_image`); videos are always transcoded, turned
/// and cropped by the bundled FFmpeg, with any marks laid over every frame.
/// Anything that cannot be applied fails with [`attachment_edit::FAILED`]:
/// the unedited original is never uploaded instead.
///
/// [`attachment_edit::FAILED`]: crate::attachment_edit::FAILED
pub fn prepare_edited_path(
    path: &Path,
    name: &str,
    edit: &crate::attachment_edit::Edit,
    settings: &Compression,
    compressing: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let failed = || crate::attachment_edit::FAILED.to_owned();
    let size = std::fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.is_file() && metadata.len() > 0)
        .ok_or_else(failed)?
        .len();
    let mut head = [0; 64];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .map_err(|_| failed())?;
    let content_type = compress::content_type_for(&file_name(path), &head[..read]);
    let prepared = if content_type.starts_with("image/") && size <= MAX_IMAGE_READ_BYTES {
        let bytes = std::fs::read(path).map_err(|_| failed())?;
        let image = compress::prepare_edited_image(name, &bytes, &content_type, settings, edit)?;
        Prepared {
            kind: compress::attachment_kind(&image.content_type),
            name: image.name,
            content_type: image.content_type,
            source_size: size,
            size: image.bytes.len() as u64,
            body: Body::Memory(image.bytes.into()),
            width: image.width,
            height: image.height,
            duration_ms: None,
            preview: image.preview,
            thumbnail: image.thumbnail,
            voice: None,
        }
    } else if content_type.starts_with("video/")
        && let Some(binary) = crate::ffmpeg::binary()
    {
        prepare_edited_video(
            binary,
            path,
            name,
            size,
            edit,
            settings,
            compressing,
            cancel,
        )?
    } else {
        return Err(failed());
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    Ok(prepared)
}

#[allow(clippy::too_many_arguments)]
fn prepare_edited_video(
    binary: &Path,
    path: &Path,
    name: &str,
    size: u64,
    edit: &crate::attachment_edit::Edit,
    settings: &Compression,
    compressing: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let failed = || crate::attachment_edit::FAILED.to_owned();
    let probe = crate::ffmpeg::probe(binary, path).map_err(|_| failed())?;
    let video = probe.video.as_ref().ok_or_else(failed)?;
    let mut plan = crate::ffmpeg::edited_plan(&probe, edit, settings).ok_or_else(failed)?;
    // Marks are painted once at the output size and laid over every frame.
    let marks = if edit.marks.is_empty() {
        None
    } else {
        if !crate::ffmpeg::overlays(binary) {
            return Err(failed());
        }
        let (rotated_width, rotated_height) =
            crate::attachment_edit::rotated_size(video.width, video.height, edit.rotation);
        let region = plan.edit.as_ref().ok_or_else(failed)?.crop;
        let overlay = crate::attachment_edit::overlay(
            edit,
            rotated_width,
            rotated_height,
            region,
            (plan.width, plan.height),
        )
        .ok_or_else(failed)?;
        let scratch = Scratch::new("png");
        overlay.save_png(scratch.path()).map_err(|_| failed())?;
        Some(scratch)
    };
    if let (Some(edit), Some(marks)) = (plan.edit.as_mut(), &marks) {
        edit.overlay = Some(marks.path().to_owned());
    }
    compressing(0.0);
    let output = Scratch::new("mp4");
    crate::ffmpeg::transcode(
        binary,
        path,
        output.path(),
        &probe,
        &plan,
        settings,
        compressing,
        cancel,
    )
    .map_err(|error| {
        if cancel.load(Ordering::Relaxed) {
            error
        } else {
            failed()
        }
    })?;
    drop(marks);
    let stored = std::fs::metadata(output.path())
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if stored == 0 {
        return Err(failed());
    }
    let result = crate::ffmpeg::probe(binary, output.path()).map_err(|_| failed())?;
    let encoded = result.video.as_ref().ok_or_else(failed)?;
    // The poster comes from the edited output.
    let poster = crate::ffmpeg::poster(binary, output.path(), &result, settings.preview_edge);
    Ok(Prepared {
        kind: AttachmentKind::Video,
        name: compress::renamed(name, "video/mp4"),
        content_type: "video/mp4".into(),
        source_size: size,
        size: stored,
        width: Some(encoded.width),
        height: Some(encoded.height),
        duration_ms: result.duration_ms.or(probe.duration_ms),
        body: Body::Scratch(Arc::new(output)),
        preview: poster.as_ref().and_then(compress::encode_preview_jpeg),
        thumbnail: poster.map(|poster| image::DynamicImage::ImageRgb8(poster).to_rgba8()),
        voice: None,
    })
}

/// A video through FFmpeg: compressed when the rules call for it (and the
/// result is worth keeping), otherwise the original with its metadata blanked;
/// either way with a poster preview. `None` when FFmpeg cannot read it.
#[allow(clippy::too_many_arguments)]
fn prepare_video(
    binary: &Path,
    path: &Path,
    name: &str,
    content_type: &str,
    size: u64,
    settings: &Compression,
    compressing: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Option<Prepared> {
    let probe = crate::ffmpeg::probe(binary, path).ok()?;
    let inline = matches!(content_type, "video/mp4" | "video/quicktime" | "video/webm");
    let compressed = crate::ffmpeg::video_plan(&probe, inline, settings).and_then(|plan| {
        compressing(0.0);
        let scratch = Scratch::new("mp4");
        crate::ffmpeg::transcode(
            binary,
            path,
            scratch.path(),
            &probe,
            &plan,
            settings,
            compressing,
            cancel,
        )
        .ok()?;
        let stored = std::fs::metadata(scratch.path()).ok()?.len();
        (stored > 0 && crate::ffmpeg::keep_transcode(&plan.reasons, size, stored))
            .then_some((plan, scratch, stored))
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let mut prepared = match compressed {
        Some((plan, scratch, stored)) => {
            // The output has no rotation: its own size is the display size.
            let result = crate::ffmpeg::probe(binary, scratch.path()).ok();
            let video = result.as_ref().and_then(|result| result.video.as_ref());
            Prepared {
                kind: AttachmentKind::Video,
                name: compress::renamed(name, "video/mp4"),
                content_type: "video/mp4".into(),
                source_size: size,
                size: stored,
                width: video.map_or(Some(plan.width), |video| Some(video.width)),
                height: video.map_or(Some(plan.height), |video| Some(video.height)),
                duration_ms: result
                    .and_then(|result| result.duration_ms)
                    .or(probe.duration_ms),
                body: Body::Scratch(Arc::new(scratch)),
                preview: None,
                thumbnail: None,
                voice: None,
            }
        }
        // Kept as is: only formats the API serves inline go up as video.
        None if inline => {
            let video = probe.video.as_ref()?;
            let patches =
                crate::metadata::mp4_metadata_patches(&mut std::fs::File::open(path).ok()?);
            Prepared {
                kind: AttachmentKind::Video,
                name: name.into(),
                content_type: content_type.into(),
                source_size: size,
                size,
                width: Some(video.width),
                height: Some(video.height),
                duration_ms: probe.duration_ms,
                body: Body::File {
                    path: path.to_owned(),
                    patches,
                },
                preview: None,
                thumbnail: None,
                voice: None,
            }
        }
        None => return None,
    };
    // The poster comes from what is stored, already tone mapped and rotated.
    let stored = match &prepared.body {
        Body::Scratch(scratch) => scratch.path(),
        _ => path,
    };
    let poster = crate::ffmpeg::probe(binary, stored)
        .ok()
        .and_then(|stored_probe| {
            crate::ffmpeg::poster(binary, stored, &stored_probe, settings.preview_edge)
        });
    if let Some(poster) = poster {
        prepared.preview = compress::encode_preview_jpeg(&poster);
        prepared.thumbnail = Some(image::DynamicImage::ImageRgb8(poster).to_rgba8());
    }
    Some(prepared)
}

/// Prepare in-memory bytes (stills are compressed with the server settings).
pub fn prepare_bytes(name: &str, bytes: Vec<u8>, settings: &Compression) -> Prepared {
    let head = &bytes[..bytes.len().min(64)];
    let content_type = compress::content_type_for(name, head);
    let source_size = bytes.len() as u64;
    if content_type.starts_with("image/") {
        let image = compress::prepare_image(name, bytes, &content_type, settings);
        return Prepared {
            kind: compress::attachment_kind(&image.content_type),
            name: image.name,
            content_type: image.content_type,
            source_size,
            size: image.bytes.len() as u64,
            body: Body::Memory(image.bytes.into()),
            width: image.width,
            height: image.height,
            duration_ms: None,
            preview: image.preview,
            thumbnail: image.thumbnail,
            voice: None,
        };
    }
    Prepared {
        kind: compress::attachment_kind(&content_type),
        name: name.into(),
        content_type,
        source_size,
        size: source_size,
        body: Body::Memory(bytes.into()),
        width: None,
        height: None,
        duration_ms: None,
        preview: None,
        thumbnail: None,
        voice: None,
    }
}

/// The reservation request (`POST /api/assets`).
pub fn reservation(channel: &str, prepared: &Prepared) -> Value {
    let mut body = json!({
        "channelId": channel,
        "filename": prepared.name,
        "contentType": prepared.content_type,
        "byteSize": prepared.size,
    });
    if prepared.source_size > 0 {
        body["sourceByteSize"] = json!(prepared.source_size);
    }
    // The API accepts 1..=32768 pixels and up to 24 hours.
    let dimension = |value: Option<u32>| value.filter(|value| (1..=32_768).contains(value));
    if let (Some(width), Some(height)) = (dimension(prepared.width), dimension(prepared.height)) {
        body["width"] = json!(width);
        body["height"] = json!(height);
    }
    if let Some(duration) = prepared
        .duration_ms
        .filter(|duration| *duration <= 24 * 60 * 60 * 1000)
    {
        body["durationMs"] = json!(duration);
    }
    if let Some(preview) = &prepared.preview {
        body["preview"] = json!({"contentType": "image/jpeg", "byteSize": preview.len()});
    }
    // Files larger than one part may come back with a part plan instead of
    // one upload.
    body["multipart"] = json!(true);
    if let Some(voice) = &prepared.voice {
        // Voice needs a duration of 1 ms to 10 minutes; the recorder stops
        // at 10:00, so this only clamps rounding.
        body["purpose"] = json!("attachment");
        body["voice"] = json!(true);
        body["durationMs"] = json!(
            prepared
                .duration_ms
                .unwrap_or(1)
                .clamp(1, MAX_VOICE_DURATION_MS)
        );
        if let Some(waveform) = &voice.waveform {
            body["waveform"] = json!(waveform);
        }
    }
    body
}

/// The longest voice message the API accepts (10:00).
pub const MAX_VOICE_DURATION_MS: u64 = 10 * 60 * 1000;

struct PresignedPut {
    url: String,
    headers: BTreeMap<String, String>,
}

fn presigned(value: &Value) -> Option<PresignedPut> {
    if value["method"]
        .as_str()
        .is_some_and(|method| method != "PUT")
    {
        return None;
    }
    let url = value["url"].as_str()?.to_owned();
    let headers = value["headers"]
        .as_object()
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Some(PresignedPut { url, headers })
}

/// Counts bytes as reqwest reads the body, and stops a removed upload.
struct Progress<R> {
    inner: R,
    sent: u64,
    report: Arc<dyn Fn(u64) + Send + Sync>,
    cancel: Arc<AtomicBool>,
}

impl<R: Read> Read for Progress<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("upload cancelled"));
        }
        let read = self.inner.read(buffer)?;
        self.sent += read as u64;
        (self.report)(self.sent);
        Ok(read)
    }
}

fn cancelled(cancel: &AtomicBool) -> Result<(), UploadError> {
    if cancel.load(Ordering::Relaxed) {
        Err(UploadError::new("Upload cancelled."))
    } else {
        Ok(())
    }
}

/// Reserve, upload straight to storage (preview first), then confirm.
/// `progress` receives 0–1 across preview and stored bytes.
pub fn upload(
    api: &Api,
    token: &str,
    channel: &str,
    prepared: Prepared,
    progress: Arc<dyn Fn(f32) + Send + Sync>,
    cancel: Arc<AtomicBool>,
) -> Result<Attachment, UploadError> {
    upload_with_delays(
        api,
        token,
        channel,
        prepared,
        progress,
        cancel,
        &COMPLETE_RETRY_DELAYS,
        &PART_RETRY_DELAYS,
    )
}

#[allow(clippy::too_many_arguments)]
fn upload_with_delays(
    api: &Api,
    token: &str,
    channel: &str,
    prepared: Prepared,
    progress: Arc<dyn Fn(f32) + Send + Sync>,
    cancel: Arc<AtomicBool>,
    delays: &[Duration],
    part_delays: &[Duration],
) -> Result<Attachment, UploadError> {
    let request = reservation(channel, &prepared);
    transfer(
        api,
        token,
        request,
        prepared,
        progress,
        cancel,
        delays,
        part_delays,
        false,
        |id, completed| Attachment::parse(completed).filter(|attachment| attachment.id == id),
    )
}

/// Upload a profile picture or space icon (`pictures`): the same presigned
/// PUT and confirmation as attachments, with a `purpose` reservation. The
/// server applies the picture on completion; returns the asset id and the
/// completion response (with `account` or `space`).
pub fn upload_picture(
    api: &Api,
    token: &str,
    request: Value,
    bytes: Vec<u8>,
) -> Result<(String, Value), UploadError> {
    upload_picture_with_delays(api, token, request, bytes, &COMPLETE_RETRY_DELAYS)
}

fn upload_picture_with_delays(
    api: &Api,
    token: &str,
    request: Value,
    bytes: Vec<u8>,
    delays: &[Duration],
) -> Result<(String, Value), UploadError> {
    upload_picture_mode(api, token, request, bytes, delays, false)
}

pub fn upload_draft_picture(
    api: &Api,
    token: &str,
    request: Value,
    bytes: Vec<u8>,
) -> Result<(String, Value), UploadError> {
    upload_picture_mode(api, token, request, bytes, &COMPLETE_RETRY_DELAYS, true)
}

fn upload_picture_mode(
    api: &Api,
    token: &str,
    request: Value,
    bytes: Vec<u8>,
    delays: &[Duration],
    draft: bool,
) -> Result<(String, Value), UploadError> {
    let size = bytes.len() as u64;
    let prepared = Prepared {
        name: request["filename"].as_str().unwrap_or("picture").into(),
        content_type: request["contentType"].as_str().unwrap_or_default().into(),
        kind: AttachmentKind::Image,
        source_size: size,
        size,
        body: Body::Memory(bytes.into()),
        width: None,
        height: None,
        duration_ms: None,
        preview: None,
        thumbnail: None,
        voice: None,
    };
    transfer(
        api,
        token,
        request,
        prepared,
        Arc::new(|_| {}),
        Arc::new(AtomicBool::new(false)),
        delays,
        &PART_RETRY_DELAYS,
        draft,
        |id, completed| {
            (completed["id"].as_str() == Some(id)).then(|| (id.to_owned(), completed.clone()))
        },
    )
}

/// Exactly `length` bytes of `body` from `offset`, which the URL signs: a
/// file that grew since is cut, one that shrank fails verification.
fn open_range(
    body: &Body,
    name: &str,
    offset: u64,
    length: u64,
) -> Result<Box<dyn Read + Send>, UploadError> {
    let open = |path: &Path| {
        let mut file = std::fs::File::open(path)
            .map_err(|_| UploadError::new(format!("Could not read {name}.")))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| UploadError::new(format!("Could not read {name}.")))?;
        Ok::<_, UploadError>(file.take(length))
    };
    Ok(match body {
        Body::Memory(bytes) => {
            let mut cursor = std::io::Cursor::new(bytes.clone());
            cursor.set_position(offset);
            Box::new(cursor.take(length))
        }
        Body::File { path, patches } => Box::new(crate::metadata::Patched::at(
            open(path)?,
            offset,
            patches.clone(),
        )),
        Body::Scratch(scratch) => Box::new(ScratchReader {
            file: open(scratch.path())?,
            _scratch: scratch.clone(),
        }),
    })
}

/// The reservation's part plan (`partBytes`, `partCount`), checked against
/// the reserved size. `Ok(None)` when the file goes up in one `PUT`.
fn part_plan(reserved: &Value, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let plan = &reserved["multipart"];
    if plan.is_null() {
        return Ok(None);
    }
    match (plan["partBytes"].as_u64(), plan["partCount"].as_u64()) {
        (Some(bytes), Some(count)) if bytes > 0 && count == size.div_ceil(bytes) => {
            Ok(Some((bytes, count)))
        }
        _ => Err(()),
    }
}

/// Waits `delay`, ending early (with an error) when the upload is cancelled.
fn pause(delay: Duration, stop: &AtomicBool) -> Result<(), ()> {
    let until = std::time::Instant::now() + delay;
    while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
        if stop.load(Ordering::Relaxed) {
            return Err(());
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    Ok(())
}

/// Send a large file in parts, each straight to storage (web `uploadParts`):
/// [`PART_CONCURRENCY`] at a time, URLs asked for as they are needed, and a
/// failed part sent again with a fresh URL after each of `delays`. The first
/// part that can't be sent stops the rest.
#[allow(clippy::too_many_arguments)]
fn upload_parts(
    api: &Api,
    token: &str,
    id: &str,
    body: &Body,
    name: &str,
    size: u64,
    (part_bytes, count): (u64, u64),
    report: Arc<dyn Fn(u64) + Send + Sync>,
    cancel: &Arc<AtomicBool>,
    delays: &[Duration],
) -> Result<(), UploadError> {
    let invalid = || UploadError::new("Couldn\u{2019}t upload this file. Try again.");
    // Set when the upload is cancelled or a part fails; aborts parts in flight.
    let stop = Arc::new(AtomicBool::new(false));
    let sent: Arc<Vec<AtomicU64>> = Arc::new((0..count).map(|_| AtomicU64::new(0)).collect());
    let total = {
        let sent = sent.clone();
        move || {
            sent.iter()
                .map(|part| part.load(Ordering::Relaxed))
                .sum::<u64>()
        }
    };
    // Fetched URLs not yet used, and parts whose URL a worker has taken: a
    // batch only asks ahead for parts no worker has started, so a retry
    // re-signs just the failed part.
    let urls = Mutex::new((HashMap::<u64, PresignedPut>::new(), HashSet::<u64>::new()));
    let url_for = |number: u64| -> Result<PresignedPut, UploadError> {
        let mut guard = urls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (ready, taken) = &mut *guard;
        let put = match ready.remove(&number) {
            Some(put) => put,
            None => {
                let batch: Vec<u64> = std::iter::once(number)
                    .chain(
                        (number + 1..=count)
                            .filter(|n| !ready.contains_key(n) && !taken.contains(n)),
                    )
                    .take(PART_BATCH)
                    .collect();
                let response = api.asset_parts(token, id, &batch)?;
                for part in response["parts"].as_array().into_iter().flatten() {
                    if let (Some(number), Some(put)) = (part["number"].as_u64(), presigned(part))
                        && batch.contains(&number)
                    {
                        ready.insert(number, put);
                    }
                }
                ready.remove(&number).ok_or_else(invalid)?
            }
        };
        taken.insert(number);
        Ok(put)
    };
    let next = AtomicU64::new(1);
    let work = || -> Result<(), UploadError> {
        loop {
            cancelled(cancel)?;
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let number = next.fetch_add(1, Ordering::Relaxed);
            if number > count {
                return Ok(());
            }
            let index = (number - 1) as usize;
            let offset = (number - 1) * part_bytes;
            let length = part_bytes.min(size - offset);
            for attempt in 0.. {
                let put = url_for(number)?;
                let part = Progress {
                    inner: open_range(body, name, offset, length)?,
                    sent: 0,
                    report: {
                        let (sent, total, report) = (sent.clone(), total.clone(), report.clone());
                        let (cancel, stop) = (cancel.clone(), stop.clone());
                        Arc::new(move |bytes| {
                            if cancel.load(Ordering::Relaxed) {
                                stop.store(true, Ordering::Relaxed);
                            }
                            sent[index].store(bytes, Ordering::Relaxed);
                            report(total());
                        })
                    },
                    cancel: stop.clone(),
                };
                let sent_part = api.put_presigned(
                    &put.url,
                    &put.headers,
                    reqwest::blocking::Body::sized(part, length),
                );
                let Err(error) = sent_part else { break };
                cancelled(cancel)?;
                // Another part failed first; it reports the error.
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let Some(delay) = delays.get(attempt) else {
                    return Err(error);
                };
                sent[index].store(0, Ordering::Relaxed);
                report(total());
                if pause(*delay, &stop).is_err() {
                    return Ok(());
                }
            }
        }
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..PART_CONCURRENCY.min(count))
            .map(|_| {
                scope.spawn(|| {
                    let result = work();
                    if result.is_err() {
                        stop.store(true, Ordering::Relaxed);
                    }
                    result
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or_else(|_| Err(invalid())))
            .collect::<Result<Vec<()>, UploadError>>()
    })?;
    cancelled(cancel)
}

/// Reserve with `request`, PUT the preview and then the file to storage with
/// exactly the returned headers (in parts when the server asks), and confirm
/// (retrying while storage has not seen it). Any failure after the
/// reservation cancels it.
#[allow(clippy::too_many_arguments)]
fn transfer<T>(
    api: &Api,
    token: &str,
    request: Value,
    prepared: Prepared,
    progress: Arc<dyn Fn(f32) + Send + Sync>,
    cancel: Arc<AtomicBool>,
    delays: &[Duration],
    part_delays: &[Duration],
    draft: bool,
    finish: impl FnOnce(&str, &Value) -> Option<T>,
) -> Result<T, UploadError> {
    let invalid = || UploadError::new("Couldn\u{2019}t upload this file. Try again.");
    cancelled(&cancel)?;
    let Prepared {
        name,
        size,
        body,
        preview,
        ..
    } = prepared;
    // Open first so an unreadable file never holds a reservation.
    let source = open_range(&body, &name, 0, size)?;
    let reserved = api.create_asset(token, request)?;
    let id = reserved["id"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(invalid)?
        .to_owned();
    let result = (|| {
        let plan = part_plan(&reserved, size).map_err(|()| invalid())?;
        let upload = match plan {
            Some(_) => None,
            None => Some(presigned(&reserved["upload"]).ok_or_else(invalid)?),
        };
        let preview_size = preview.as_ref().map_or(0, Vec::len) as u64;
        let total = (size + preview_size).max(1) as f32;
        if let Some(preview) = preview {
            // The reservation counted the preview, so it must arrive.
            let put = presigned(&reserved["previewUpload"]).ok_or_else(invalid)?;
            cancelled(&cancel)?;
            let body = Progress {
                inner: std::io::Cursor::new(preview),
                sent: 0,
                report: {
                    let progress = progress.clone();
                    Arc::new(move |sent| progress(sent as f32 / total))
                },
                cancel: cancel.clone(),
            };
            api.put_presigned(
                &put.url,
                &put.headers,
                reqwest::blocking::Body::sized(body, preview_size),
            )
            .map_err(|error| cancelled(&cancel).err().unwrap_or(error))?;
        }
        cancelled(&cancel)?;
        let report: Arc<dyn Fn(u64) + Send + Sync> = {
            let progress = progress.clone();
            Arc::new(move |sent| progress((preview_size + sent) as f32 / total))
        };
        match (plan, upload) {
            (Some(plan), _) => {
                drop(source);
                upload_parts(
                    api,
                    token,
                    &id,
                    &body,
                    &name,
                    size,
                    plan,
                    report,
                    &cancel,
                    part_delays,
                )?;
            }
            (None, upload) => {
                let upload = upload.ok_or_else(invalid)?;
                let body = reqwest::blocking::Body::sized(
                    Progress {
                        inner: source,
                        sent: 0,
                        report,
                        cancel: cancel.clone(),
                    },
                    size,
                );
                api.put_presigned(&upload.url, &upload.headers, body)
                    .map_err(|error| cancelled(&cancel).err().unwrap_or(error))?;
            }
        }
        let mut delays = delays.iter();
        let completed = loop {
            cancelled(&cancel)?;
            let completed = if draft {
                api.complete_asset_mode(token, &id, true)
            } else {
                api.complete_asset(token, &id)
            };
            match completed {
                // 409: storage has not seen it yet or cleaning is queued.
                // Missing parts won't arrive by waiting.
                Err(error)
                    if error.status == Some(409)
                        && error.code.as_deref() != Some("upload_incomplete") =>
                {
                    match delays.next() {
                        // Cancelling ends the wait; the loop reports it.
                        Some(delay) => {
                            let _ = pause(*delay, &cancel);
                        }
                        None => return Err(error),
                    }
                }
                result => break result?,
            }
        };
        let finished = finish(&id, &completed).ok_or_else(invalid)?;
        cancelled(&cancel)?;
        progress(1.0);
        Ok(finished)
    })();
    if result.is_err() {
        api.cancel_asset(token, &id);
    }
    result
}

/// "X MB → Y KB" when compression saved space, otherwise the stored size.
pub fn size_label(source: u64, stored: Option<u64>) -> String {
    match stored {
        Some(stored) if stored < source => {
            format!("{} → {}", format_bytes(source), format_bytes(stored))
        }
        Some(stored) => format_bytes(stored),
        None => format_bytes(source),
    }
}

/// Web `formatBytes`.
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 10.0 {
        format!("{} {}", value.round(), units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// The drop overlay's title and detail line, as every client words it
/// (`shared/messages/drop-cases.json`).
pub fn drop_text(channel: &str, direct: bool, attached: usize) -> (String, String) {
    let room = MAX_ATTACHMENTS.saturating_sub(attached);
    let title = format!("Attach to {}{channel}", if direct { "" } else { "#" });
    let detail = if room == 0 {
        format!("{MAX_ATTACHMENTS} files attached. Remove one to add another.")
    } else if room == MAX_ATTACHMENTS {
        format!("Up to {MAX_ATTACHMENTS} files. Add a message before sending.")
    } else {
        format!(
            "{room} more file{}. Add a message before sending.",
            if room == 1 { "" } else { "s" }
        )
    };
    (title, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct DropCases {
        cases: Vec<DropCase>,
    }

    #[derive(serde::Deserialize)]
    struct DropCase {
        note: String,
        channel: String,
        direct: bool,
        attached: usize,
        title: String,
        detail: String,
    }

    #[test]
    fn shared_drop_cases_produce_identical_text() {
        let cases: DropCases =
            serde_json::from_str(include_str!("../../../../shared/messages/drop-cases.json"))
                .expect("valid shared drop cases");
        assert!(cases.cases.len() >= 5, "the shared cases loaded");
        for case in cases.cases {
            assert_eq!(
                drop_text(&case.channel, case.direct, case.attached),
                (case.title, case.detail),
                "{}",
                case.note
            );
        }
    }
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    #[derive(Debug)]
    struct Request {
        line: String,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    }

    /// A loopback HTTP/1.1 server answering requests in order and recording
    /// them. Responses are built from the server's own base URL, so presigned
    /// storage URLs can point back at it like a local R2 fake.
    fn serve(
        responses: impl FnOnce(&str) -> Vec<(u16, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<Request>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let responses = responses(&base);
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut headers = BTreeMap::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    let (name, value) = header.trim_end().split_once(':').unwrap();
                    headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                }
                let length = headers
                    .get("content-length")
                    .map_or(0, |length| length.parse().unwrap());
                let mut content = vec![0; length];
                reader.read_exact(&mut content).unwrap();
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                requests.push(Request {
                    line: line.trim_end().to_owned(),
                    headers,
                    body: content,
                });
            }
            requests
        });
        (base, handle)
    }

    /// A scratch directory removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "caper-upload-{label}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn reserved(base: &str) -> String {
        json!({
            "id": "asset0001",
            "kind": "file",
            "upload": {"method": "PUT", "url": format!("{base}/r2/original/asset0001?X-Amz-Signature=s"), "headers": {
                "content-type": "application/octet-stream"
            }},
            "storage": {"used": 23, "limit": 1000}
        })
        .to_string()
    }

    fn completed(kind: &str, content_type: &str, name: &str, size: usize) -> String {
        json!({
            "id": "asset0001", "kind": kind, "contentType": content_type,
            "name": name, "size": size
        })
        .to_string()
    }

    type Reporter = Arc<dyn Fn(f32) + Send + Sync>;

    fn recorder() -> (Arc<Mutex<Vec<f32>>>, Reporter) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let progress: Arc<dyn Fn(f32) + Send + Sync> = {
            let seen = seen.clone();
            Arc::new(move |value| seen.lock().unwrap().push(value))
        };
        (seen, progress)
    }

    /// Storage PUTs carry exactly the returned headers and the exact length,
    /// and never a Caper credential.
    fn assert_no_credentials(put: &Request) {
        assert!(!put.headers.contains_key("authorization"));
        assert!(!put.headers.contains_key("x-caper-chat-token"));
        assert!(!put.headers.contains_key("cookie"));
        assert!(!put.headers.contains_key("transfer-encoding"));
    }

    #[test]
    fn retained_disk_bytes_survive_source_changes_and_repeated_uploads() {
        let source = Scratch::new("retained");
        let path = source.file("notes.txt", b"original");
        let mut prepared = prepare_path(&path, &Compression::default()).unwrap();
        prepared.retain_file().unwrap();
        std::fs::write(&path, b"changed!").unwrap();
        let Body::Scratch(copy) = &prepared.body else {
            panic!("owned disk copy");
        };
        let copy_path = copy.path().to_owned();
        let (base, server) = serve(|base| {
            (0..2)
                .flat_map(|_| {
                    vec![
                        (201, reserved(base)),
                        (200, String::new()),
                        (200, completed("file", "text/plain", "notes.txt", 8)),
                    ]
                })
                .collect()
        });
        for _ in 0..2 {
            upload(
                &Api::new(&base).unwrap(),
                "token",
                "channel",
                prepared.clone(),
                Arc::new(|_| {}),
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
            assert!(
                copy_path.exists(),
                "completion does not release pending bytes"
            );
        }
        let requests = server.join().unwrap();
        assert_eq!(requests[1].body, b"original");
        assert_eq!(requests[4].body, b"original");
        drop(prepared);
        assert!(
            !copy_path.exists(),
            "the last owner removes its working copy"
        );
    }

    #[test]
    fn prepared_bytes_open_from_a_file_of_their_own() {
        let prepared = |body| Prepared {
            name: "edited.webp".into(),
            content_type: "image/webp".into(),
            kind: AttachmentKind::Image,
            source_size: 9,
            size: 5,
            body,
            width: None,
            height: None,
            duration_ms: None,
            preview: None,
            thumbnail: None,
            voice: None,
        };
        // Bytes kept in memory are written out, named for other apps.
        let copy = prepared(Body::Memory(Arc::from(&b"bytes"[..])))
            .on_disk()
            .unwrap();
        assert_eq!(copy.path().extension(), Some("webp".as_ref()));
        assert_eq!(std::fs::read(copy.path()).unwrap(), b"bytes");
        // A stored copy is that file itself.
        let stored = prepared(Body::Scratch(copy.clone()));
        assert!(Arc::ptr_eq(&stored.on_disk().unwrap(), &copy));
        let path = copy.path().to_owned();
        drop((stored, copy));
        assert!(!path.exists(), "the last owner removes it");
    }

    #[test]
    fn pictures_upload_with_their_purpose_and_cancel_when_refused() {
        let bytes = b"GIF89a\x30\x00\x30\x00 fixture bytes".to_vec();
        let request = json!({
            "purpose": "avatar", "filename": "avatar.gif", "contentType": "image/gif",
            "byteSize": bytes.len(), "width": 48, "height": 48
        });
        let reserved = |base: &str| {
            json!({
                "id": "pic00000001",
                "kind": "image",
                "upload": {"method": "PUT", "url": format!("{base}/r2/original/pic00000001?X-Amz-Signature=s"), "headers": {
                    "content-type": "image/gif",
                    "content-disposition": "inline; filename=\"avatar.gif\""
                }}
            })
            .to_string()
        };
        let (base, server) = serve(|base| {
            vec![
                (201, reserved(base)),
                (200, String::new()),
                (409, r#"{"error":"upload not finished"}"#.into()),
                (
                    200,
                    json!({"id": "pic00000001", "kind": "image", "account": {
                        "id": "u1", "avatarId": 4, "avatarAsset": "pic00000001",
                        "avatarUrl": "https://cdn.caper.chat/assets/pic00000001?exp=1&sig=x"
                    }})
                    .to_string(),
                ),
            ]
        });
        let (id, completed) = upload_picture_with_delays(
            &Api::new(&base).unwrap(),
            "account-token",
            request.clone(),
            bytes.clone(),
            &[Duration::from_millis(1)],
        )
        .unwrap();
        assert_eq!(id, "pic00000001");
        assert_eq!(completed["account"]["avatarAsset"], "pic00000001");
        let requests = server.join().unwrap();
        let lines: Vec<_> = requests
            .iter()
            .map(|request| request.line.as_str())
            .collect();
        assert_eq!(
            lines,
            [
                "POST /api/assets HTTP/1.1",
                "PUT /r2/original/pic00000001?X-Amz-Signature=s HTTP/1.1",
                "POST /api/assets/pic00000001/complete HTTP/1.1",
                "POST /api/assets/pic00000001/complete HTTP/1.1",
            ]
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&requests[0].body).unwrap(),
            request
        );
        let put = &requests[1];
        assert_eq!(put.body, bytes, "GIFs go up byte for byte");
        assert_eq!(put.headers["content-type"], "image/gif");
        assert_eq!(
            put.headers["content-disposition"],
            "inline; filename=\"avatar.gif\""
        );
        assert_eq!(put.headers["content-length"], bytes.len().to_string());
        assert_no_credentials(put);
        // A picture the server refuses is cancelled and explained.
        let (base, server) = serve(|base| {
            vec![
                (201, reserved(base)),
                (200, String::new()),
                (
                    422,
                    r#"{"error":"invalid picture","code":"picture_invalid"}"#.into(),
                ),
                (200, String::new()),
            ]
        });
        let error = upload_picture_with_delays(
            &Api::new(&base).unwrap(),
            "account-token",
            request,
            bytes,
            &[],
        )
        .unwrap_err();
        assert_eq!(error.status, Some(422));
        assert_eq!(error.code.as_deref(), Some("picture_invalid"));
        assert_eq!(
            crate::pictures::upload_failure(&error, &crate::pictures::Target::Avatar).message,
            crate::pictures::INVALID
        );
        let requests = server.join().unwrap();
        assert_eq!(
            requests[3].line,
            "POST /api/assets/pic00000001/cancel HTTP/1.1"
        );
    }

    #[test]
    fn compressed_still_uploads_preview_then_file_and_retries_complete() {
        // A large few-colour screenshot: lossless WebP (smaller than its
        // exact palette PNG) with a preview.
        let scratch = Scratch::new("still");
        let image = image::RgbaImage::from_fn(1280, 720, |x, y| {
            image::Rgba(if (x / 40 + y / 40) % 2 == 0 {
                [12, 13, 15, 255]
            } else {
                [243, 244, 245, 255]
            })
        });
        let mut source = Vec::new();
        image::DynamicImage::ImageRgba8(image.clone())
            .write_to(
                &mut std::io::Cursor::new(&mut source),
                image::ImageFormat::Bmp,
            )
            .unwrap();
        let path = scratch.file("Screenshot.bmp", &source);
        let prepared = prepare_path(&path, &Compression::default()).unwrap();
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "Screenshot.webp");
        assert_eq!(prepared.kind, AttachmentKind::Image);
        assert_eq!(prepared.source_size, source.len() as u64);
        assert!(prepared.size < prepared.source_size);
        assert_eq!(
            prepared.thumbnail.as_ref().unwrap().dimensions(),
            (720, 405)
        );
        let Body::Memory(stored) = &prepared.body else {
            panic!("compressed stills upload from memory");
        };
        let stored = stored.clone();
        let preview = prepared.preview.clone().unwrap();
        let (base, server) = serve(|base| {
            let reserved = json!({
                "id": "asset0001",
                "kind": "image",
                "upload": {"method": "PUT", "url": format!("{base}/r2/original/asset0001?X-Amz-Signature=s"), "headers": {
                    "content-type": "image/webp",
                    "content-disposition": "inline; filename=\"Screenshot.webp\""
                }},
                "previewUpload": {"method": "PUT", "url": format!("{base}/r2/preview/asset0001?X-Amz-Signature=p"), "headers": {
                    "content-type": "image/jpeg"
                }},
                "storage": {"used": 23, "limit": 1000}
            });
            vec![
                (201, reserved.to_string()),
                (200, String::new()),
                (200, String::new()),
                (409, r#"{"error":"upload not finished"}"#.into()),
                (
                    200,
                    completed("image", "image/webp", "Screenshot.webp", stored.len()),
                ),
            ]
        });
        let api = Api::new(&base).unwrap();
        let (seen, progress) = recorder();
        let attachment = upload_with_delays(
            &api,
            "account-token",
            "chan00000001",
            prepared,
            progress,
            Arc::new(AtomicBool::new(false)),
            &[Duration::from_millis(1); 2],
            &[],
        )
        .unwrap();
        assert_eq!(attachment.id, "asset0001");
        assert_eq!(attachment.kind, AttachmentKind::Image);
        assert_eq!(attachment.status, crate::model::AttachmentStatus::Ready);
        let requests = server.join().unwrap();
        let lines: Vec<_> = requests
            .iter()
            .map(|request| request.line.as_str())
            .collect();
        assert_eq!(
            lines,
            [
                "POST /api/assets HTTP/1.1",
                "PUT /r2/preview/asset0001?X-Amz-Signature=p HTTP/1.1",
                "PUT /r2/original/asset0001?X-Amz-Signature=s HTTP/1.1",
                "POST /api/assets/asset0001/complete HTTP/1.1",
                "POST /api/assets/asset0001/complete HTTP/1.1",
            ]
        );
        let reservation: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(
            reservation,
            json!({
                "channelId": "chan00000001", "filename": "Screenshot.webp", "contentType": "image/webp",
                "byteSize": stored.len(), "sourceByteSize": source.len(),
                "width": 1280, "height": 720,
                "preview": {"contentType": "image/jpeg", "byteSize": preview.len()},
                "multipart": true
            })
        );
        for api_request in [&requests[0], &requests[3], &requests[4]] {
            assert_eq!(
                api_request.headers.get("authorization").map(String::as_str),
                Some("Bearer account-token")
            );
        }
        let put_preview = &requests[1];
        assert_eq!(put_preview.body, preview);
        assert_eq!(put_preview.headers["content-type"], "image/jpeg");
        assert_eq!(
            put_preview.headers["content-length"],
            preview.len().to_string()
        );
        let original = &requests[2];
        assert_eq!(original.body.as_slice(), stored.as_ref());
        assert_eq!(original.headers["content-type"], "image/webp");
        assert_eq!(original.headers["content-length"], stored.len().to_string());
        assert_eq!(
            original.headers["content-disposition"],
            "inline; filename=\"Screenshot.webp\""
        );
        for put in [put_preview, original] {
            assert_no_credentials(put);
        }
        // The stored bytes are exactly the source pixels.
        assert_eq!(
            image::load_from_memory(&original.body).unwrap().to_rgba8(),
            image
        );
        let progress = seen.lock().unwrap();
        assert_eq!(progress.last(), Some(&1.0));
        assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn videos_stream_from_disk_without_location_and_with_header_metadata() {
        let scratch = Scratch::new("video");
        let mut mvhd = vec![0; 100];
        mvhd[12..16].copy_from_slice(&1000_u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&2500_u32.to_be_bytes());
        let mp4_box = |kind: &[u8; 4], body: &[u8]| {
            let mut bytes = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            bytes.extend_from_slice(kind);
            bytes.extend_from_slice(body);
            bytes
        };
        let mut file = mp4_box(b"ftyp", b"isom\0\0\0\0");
        file.extend(mp4_box(b"mdat", &[5; 333]));
        let mut moov = mp4_box(b"mvhd", &mvhd);
        moov.extend(mp4_box(
            b"udta",
            &mp4_box(b"\xa9xyz", b"+40.6892-074.0445/"),
        ));
        file.extend(mp4_box(b"moov", &moov));
        let path = scratch.file("clip.mp4", &file);
        let prepared = prepare_path(&path, &Compression::default()).unwrap();
        assert_eq!(prepared.content_type, "video/mp4");
        assert_eq!(prepared.kind, AttachmentKind::Video);
        let Body::File { patches, .. } = &prepared.body else {
            panic!("videos stream from disk");
        };
        assert_eq!(patches.len(), 1, "moov/udta is blanked");
        assert_eq!(prepared.duration_ms, Some(2500));
        assert!(prepared.preview.is_none());
        let (base, server) = serve(|base| {
            vec![
                (201, reserved(base)),
                (200, String::new()),
                (200, completed("video", "video/mp4", "clip.mp4", file.len())),
            ]
        });
        let api = Api::new(&base).unwrap();
        upload(
            &api,
            "token",
            "chan",
            prepared,
            Arc::new(|_| {}),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let requests = server.join().unwrap();
        let reservation: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(
            reservation,
            json!({
                "channelId": "chan", "filename": "clip.mp4", "contentType": "video/mp4",
                "byteSize": file.len(), "sourceByteSize": file.len(), "durationMs": 2500,
                "multipart": true
            })
        );
        // Same length and samples; the location box is now zero-filled `free`.
        let sent = &requests[1].body;
        assert_eq!(sent.len(), file.len());
        assert_eq!(sent[..16 + 8 + 333], file[..16 + 8 + 333]);
        assert!(!sent.windows(7).any(|window| window == b"+40.689"));
        assert!(sent.windows(4).any(|window| window == b"free"));
        assert_eq!(
            compress::probe_mp4(&mut std::io::Cursor::new(sent)).duration_ms,
            Some(2500)
        );
        assert_no_credentials(&requests[1]);
        assert_eq!(
            prepare_path(&scratch.file("empty.txt", b""), &Compression::default()).err(),
            Some("empty.txt is empty.".into())
        );
        assert_eq!(
            prepare_path(&scratch.0, &Compression::default())
                .err()
                .map(|error| error.ends_with("is not a file.")),
            Some(true)
        );
    }

    #[test]
    fn complete_gives_up_after_its_retries_and_reports_size_mismatch() {
        let scratch = Scratch::new("complete");
        let path = scratch.file("a.bin", b"x");
        let (base, server) = serve(|base| {
            vec![
                (201, reserved(base)),
                (200, String::new()),
                (409, r#"{"error":"upload not finished"}"#.into()),
                (409, r#"{"error":"upload not finished"}"#.into()),
                (204, String::new()),
                (201, reserved(base)),
                (200, String::new()),
                (
                    422,
                    r#"{"error":"file does not match its declared size or type"}"#.into(),
                ),
                (204, String::new()),
            ]
        });
        let api = Api::new(&base).unwrap();
        let attempt = || {
            upload_with_delays(
                &api,
                "token",
                "chan",
                prepare_path(&path, &Compression::default()).unwrap(),
                Arc::new(|_| {}),
                Arc::new(AtomicBool::new(false)),
                &[Duration::from_millis(1)],
                &[],
            )
            .unwrap_err()
        };
        let pending = attempt();
        assert_eq!(pending.status, Some(409));
        assert_eq!(pending.message, "upload not finished");
        let mismatch = attempt();
        assert_eq!(mismatch.status, Some(422));
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 9);
        for index in [4, 8] {
            assert_eq!(
                requests[index].line,
                "POST /api/assets/asset0001/cancel HTTP/1.1"
            );
            assert_eq!(
                requests[index]
                    .headers
                    .get("authorization")
                    .map(String::as_str),
                Some("Bearer token")
            );
        }
    }

    /// Like `serve`, but answering each request by its line, as concurrent
    /// part uploads arrive in no fixed order. Records every request.
    fn serve_by(
        respond: impl Fn(&str, &str, &Request) -> (u16, String) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<Request>>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (recorded, origin) = (seen.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let mut headers = BTreeMap::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    let (name, value) = header.trim_end().split_once(':').unwrap();
                    headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                }
                let length = headers
                    .get("content-length")
                    .map_or(0, |length| length.parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request = Request {
                    line: line.trim_end().to_owned(),
                    headers,
                    body,
                };
                let (status, reply) = respond(&origin, &request.line, &request);
                // Recorded before replying, so a client that has its answer
                // always finds its request here.
                recorded.lock().unwrap().push(request);
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        (base, seen)
    }

    #[test]
    fn large_files_go_up_in_parts_and_a_failed_part_alone_is_signed_again() {
        let scratch = Scratch::new("parts");
        let original: Vec<u8> = (0..10u8).map(|byte| byte * 7 + 3).collect();
        let path = scratch.file("big.mp4", &original);
        // Metadata blanking spans parts 1–3: "free" over 3..7, zeros over 7..9.
        let mut expected = original.clone();
        expected[3..7].copy_from_slice(b"free");
        expected[7..9].fill(0);
        let failed_once = Arc::new(AtomicBool::new(false));
        let (base, seen) = serve_by({
            let failed_once = failed_once.clone();
            move |base, line, request| match line.split(' ').nth(1).unwrap() {
                "/api/assets" => (
                    201,
                    json!({"id": "asset0001", "kind": "video",
                        "multipart": {"partBytes": 4, "partCount": 3}})
                    .to_string(),
                ),
                "/api/assets/asset0001/parts" => {
                    let asked: Value = serde_json::from_slice(&request.body).unwrap();
                    let parts: Vec<Value> = asked["parts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|number| {
                            json!({"number": number, "method": "PUT",
                            "url": format!("{base}/r2/part/{number}?sig=s"), "headers": {}})
                        })
                        .collect();
                    (200, json!({ "parts": parts }).to_string())
                }
                "/r2/part/2?sig=s" if !failed_once.swap(true, Ordering::SeqCst) => {
                    (500, String::new())
                }
                path if path.starts_with("/r2/part/") => (200, String::new()),
                "/api/assets/asset0001/complete" => {
                    (200, completed("video", "video/mp4", "big.mp4", 10))
                }
                _ => (404, String::new()),
            }
        });
        let prepared = Prepared {
            name: "big.mp4".into(),
            content_type: "video/mp4".into(),
            kind: AttachmentKind::Video,
            source_size: 10,
            size: 10,
            body: Body::File {
                path,
                patches: vec![crate::metadata::Patch {
                    kind: 3,
                    body: 7..9,
                }],
            },
            width: None,
            height: None,
            duration_ms: None,
            preview: None,
            thumbnail: None,
            voice: None,
        };
        let (progress, reporter) = recorder();
        let attachment = upload_with_delays(
            &Api::new(&base).unwrap(),
            "token",
            "chan",
            prepared,
            reporter,
            Arc::new(AtomicBool::new(false)),
            &[],
            &[Duration::from_millis(1)],
        )
        .unwrap();
        assert_eq!(attachment.id, "asset0001");
        assert_eq!(progress.lock().unwrap().last(), Some(&1.0));
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        let reserve: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(reserve["multipart"], true);
        let mut parts: Vec<(&str, &Request)> = requests
            .iter()
            .filter_map(|request| {
                let path = request.line.strip_prefix("PUT /r2/part/")?;
                Some((path.split('?').next()?, request))
            })
            .collect();
        assert_eq!(parts.len(), 4, "three parts plus one retry");
        parts.retain(|(_, request)| !request.body.is_empty());
        parts.sort_by_key(|(number, _)| *number);
        parts.dedup_by_key(|(number, _)| *number);
        assert_eq!(
            parts
                .iter()
                .flat_map(|(_, request)| request.body.clone())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            parts
                .iter()
                .map(|(_, request)| request.body.len())
                .collect::<Vec<_>>(),
            [4, 4, 2]
        );
        for (_, put) in &parts {
            assert_no_credentials(put);
        }
        let mut asked: Vec<u64> = requests
            .iter()
            .filter(|request| request.line.starts_with("POST /api/assets/asset0001/parts"))
            .flat_map(|request| {
                let body: Value = serde_json::from_slice(&request.body).unwrap();
                body["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|number| number.as_u64().unwrap())
                    .collect::<Vec<_>>()
            })
            .collect();
        asked.sort_unstable();
        assert_eq!(asked, [1, 2, 2, 3], "only the failed part is signed again");
        assert!(requests.iter().any(|request| {
            request
                .line
                .starts_with("POST /api/assets/asset0001/complete")
        }));
    }

    #[test]
    fn missing_parts_are_not_retried_and_too_large_media_reads_like_web() {
        let (base, server) = serve(|base| {
            vec![
                (201, reserved(base)),
                (200, String::new()),
                (
                    409,
                    r#"{"error":"upload incomplete","code":"upload_incomplete"}"#.into(),
                ),
                (204, String::new()),
                (
                    413,
                    r#"{"error":"photos, videos and audio can be up to 5 GiB","code":"media_too_large"}"#
                        .into(),
                ),
            ]
        });
        let api = Api::new(&base).unwrap();
        let attempt = || {
            upload_with_delays(
                &api,
                "token",
                "chan",
                prepare_bytes("a.txt", b"x".to_vec(), &Compression::default()),
                Arc::new(|_| {}),
                Arc::new(AtomicBool::new(false)),
                &[Duration::from_millis(1); 3],
                &[],
            )
            .unwrap_err()
            .message
        };
        assert_eq!(
            attempt(),
            "This file didn\u{2019}t upload completely. Try again."
        );
        assert_eq!(attempt(), "Photos, videos and audio can be up to 5 GB.");
        let requests = server.join().unwrap();
        assert_eq!(
            requests[3].line,
            "POST /api/assets/asset0001/cancel HTTP/1.1"
        );
    }

    #[test]
    fn storage_full_and_server_errors_are_explicit() {
        let (base, server) = serve(|_| {
            vec![
                (
                    413,
                    r#"{"error":"storage limit reached","code":"storage_full"}"#.into(),
                ),
                (413, r#"{"error":"too big"}"#.into()),
                (
                    429,
                    r#"{"error":"uploading too quickly; try again shortly"}"#.into(),
                ),
            ]
        });
        let api = Api::new(&base).unwrap();
        let attempt = || {
            upload(
                &api,
                "token",
                "chan00000001",
                prepare_bytes("a.txt", b"x".to_vec(), &Compression::default()),
                Arc::new(|_| {}),
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap_err()
        };
        let full = attempt();
        assert!(full.storage_full);
        assert_eq!(full.message, "You’ve used all of your file storage.");
        let large = attempt();
        assert!(!large.storage_full);
        assert_eq!(large.message, "This file is too large to upload.");
        assert_eq!(
            attempt().message,
            "uploading too quickly; try again shortly"
        );
        assert_eq!(server.join().unwrap().len(), 3);
    }

    #[test]
    fn cancelled_uploads_never_reserve_and_bad_storage_urls_are_refused() {
        let api = Api::new("http://127.0.0.1:9").unwrap();
        let cancelled = upload(
            &api,
            "token",
            "chan",
            prepare_bytes("a.txt", b"x".to_vec(), &Compression::default()),
            Arc::new(|_| {}),
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap_err();
        assert_eq!(cancelled.message, "Upload cancelled.");
        let refused = api
            .put_presigned(
                "http://storage.example/original/x",
                &BTreeMap::new(),
                reqwest::blocking::Body::from(vec![1]),
            )
            .unwrap_err();
        assert_eq!(
            refused.message,
            "Couldn\u{2019}t upload this file. Try again."
        );
    }

    #[test]
    fn send_includes_attachment_ids_only_when_present() {
        let message = |text: &str| {
            json!({
                "id": "m1", "channelId": "chan", "seq": "1", "createdAt": "2026-10-03T00:00:00Z",
                "clientMessageId": "client", "author": {"id": "u", "name": "U", "isGuest": false},
                "content": {"version": 1, "type": "text", "text": text, "attachments": [
                    {"id": "asset0001", "kind": "image", "contentType": "image/png", "name": "a.png", "size": 4,
                     "status": "processing"}
                ]}
            })
            .to_string()
        };
        let (base, server) = serve(|_| vec![(200, message("")), (200, message("hi"))]);
        let api = Api::new(&base).unwrap();
        let sent = api
            .send(
                Some("token"),
                "chat",
                "chan",
                "client",
                "",
                &["asset0001".into()],
                &[],
                (None, false),
                None,
                None,
                false,
            )
            .unwrap();
        assert_eq!(sent.content.attachments.len(), 1);
        api.send(
            Some("token"),
            "chat",
            "chan",
            "client",
            "hi",
            &[],
            &[],
            (None, false),
            None,
            None,
            false,
        )
        .unwrap();
        let requests = server.join().unwrap();
        let first: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(
            first,
            json!({"clientMessageId": "client", "text": "", "attachmentIds": ["asset0001"]})
        );
        let second: Value = serde_json::from_slice(&requests[1].body).unwrap();
        assert_eq!(second, json!({"clientMessageId": "client", "text": "hi"}));
    }

    #[test]
    fn attachment_url_refresh_and_usage_are_parsed_tolerantly() {
        let (base, server) = serve(|_| {
            vec![
                (
                    200,
                    json!({"urls": {
                        "a": {"url": "https://cdn.caper.chat/original/a?exp=9&sig=s", "previewUrl": "https://cdn.caper.chat/preview/a?exp=9&sig=p"},
                        "processing": {"previewUrl": "https://cdn.caper.chat/preview/p?exp=9&sig=p"},
                        "b": {"url": "javascript:alert(1)"},
                        "c": {"nope": true}
                    }})
                    .to_string(),
                ),
                (
                    200,
                    json!({"used": 1, "limit": 2, "compression": {"imageQuality": 70, "paletteColors": 64}})
                        .to_string(),
                ),
                (200, json!({"used": 1, "limit": 2}).to_string()),
                (503, r#"{"error":"uploads are not configured"}"#.into()),
            ]
        });
        let api = Api::new(&base).unwrap();
        let urls = api
            .attachment_urls(
                "token",
                &["a".into(), "processing".into(), "b".into(), "c".into()],
            )
            .unwrap();
        assert_eq!(urls.keys().collect::<Vec<_>>(), ["a", "processing"]);
        assert_eq!(urls["processing"].url, None);
        let settings = api.asset_usage("token").unwrap();
        assert_eq!(settings.image_quality, 70);
        assert_eq!(settings.palette_colors, 64);
        assert_eq!(settings.image_max_edge, 4096);
        // Without settings the defaults apply.
        assert_eq!(api.asset_usage("token").unwrap(), Compression::default());
        assert!(api.asset_usage("token").is_err());
        let requests = server.join().unwrap();
        assert_eq!(requests[0].line, "POST /api/assets/urls HTTP/1.1");
        assert_eq!(requests[1].line, "GET /api/assets/usage HTTP/1.1");
    }

    #[test]
    fn sizes_read_like_the_web_client() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(143 * 1024), "143 KB");
        assert_eq!(format_bytes(1_677_722), "1.6 MB");
        assert_eq!(format_bytes(2_147_483_648), "2.0 GB");
        assert_eq!(size_label(1_677_722, Some(146_432)), "1.6 MB → 143 KB");
        assert_eq!(size_label(2048, Some(2048)), "2.0 KB");
        assert_eq!(size_label(2048, None), "2.0 KB");
    }

    /// An edited clip through the real pipeline (`CAPER_FFMPEG`): turned,
    /// cropped and always re-encoded, even though it would otherwise upload
    /// unchanged. With an FFmpeg that can overlay (a distribution build), a
    /// drawn dot is in every frame; Caper's trimmed build refuses the marks
    /// rather than uploading without them.
    #[test]
    #[ignore = "needs CAPER_FFMPEG (and CAPER_FFMPEG_FIXTURES with lavfi and libx264 if it lacks them)"]
    fn edited_videos_are_turned_cropped_and_marked_or_refused() {
        use crate::attachment_edit::{Crop, Edit, Mark};
        let binary = crate::ffmpeg::binary().expect("set CAPER_FFMPEG");
        let scratch = Scratch::new("edited-video");
        let picked = scratch.0.join("clip.mp4");
        let status = crate::ffmpeg::command(&crate::ffmpeg::fixture_binary())
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .args(["color=c=0x404040:size=640x360:rate=30", "-t", "1"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-b:v", "500k"])
            .arg(&picked)
            .status()
            .unwrap();
        assert!(status.success());
        let turned = Edit {
            rotation: 90,
            crop: Crop {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            },
            marks: Vec::new(),
        };
        let prepared = prepare_edited_path(
            &picked,
            "clip.mp4",
            &turned,
            &Compression::default(),
            &|_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            (prepared.name.as_str(), prepared.content_type.as_str()),
            ("clip.mp4", "video/mp4")
        );
        assert_eq!((prepared.width, prepared.height), (Some(180), Some(640)));
        assert!(prepared.thumbnail.is_some() && prepared.preview.is_some());
        let Body::Scratch(output) = &prepared.body else {
            panic!("the edited copy uploads");
        };
        let probe = crate::ffmpeg::probe(binary, output.path()).unwrap();
        assert_eq!(probe.video.unwrap().codec, "h264");
        // HDR is tone mapped after the crop, as unedited videos are.
        let hdr = scratch.0.join("hdr.mov");
        let status = crate::ffmpeg::command(&crate::ffmpeg::fixture_binary())
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .args(["testsrc2=size=640x360:rate=30", "-t", "1"])
            .args(["-c:v", "libx265", "-x265-params", "log-level=error"])
            .args(["-pix_fmt", "yuv420p10le", "-color_primaries", "bt2020"])
            .args([
                "-color_trc",
                "arib-std-b67",
                "-colorspace",
                "bt2020nc",
                "-tag:v",
                "hvc1",
            ])
            .arg(&hdr)
            .status()
            .unwrap();
        assert!(status.success());
        let prepared = prepare_edited_path(
            &hdr,
            "hdr.mov",
            &turned,
            &Compression::default(),
            &|_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(prepared.name, "hdr.mp4");
        let Body::Scratch(output) = &prepared.body else {
            panic!("the edited copy uploads");
        };
        let video = crate::ffmpeg::probe(binary, output.path())
            .unwrap()
            .video
            .unwrap();
        assert_eq!(
            (video.codec.as_str(), video.width, video.height, video.hdr),
            ("h264", 180, 640, false)
        );
        let marked = Edit {
            marks: vec![Mark::Stroke {
                color: [255, 0, 0],
                width: 0.1,
                points: vec![0.25, 0.5],
            }],
            ..turned
        };
        let result = prepare_edited_path(
            &picked,
            "clip.mp4",
            &marked,
            &Compression::default(),
            &|_| {},
            &AtomicBool::new(false),
        );
        if !crate::ffmpeg::overlays(binary) {
            assert_eq!(
                result.err().as_deref(),
                Some(crate::attachment_edit::FAILED)
            );
            return;
        }
        let prepared = result.unwrap();
        let Body::Scratch(output) = &prepared.body else {
            panic!("the edited copy uploads");
        };
        // The dot sits in the middle of the cropped, turned frame.
        let frame = crate::ffmpeg::command(binary)
            .args(["-loglevel", "error", "-ss", "0.5", "-i"])
            .arg(output.path())
            .args([
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .output()
            .unwrap()
            .stdout;
        assert_eq!(frame.len(), 180 * 640 * 3);
        let at = |x: usize, y: usize| &frame[(y * 180 + x) * 3..(y * 180 + x) * 3 + 3];
        let centre = at(90, 320);
        assert!(
            centre[0] > 200 && centre[1] < 60 && centre[2] < 60,
            "{centre:?}"
        );
        let corner = at(10, 10);
        assert!(
            corner.iter().all(|value| (40..=90).contains(value)),
            "{corner:?}"
        );
    }

    /// A phone-style clip through the real pipeline (`CAPER_FFMPEG`, the
    /// shipped build or a distribution FFmpeg; its input made by
    /// `CAPER_FFMPEG_FIXTURES`): 4K HEVC HLG, rotated to portrait, becomes
    /// 1440×2560 SDR H.264 with a poster, and its compressed copy is removed
    /// with the upload body.
    #[test]
    #[ignore = "needs CAPER_FFMPEG (and CAPER_FFMPEG_FIXTURES with lavfi and libx265 if it lacks them)"]
    fn phone_hdr_video_is_compressed_tone_mapped_and_cleaned_up() {
        let binary = crate::ffmpeg::binary().expect("set CAPER_FFMPEG");
        let scratch = Scratch::new("video");
        let encoded = scratch.0.join("encoded.mov");
        let fixtures = crate::ffmpeg::fixture_binary();
        let status = crate::ffmpeg::command(&fixtures)
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=3840x2160:rate=30",
            ])
            .args(["-f", "lavfi", "-i", "sine=sample_rate=48000", "-t", "1"])
            .args([
                "-c:v",
                "libx265",
                // x265 writes the colour into the stream only when told
                // directly; `-color_trc` alone leaves the clip unmarked.
                "-x265-params",
                "log-level=error:colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc",
                "-pix_fmt",
                "yuv420p10le",
            ])
            .args([
                "-color_primaries",
                "bt2020",
                "-color_trc",
                "arib-std-b67",
                "-colorspace",
                "bt2020nc",
            ])
            .args(["-c:a", "aac", "-tag:v", "hvc1"])
            .arg(&encoded)
            .status()
            .unwrap();
        assert!(status.success());
        let picked = scratch.0.join("IMG_0001.MOV");
        let status = crate::ffmpeg::command(&fixtures)
            .args(["-loglevel", "error", "-display_rotation", "90", "-i"])
            .arg(&encoded)
            .args(["-c", "copy"])
            .arg(&picked)
            .status()
            .unwrap();
        assert!(status.success());
        let source = crate::ffmpeg::probe(binary, &picked).unwrap();
        assert!(source.video.as_ref().is_some_and(|video| video.hdr));
        let reported = std::sync::Mutex::new(Vec::new());
        let prepared = prepare_path_with(
            &picked,
            &Compression::default(),
            &|fraction| reported.lock().unwrap().push(fraction),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(prepared.content_type, "video/mp4");
        assert_eq!(prepared.name, "IMG_0001.mp4");
        assert_eq!((prepared.width, prepared.height), (Some(1440), Some(2560)));
        assert!(
            prepared
                .duration_ms
                .is_some_and(|duration| (900..=1100).contains(&duration))
        );
        assert!(prepared.size > 0 && prepared.size < prepared.source_size);
        assert!(
            prepared
                .preview
                .as_ref()
                .is_some_and(|preview| preview.len() <= compress::PREVIEW_MAX_BYTES)
        );
        assert_eq!(
            prepared.thumbnail.as_ref().map(|image| image.dimensions()),
            Some((360, 640))
        );
        assert!(!reported.lock().unwrap().is_empty());
        let Body::Scratch(copy) = &prepared.body else {
            panic!("the compressed copy uploads");
        };
        let copy = copy.path().to_owned();
        let stored = crate::ffmpeg::probe(binary, &copy).unwrap();
        let video = stored.video.unwrap();
        assert_eq!(
            (video.codec.as_str(), video.width, video.height, video.hdr),
            ("h264", 1440, 2560, false)
        );
        // Every frame kept: a B-frame source once lost three in four.
        assert!(
            video.fps.is_some_and(|fps| (28.0..=32.0).contains(&fps)),
            "{:?}",
            video.fps
        );
        drop(prepared);
        assert!(!copy.exists());
    }
}
