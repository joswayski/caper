//! Attachment preparation before upload: content types, still compression and
//! previews, applying the server's `GET /api/assets/usage` compression
//! settings (docs/media.md, "Client compression and previews"). The API only
//! verifies stored bytes; this saves storage and bandwidth without visible
//! quality loss, and uploads the original whenever a rule cannot be met.
//!
//! - Lossless stills (PNG, BMP, TIFF, lossless WebP) stay lossless: the
//!   smaller of an exact indexed PNG (when the colours fit `paletteColors`)
//!   and lossless WebP (libwebp, the web client's settings), kept only when
//!   smaller than the original.
//! - Photos (JPEG, lossy WebP) become AVIF at `avifQuality` when the server
//!   asks for it (`imageFormat` "avif", see `avif`), else lossy WebP at
//!   `imageQuality` (libwebp); AVIF falls back to WebP, and WebP to JPEG, on
//!   any failure. Scaled to `imageMaxEdge`, kept only when at least 10%
//!   smaller. HEIC (decoded by the bundled media program) converts the same way at
//!   any quality and size, since most clients cannot show it.
//! - Video, GIF, SVG, AVIF, audio and other files upload unchanged, except
//!   that JPEG, PNG and MP4/QuickTime originals lose their metadata
//!   (`metadata`).

use crate::model::AttachmentKind;
use image::metadata::Orientation;
use image::{
    ColorType, DynamicImage, ExtendedColorType, ImageDecoder, ImageReader, Limits, Rgb, RgbImage,
    RgbaImage,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, SeekFrom};

pub const PREVIEW_MAX_BYTES: usize = 512 * 1024;
const PREVIEW_QUALITY: u8 = 80;
/// Decoding enormous stills can exhaust memory; upload those unchanged.
const MAX_COMPRESS_PIXELS: u64 = 50_000_000;
/// Photos are re-encoded only when this much smaller (10%).
const PHOTO_KEEP_RATIO: f64 = 0.9;

/// Server-tunable client compression (`compression` in the usage response).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Compression {
    /// Photo format: only "avif" selects AVIF; anything else (and older
    /// servers, which omit it) means WebP.
    pub image_format: String,
    /// AVIF photo quality on libavif's `quality` scale (`avifenc -q`), 1–100.
    pub avif_quality: u8,
    /// WebP/JPEG photo quality, 1–100, also used when AVIF cannot be encoded.
    /// 100 disables lossy re-encoding in either format.
    pub image_quality: u8,
    /// Longest photo edge in pixels; 0 keeps the original size.
    pub image_max_edge: u32,
    /// Lossless stills with at most this many colours are stored as an exact
    /// indexed PNG. 0 disables; at most 256.
    pub palette_colors: u16,
    pub preview_edge: u32,
    /// Videos whose short edge exceeds this are scaled down; 0 disables
    /// transcoding (`ffmpeg::video_plan`).
    pub video_max_height: u32,
    /// Video target at 1080p30, scaled by pixel count and frame rate.
    pub video_bitrate_kbps: u32,
    /// A re-encode never exceeds this percentage of a non-H.264 source's own
    /// bitrate (H.264 sources: 100%); 0 removes the cap.
    pub video_source_bitrate_percent: u32,
    /// Above 30 fps the target grows with the frame rate, up to this
    /// percentage; 100 turns it off.
    pub video_high_fps_boost_percent: u32,
    pub audio_bitrate_kbps: u32,
}

impl Default for Compression {
    fn default() -> Self {
        Self {
            image_format: "webp".into(),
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

/// Mirrors `assets::kind` on the API: only these render inline.
pub fn attachment_kind(content_type: &str) -> AttachmentKind {
    match content_type {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => {
            AttachmentKind::Image
        }
        "video/mp4" | "video/webm" | "video/quicktime" => AttachmentKind::Video,
        "audio/mpeg" | "audio/mp4" | "audio/x-m4a" | "audio/aac" | "audio/ogg" | "audio/wav"
        | "audio/x-wav" | "audio/webm" | "audio/flac" => AttachmentKind::Audio,
        _ => AttachmentKind::File,
    }
}

/// Mirrors the API's signature check, so a mislabelled file is uploaded as a
/// download instead of being rejected after upload (`422`).
pub fn sniff(content_type: &str, bytes: &[u8]) -> bool {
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
                .any(|brand| at(8, *brand))
        }
        "video/mp4" | "audio/mp4" | "audio/x-m4a" => ftyp,
        "video/quicktime" => {
            ftyp || [b"moov", b"mdat", b"wide", b"free"]
                .iter()
                .any(|kind| at(4, *kind))
        }
        "video/webm" | "audio/webm" => at(0, b"\x1a\x45\xdf\xa3"),
        "audio/mpeg" | "audio/aac" => {
            at(0, b"ID3") || (bytes.len() > 1 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
        }
        "audio/ogg" => at(0, b"OggS"),
        "audio/wav" | "audio/x-wav" => at(0, b"RIFF") && at(8, b"WAVE"),
        "audio/flac" => at(0, b"fLaC"),
        _ => true,
    }
}

/// A lightweight hint for local preview UI. Uploads must use `content_type_for`
/// instead, which also checks the file signature.
pub fn type_from_name(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" | "qt" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/x-m4a",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "json" => "application/json",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
}

/// Desktop files have names, not browser MIME types: guess from the extension,
/// prefer a still's real signature, and fall back to a download when an
/// inline type's signature does not match.
pub fn content_type_for(name: &str, head: &[u8]) -> String {
    let guessed = type_from_name(name);
    let signature = ["image/png", "image/jpeg", "image/gif", "image/webp"]
        .into_iter()
        .find(|candidate| sniff(candidate, head));
    if guessed.starts_with("image/")
        && let Some(signature) = signature
    {
        return signature.into();
    }
    if attachment_kind(guessed) != AttachmentKind::File && !sniff(guessed, head) {
        return "application/octet-stream".into();
    }
    guessed.into()
}

/// How a still may be re-encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StillClass {
    /// PNG, BMP, TIFF, lossless WebP: only lossless encodings.
    Lossless,
    /// JPEG, lossy WebP: AVIF or lossy WebP at the server quality.
    Photo,
    /// HEIC/HEIF: photos most clients cannot show, so always converted.
    Heic,
    /// GIF, SVG, AVIF, animated PNG/WebP, anything else.
    Unchanged,
}

pub fn classify(content_type: &str, bytes: &[u8]) -> StillClass {
    match content_type {
        "image/png" if !png_is_animated(bytes) => StillClass::Lossless,
        "image/bmp" | "image/tiff" => StillClass::Lossless,
        "image/jpeg" => StillClass::Photo,
        "image/heic" | "image/heif" => StillClass::Heic,
        "image/webp" => match webp_bitstream(bytes) {
            Some(WebpBitstream::Lossless) => StillClass::Lossless,
            Some(WebpBitstream::Lossy) => StillClass::Photo,
            None => StillClass::Unchanged,
        },
        _ => StillClass::Unchanged,
    }
}

/// An `acTL` chunk before the image data marks an APNG; only its first frame
/// would survive re-encoding.
pub fn png_is_animated(bytes: &[u8]) -> bool {
    let mut offset = 8;
    while let Some(head) = bytes.get(offset..offset + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        match &head[4..8] {
            b"acTL" => return true,
            b"IDAT" | b"IEND" => return false,
            _ => {}
        }
        offset = match offset.checked_add(12 + length) {
            Some(next) => next,
            None => return false,
        };
    }
    false
}

#[derive(Debug, PartialEq, Eq)]
enum WebpBitstream {
    Lossless,
    Lossy,
}

/// The still bitstream of a WebP file, or `None` when it is animated or
/// malformed.
fn webp_bitstream(bytes: &[u8]) -> Option<WebpBitstream> {
    if !sniff("image/webp", bytes) {
        return None;
    }
    let mut offset = 12;
    while let Some(head) = bytes.get(offset..offset + 8) {
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        match &head[..4] {
            b"VP8L" => return Some(WebpBitstream::Lossless),
            b"VP8 " => return Some(WebpBitstream::Lossy),
            b"ANIM" | b"ANMF" => return None,
            // VP8X flags: bit 1 is animation.
            b"VP8X" if bytes.get(offset + 8).is_some_and(|flags| flags & 0x02 != 0) => {
                return None;
            }
            _ => {}
        }
        // Chunks are padded to an even size.
        offset = offset.checked_add(8 + length + (length & 1))?;
    }
    None
}

/// Keep a lossless re-encoding when it is smaller, or when the original
/// (BMP, TIFF) could not be shown inline at all.
pub fn keep_lossless(original_type: &str, original_size: u64, encoded_size: u64) -> bool {
    attachment_kind(original_type) != AttachmentKind::Image || encoded_size < original_size
}

/// Keep a lossy photo re-encoding only when it is at least 10% smaller.
pub fn keep_photo(original_size: u64, encoded_size: u64) -> bool {
    (encoded_size as f64) < original_size as f64 * PHOTO_KEEP_RATIO
}

pub fn renamed(name: &str, content_type: &str) -> String {
    let extension = match content_type {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/jpeg" => "jpg",
        "video/mp4" => "mp4",
        _ => return name.into(),
    };
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    format!("{stem}.{extension}")
}

/// Longest edge scaled to `edge`, never enlarged.
pub fn fit_within(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if edge == 0 || longest <= edge {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(edge) / f64::from(longest);
    (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum StillEncoding {
    /// The smaller of an exact-palette indexed PNG and lossless WebP.
    Palette,
    /// Lossless WebP (VP8L).
    LosslessWebp,
    /// AVIF at `avifQuality`, falling back to lossy WebP: photos only.
    Avif,
    /// Lossy WebP at `imageQuality`, falling back to JPEG: photos only.
    LossyWebp,
    /// Upload the original.
    None,
}

/// Which encoder a still gets for these settings. Lossless sources never get
/// a lossy encoder, whatever their colour count; HEIC is converted even at
/// quality 100.
pub fn still_encoding(
    class: StillClass,
    settings: &Compression,
    colors_within_palette: bool,
) -> StillEncoding {
    let lossy =
        class == StillClass::Heic || (class == StillClass::Photo && settings.image_quality < 100);
    match class {
        StillClass::Lossless if palette_limit(settings) > 0 && colors_within_palette => {
            StillEncoding::Palette
        }
        StillClass::Lossless => StillEncoding::LosslessWebp,
        _ if lossy && settings.image_format == "avif" => StillEncoding::Avif,
        _ if lossy => StillEncoding::LossyWebp,
        _ => StillEncoding::None,
    }
}

fn palette_limit(settings: &Compression) -> u16 {
    settings.palette_colors.min(256)
}

pub struct PreparedImage {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// JPEG preview, at most [`PREVIEW_MAX_BYTES`].
    pub preview: Option<Vec<u8>>,
    pub thumbnail: Option<RgbaImage>,
}

struct Decoded {
    image: DynamicImage,
    /// Embedded colour profile, carried into re-encodings so colours match.
    icc: Option<Vec<u8>>,
    /// Whether an EXIF orientation was applied to `image`.
    rotated: bool,
}

/// The type of a HEIF-family still from its `ftyp` brands: HEIC or AVIF.
/// `None` for anything else, including HEIF image sequences.
pub fn heif_still(bytes: &[u8]) -> Option<&'static str> {
    if bytes.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let brands = bytes.get(8..size.min(bytes.len()))?;
    let avif = brands
        .get(8..)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|brand| brand == b"avif");
    match brands.get(..4)? {
        b"avif" => Some("image/avif"),
        b"heic" | b"heix" => Some("image/heic"),
        b"mif1" if avif => Some("image/avif"),
        b"mif1" => Some("image/heic"),
        _ => None,
    }
}

/// Decode within memory limits and apply the EXIF orientation. HEIC and
/// AVIF go through the bundled media program, which returns them upright in sRGB.
fn decode(bytes: &[u8]) -> Option<Decoded> {
    decode_with_image(bytes).or_else(|| {
        let image = crate::ffmpeg::decode_still(bytes, heif_still(bytes)?, None)?;
        Some(Decoded {
            image: DynamicImage::ImageRgba8(image),
            icc: None,
            rotated: false,
        })
    })
}

fn decode_with_image(bytes: &[u8]) -> Option<Decoded> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(Decoded {
        image,
        icc,
        rotated: orientation != Orientation::NoTransforms,
    })
}

/// Decode within memory limits, upright (EXIF orientation applied), with its
/// embedded colour profile. Profile pictures and space icons start here.
pub fn decode_upright(bytes: &[u8]) -> Option<(DynamicImage, Option<Vec<u8>>)> {
    decode(bytes).map(|decoded| (decoded.image, decoded.icc))
}

/// Re-encoded files keep an embedded profile only when it describes RGB, the
/// colour model they are written in; anything else uploads unchanged.
fn rgb_profile(icc: Option<&[u8]>) -> bool {
    icc.is_none_or(|icc| icc.get(16..20) == Some(b"RGB "))
}

fn scaled(image: &DynamicImage, edge: u32) -> DynamicImage {
    let (width, height) = fit_within(image.width(), image.height(), edge);
    if (width, height) == (image.width(), image.height()) {
        image.clone()
    } else {
        image.resize_exact(width, height, image::imageops::FilterType::Lanczos3)
    }
}

/// The exact pixels as 8-bit RGB or RGBA (grey widens exactly), or `None`
/// for deeper or float images (re-encoding those would lose precision).
fn lossless_pixels(image: &DynamicImage) -> Option<(Vec<u8>, ExtendedColorType)> {
    match image.color() {
        ColorType::L8 | ColorType::Rgb8 => {
            Some((image.to_rgb8().into_raw(), ExtendedColorType::Rgb8))
        }
        ColorType::La8 | ColorType::Rgba8 => {
            Some((image.to_rgba8().into_raw(), ExtendedColorType::Rgba8))
        }
        _ => None,
    }
}

fn lossless_candidate(
    image: &DynamicImage,
    icc: Option<&[u8]>,
    settings: &Compression,
) -> Option<(Vec<u8>, &'static str)> {
    let (pixels, color) = lossless_pixels(image)?;
    let limit = palette_limit(settings);
    let rgba = image.to_rgba8();
    let exact = (limit > 0)
        .then(|| exact_indexed_rgba(&rgba, limit))
        .flatten();
    let palette = match (
        still_encoding(StillClass::Lossless, settings, exact.is_some()),
        exact,
    ) {
        (StillEncoding::Palette, Some((palette, indices))) => {
            encode_indexed_png(rgba.width(), rgba.height(), &palette, &indices, icc)
                .ok()
                .map(|bytes| (bytes, "image/png"))
        }
        _ => None,
    };
    let webp = encode_lossless_webp(&pixels, image.width(), image.height(), color, icc)
        .ok()
        .map(|bytes| (bytes, "image/webp"));
    // Both are pixel-exact: keep the smaller.
    [palette, webp]
        .into_iter()
        .flatten()
        .min_by_key(|(bytes, _)| bytes.len())
}

/// A photo at the server settings: AVIF when asked for and possible, else
/// lossy WebP, else (opaque only) JPEG. `None` when lossy re-encoding is off
/// or every encoder failed.
fn photo_candidate(
    image: &DynamicImage,
    class: StillClass,
    icc: Option<&[u8]>,
    settings: &Compression,
) -> Option<(Vec<u8>, &'static str)> {
    let encoding = still_encoding(class, settings, false);
    if encoding == StillEncoding::None {
        return None;
    }
    let rgba = image.to_rgba8();
    let opaque = rgba
        .pixels()
        .all(|pixel| pixel[3] == 255)
        .then(|| image.to_rgb8());
    // AVIF here carries no alpha and signals colour without an ICC profile;
    // other photos, and any encoder error, take the WebP path.
    if encoding == StillEncoding::Avif
        && let Some(rgb) = &opaque
        && let Some(primaries) = crate::avif::primaries(icc)
        && let Ok(bytes) = crate::avif::encode(rgb, settings.avif_quality, primaries)
    {
        return Some((bytes, "image/avif"));
    }
    let (pixels, alpha) = match &opaque {
        Some(rgb) => (rgb.as_raw(), false),
        None => (rgba.as_raw(), true),
    };
    let (width, height) = rgba.dimensions();
    if let Ok(bytes) = encode_lossy_webp(pixels, width, height, alpha, settings.image_quality, icc)
    {
        return Some((bytes, "image/webp"));
    }
    // JPEG has no alpha: translucent photos keep their original.
    opaque
        .and_then(|rgb| encode_jpeg(&rgb, settings.image_quality, icc).ok())
        .map(|bytes| (bytes, "image/jpeg"))
}

/// Compress one still and draw its preview and local thumbnail. Undecodable
/// stills upload unchanged.
pub fn prepare_image(
    name: &str,
    bytes: Vec<u8>,
    content_type: &str,
    settings: &Compression,
) -> PreparedImage {
    let mut prepared = PreparedImage {
        bytes,
        content_type: content_type.into(),
        name: name.into(),
        width: None,
        height: None,
        preview: None,
        thumbnail: None,
    };
    let Some(Decoded {
        image,
        icc,
        rotated,
    }) = decode(&prepared.bytes)
    else {
        return prepared;
    };
    let pixels = u64::from(image.width()) * u64::from(image.height());
    prepared.width = Some(image.width());
    prepared.height = Some(image.height());
    let mut source = image;
    let class = classify(content_type, &prepared.bytes);
    if class != StillClass::Unchanged
        && pixels <= MAX_COMPRESS_PIXELS
        && rgb_profile(icc.as_deref())
    {
        // Re-encoding applies the orientation and drops EXIF metadata such
        // as photo GPS coordinates; the colour profile is kept.
        let original_size = prepared.bytes.len() as u64;
        let candidate = match class {
            // Pixel-exact at full size: scaling would soften text.
            // A rotated source is always re-encoded upright: its original
            // would lose the orientation with its metadata.
            StillClass::Lossless => lossless_candidate(&source, icc.as_deref(), settings)
                .filter(|(bytes, _)| {
                    rotated || keep_lossless(content_type, original_size, bytes.len() as u64)
                })
                .map(|(bytes, encoded)| (bytes, encoded, source.clone())),
            StillClass::Photo | StillClass::Heic => {
                let resized = scaled(&source, settings.image_max_edge);
                photo_candidate(&resized, class, icc.as_deref(), settings)
                    .filter(|(bytes, _)| {
                        class == StillClass::Heic || keep_photo(original_size, bytes.len() as u64)
                    })
                    .map(|(bytes, encoded)| (bytes, encoded, resized))
            }
            StillClass::Unchanged => None,
        };
        if let Some((bytes, encoded_type, encoded)) = candidate {
            prepared.width = Some(encoded.width());
            prepared.height = Some(encoded.height());
            prepared.bytes = bytes;
            prepared.content_type = encoded_type.into();
            prepared.name = renamed(name, encoded_type);
            source = encoded;
        }
    }
    if prepared.content_type == content_type {
        // The original is uploaded: drop its location and camera metadata,
        // losslessly. A PNG's orientation lives only in eXIf, so a rotated
        // one that could not be re-encoded keeps it.
        let stripped = match content_type {
            "image/jpeg" => crate::metadata::strip_jpeg(&prepared.bytes),
            "image/png" if !rotated => crate::metadata::strip_png(&prepared.bytes),
            _ => None,
        };
        if let Some(stripped) = stripped {
            prepared.bytes = stripped;
        }
    }
    add_previews(&mut prepared, &source, icc.as_deref(), settings);
    prepared
}

/// The JPEG preview (for large or heavy images) and the local thumbnail,
/// drawn from what is stored.
fn add_previews(
    prepared: &mut PreparedImage,
    source: &DynamicImage,
    icc: Option<&[u8]>,
    settings: &Compression,
) {
    let longest = source.width().max(source.height());
    if attachment_kind(&prepared.content_type) == AttachmentKind::Image
        && settings.preview_edge > 0
        && (longest > settings.preview_edge || prepared.bytes.len() > PREVIEW_MAX_BYTES)
    {
        let preview = scaled(source, settings.preview_edge).to_rgba8();
        prepared.preview = encode_jpeg(
            &composite_onto_white(&preview),
            PREVIEW_QUALITY,
            icc.filter(|icc| rgb_profile(Some(icc))),
        )
        .ok()
        .filter(|bytes| bytes.len() <= PREVIEW_MAX_BYTES);
    }
    prepared.thumbnail = Some(scaled(source, crate::attachments::THUMBNAIL_EDGE).to_rgba8());
}

/// A still with its edit applied (`attachment_edit::render`) at the
/// original's native resolution, then encoded by the source's class like
/// [`prepare_image`], except that the result is always used: the original is
/// not an option. Photos are scaled to `imageMaxEdge`; lossless sources never
/// are. PNG is the fallback when the preferred encoders fail. The output is
/// upright and carries no EXIF.
pub fn prepare_edited_image(
    name: &str,
    bytes: &[u8],
    content_type: &str,
    settings: &Compression,
    edit: &crate::attachment_edit::Edit,
) -> Result<PreparedImage, String> {
    let failed = || crate::attachment_edit::FAILED.to_owned();
    let class = match classify(content_type, bytes) {
        // AVIF uploads keep their bytes, but an edited one is a new photo.
        StillClass::Unchanged if content_type == "image/avif" => StillClass::Photo,
        class => class,
    };
    if class == StillClass::Unchanged {
        return Err(failed());
    }
    let Decoded { image, icc, .. } = decode(bytes).ok_or_else(failed)?;
    let rendered = crate::attachment_edit::render(&image, edit).ok_or_else(failed)?;
    drop(image);
    // Pixels are written as RGB: a profile for another colour model is dropped.
    let icc = icc.filter(|icc| rgb_profile(Some(icc)));
    let source = match class {
        StillClass::Photo | StillClass::Heic => scaled(&rendered, settings.image_max_edge),
        _ => rendered,
    };
    let candidate = match class {
        StillClass::Lossless => lossless_candidate(&source, icc.as_deref(), settings),
        _ => photo_candidate(&source, class, icc.as_deref(), settings),
    };
    let (bytes, encoded_type) = match candidate {
        Some((bytes, encoded_type)) => (bytes, encoded_type),
        None => (
            encode_png(&source, icc.as_deref()).ok_or_else(failed)?,
            "image/png",
        ),
    };
    let mut prepared = PreparedImage {
        bytes,
        content_type: encoded_type.into(),
        name: renamed(name, encoded_type),
        width: Some(source.width()),
        height: Some(source.height()),
        preview: None,
        thumbnail: None,
    };
    add_previews(&mut prepared, &source, icc.as_deref(), settings);
    Ok(prepared)
}

/// Any decoded still as PNG, at its own bit depth, with its colour profile.
fn encode_png(image: &DynamicImage, icc: Option<&[u8]>) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    if let Some(icc) = icc {
        let _ = encoder.set_icc_profile(icc.to_vec());
    }
    // PNG has no float samples.
    let widened;
    let image = match image.color() {
        ColorType::Rgb32F => {
            widened = DynamicImage::ImageRgb16(image.to_rgb16());
            &widened
        }
        ColorType::Rgba32F => {
            widened = DynamicImage::ImageRgba16(image.to_rgba16());
            &widened
        }
        _ => image,
    };
    encoder
        .write_image(
            image.as_bytes(),
            image.width(),
            image.height(),
            image.color().into(),
        )
        .ok()?;
    Some(bytes)
}

// Adapted from joswayski/captures `crates/captures-image/src/encoding.rs`
// (Apache-2.0, same author): full-resolution chroma and ImageMagick tables.
/// A video poster's preview: the same JPEG as still previews, within the
/// preview byte limit.
pub fn encode_preview_jpeg(poster: &RgbImage) -> Option<Vec<u8>> {
    encode_jpeg(poster, PREVIEW_QUALITY, None)
        .ok()
        .filter(|bytes| bytes.len() <= PREVIEW_MAX_BYTES)
}

pub fn encode_jpeg(image: &RgbImage, quality: u8, icc: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let width =
        u16::try_from(image.width()).map_err(|_| "JPEG width is too large to encode".to_owned())?;
    let height = u16::try_from(image.height())
        .map_err(|_| "JPEG height is too large to encode".to_owned())?;
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, quality.clamp(1, 100));
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    encoder.set_quantization_tables(
        jpeg_encoder::QuantizationTableType::ImageMagick,
        jpeg_encoder::QuantizationTableType::ImageMagick,
    );
    if let Some(icc) = icc {
        encoder
            .add_icc_profile(icc)
            .map_err(|error| error.to_string())?;
    }
    encoder
        .encode(image.as_raw(), width, height, jpeg_encoder::ColorType::Rgb)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Lossless (VP8L) WebP from 8-bit RGB or RGBA, pixel-exact including the
/// colour under transparent pixels. libwebp with the web client's settings
/// (`lossless: 1, method: 3, quality: 75, exact: 1`).
pub fn encode_lossless_webp(
    pixels: &[u8],
    width: u32,
    height: u32,
    color: ExtendedColorType,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let encoder = match color {
        ExtendedColorType::Rgb8 => webpx::Encoder::new_rgb(pixels, width, height),
        ExtendedColorType::Rgba8 => webpx::Encoder::new_rgba(pixels, width, height),
        _ => return Err("lossless WebP takes 8-bit RGB or RGBA".into()),
    };
    with_icc(
        encoder.lossless(true).method(3).quality(75.0).exact(true),
        icc,
    )
    .encode(webpx::Unstoppable)
    .map_err(|error| error.to_string())
}

/// Lossy (VP8) WebP from 8-bit RGB or RGBA at `quality`, otherwise libwebp's
/// defaults (method 4), as browsers encode WebP.
pub fn encode_lossy_webp(
    pixels: &[u8],
    width: u32,
    height: u32,
    alpha: bool,
    quality: u8,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let encoder = if alpha {
        webpx::Encoder::new_rgba(pixels, width, height)
    } else {
        webpx::Encoder::new_rgb(pixels, width, height)
    };
    with_icc(encoder.quality(f32::from(quality.clamp(1, 100))), icc)
        .encode(webpx::Unstoppable)
        .map_err(|error| error.to_string())
}

fn with_icc<'a>(encoder: webpx::Encoder<'a>, icc: Option<&'a [u8]>) -> webpx::Encoder<'a> {
    match icc {
        Some(icc) => encoder.icc_profile(icc),
        None => encoder,
    }
}

// From joswayski/captures `encoding.rs`: JPEG has no alpha, so flatten onto
// white rather than black.
pub fn composite_onto_white(image: &RgbaImage) -> RgbImage {
    let mut output = RgbImage::new(image.width(), image.height());
    for (pixel, destination) in image.pixels().zip(output.pixels_mut()) {
        let alpha = u16::from(pixel[3]);
        let inverse = 255 - alpha;
        *destination = Rgb([
            ((u16::from(pixel[0]) * alpha + 255 * inverse) / 255) as u8,
            ((u16::from(pixel[1]) * alpha + 255 * inverse) / 255) as u8,
            ((u16::from(pixel[2]) * alpha + 255 * inverse) / 255) as u8,
        ]);
    }
    output
}

// Adapted from joswayski/captures `crates/captures-image/src/png.rs`
// `exact_indexed_rgba` (Apache-2.0, same author). Returns the first-seen
// palette and one index per pixel when the image has at most `max_colors`
// distinct RGBA values, so the indexed PNG is pixel-exact.
pub fn exact_indexed_rgba(image: &RgbaImage, max_colors: u16) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    let limit = usize::from(max_colors);
    let mut map = HashMap::new();
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut indices = Vec::with_capacity(image.width() as usize * image.height() as usize);
    for pixel in image.pixels() {
        // Flat screenshot regions repeat colours: reuse the previous index
        // without hashing, while retaining first-seen palette order.
        if let Some(&index) = indices.last()
            && palette[usize::from(index)] == pixel.0
        {
            indices.push(index);
            continue;
        }
        if let Some(&index) = map.get(&pixel.0) {
            indices.push(index);
            continue;
        }
        if palette.len() >= limit {
            return None;
        }
        let index = u8::try_from(palette.len()).ok()?;
        map.insert(pixel.0, index);
        palette.push(pixel.0);
        indices.push(index);
    }
    Some((palette, indices))
}

// Adapted from joswayski/captures `png.rs` `encode_indexed_png` and
// `captures-history` `mark_png_as_srgb` (Apache-2.0, same author), for png 0.18.
pub fn encode_indexed_png(
    width: u32,
    height: u32,
    palette_colors: &[[u8; 4]],
    indices: &[u8],
    icc: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let mut palette = Vec::with_capacity(palette_colors.len().max(1) * 3);
    let mut trns = Vec::with_capacity(palette_colors.len());
    let mut has_transparency = false;
    for color in palette_colors {
        palette.extend_from_slice(&color[..3]);
        trns.push(color[3]);
        has_transparency |= color[3] < 255;
    }
    // The png crate requires a non-empty palette for indexed images.
    if palette.is_empty() {
        palette.extend_from_slice(&[0, 0, 0]);
        trns.push(255);
    }
    let depth = match palette_colors.len() {
        0..=2 => png::BitDepth::One,
        3..=4 => png::BitDepth::Two,
        5..=16 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    };
    let mut bytes = Vec::new();
    {
        let mut info = png::Info::with_size(width, height);
        // The source's own profile when it had one; sRGB otherwise, since
        // untagged PNGs are treated as generic RGB on some colour-managed
        // displays.
        info.icc_profile = icc.map(|icc| std::borrow::Cow::Owned(icc.to_vec()));
        let mut encoder =
            png::Encoder::with_info(&mut bytes, info).map_err(|error| error.to_string())?;
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(depth);
        encoder.set_compression(png::Compression::High);
        // Palette indices are categorical, not intensities: byte-difference
        // filters add noise and inflate the deflate stream.
        encoder.set_filter(png::Filter::NoFilter);
        if icc.is_none() {
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            encoder.set_source_gamma(png::ScaledFloat::from_scaled(45_455));
            encoder.set_source_chromaticities(png::SourceChromaticities::new(
                (0.3127, 0.3290),
                (0.6400, 0.3300),
                (0.3000, 0.6000),
                (0.1500, 0.0600),
            ));
        }
        encoder.set_palette(palette);
        if has_transparency {
            encoder.set_trns(trns);
        }
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        // PNG stores sub-byte samples most-significant first, padding each row
        // independently.
        let packed;
        let data = if depth == png::BitDepth::Eight {
            indices
        } else {
            let bits = depth as usize;
            let per_byte = 8 / bits;
            packed = indices
                .chunks(width as usize)
                .flat_map(|row| {
                    row.chunks(per_byte).map(|chunk| {
                        chunk.iter().enumerate().fold(0, |byte, (offset, index)| {
                            byte | (index << (8 - bits * (offset + 1)))
                        })
                    })
                })
                .collect::<Vec<u8>>();
            packed.as_slice()
        };
        writer
            .write_image_data(data)
            .map_err(|error| error.to_string())?;
    }
    Ok(bytes)
}

/// Dimensions and duration from an MP4/QuickTime header (`mvhd`, `tkhd`).
/// Reads only box headers and the `moov` box; anything unexpected yields
/// `None`s, and the file is uploaded without them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

pub fn probe_mp4<R: Read + Seek>(reader: &mut R) -> VideoInfo {
    let end = reader.seek(SeekFrom::End(0)).unwrap_or(0);
    let mut position = 0;
    while position + 8 <= end {
        let Some((kind, header, size)) = box_header(reader, position, end) else {
            break;
        };
        if &kind == b"moov" {
            let body = size.saturating_sub(header);
            if body > 64 * 1024 * 1024 {
                break;
            }
            let mut moov = vec![0; body as usize];
            if reader.seek(SeekFrom::Start(position + header)).is_err()
                || reader.read_exact(&mut moov).is_err()
            {
                break;
            }
            return parse_moov(&moov);
        }
        position += size;
    }
    VideoInfo::default()
}

pub(crate) fn box_header<R: Read + Seek>(
    reader: &mut R,
    position: u64,
    end: u64,
) -> Option<([u8; 4], u64, u64)> {
    reader.seek(SeekFrom::Start(position)).ok()?;
    let mut head = [0; 8];
    reader.read_exact(&mut head).ok()?;
    let kind = [head[4], head[5], head[6], head[7]];
    let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    let (header, size) = match size {
        0 => (8, end - position),
        1 => {
            let mut large = [0; 8];
            reader.read_exact(&mut large).ok()?;
            (16, u64::from_be_bytes(large))
        }
        size => (8, size),
    };
    (size >= header && position.checked_add(size)? <= end).then_some((kind, header, size))
}

fn children(bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let head = bytes.get(offset..offset + 8)?;
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = [head[4], head[5], head[6], head[7]];
        if size < 8 {
            return None;
        }
        let body = bytes.get(offset + 8..offset.checked_add(size)?)?;
        offset += size;
        Some((kind, body))
    })
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn parse_moov(moov: &[u8]) -> VideoInfo {
    let mut info = VideoInfo::default();
    for (kind, body) in children(moov) {
        match &kind {
            b"mvhd" => {
                let (timescale, duration) = if body.first() == Some(&1) {
                    (be32(body, 20), be64(body, 24))
                } else {
                    (be32(body, 12), be32(body, 16).map(u64::from))
                };
                if let (Some(timescale), Some(duration)) = (timescale, duration)
                    && timescale > 0
                    && duration != u64::from(u32::MAX)
                    && duration != u64::MAX
                {
                    let milliseconds = u128::from(duration) * 1000 / u128::from(timescale);
                    info.duration_ms = u64::try_from(milliseconds)
                        .ok()
                        .filter(|value| *value <= 24 * 60 * 60 * 1000);
                }
            }
            b"trak" if info.width.is_none() => {
                if let Some((_, tkhd)) = children(body).find(|(kind, _)| kind == b"tkhd") {
                    // Version 1 widens creation/modification/duration to 64 bits.
                    let matrix = if tkhd.first() == Some(&1) { 52 } else { 40 };
                    let fixed = |at| be32(tkhd, at).map(|value| value >> 16);
                    if let (Some(a), Some(b), Some(width), Some(height)) = (
                        be32(tkhd, matrix),
                        be32(tkhd, matrix + 4),
                        fixed(matrix + 36),
                        fixed(matrix + 40),
                    ) && (1..=32_768).contains(&width)
                        && (1..=32_768).contains(&height)
                    {
                        // A 90/270 degree rotation matrix swaps the display axes.
                        let rotated = a == 0 && b != 0;
                        info.width = Some(if rotated { height } else { width });
                        info.height = Some(if rotated { width } else { height });
                    }
                }
            }
            _ => {}
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn content_types_follow_extensions_and_signatures() {
        assert_eq!(
            content_type_for("a.PNG", b"\x89PNG\r\n\x1a\nrest"),
            "image/png"
        );
        // A still's real signature wins over its extension.
        assert_eq!(
            content_type_for("photo.png", b"\xff\xd8\xff\xe0"),
            "image/jpeg"
        );
        // An inline type whose bytes do not match becomes a download.
        assert_eq!(
            content_type_for("clip.mp4", b"<html>"),
            "application/octet-stream"
        );
        assert_eq!(
            content_type_for("clip.mp4", b"\0\0\0\x18ftypisom"),
            "video/mp4"
        );
        assert_eq!(
            content_type_for("take.MOV", b"\0\0\0\x14ftypqt  "),
            "video/quicktime"
        );
        assert_eq!(content_type_for("notes.pdf", b"%PDF"), "application/pdf");
        assert_eq!(
            content_type_for("IMG_1.HEIC", b"\0\0\0\x18ftypheic"),
            "image/heic"
        );
        assert_eq!(content_type_for("scan.tiff", b"II*\0"), "image/tiff");
        assert_eq!(
            content_type_for("clip.mkv", b"\x1a\x45\xdf\xa3"),
            "video/x-matroska"
        );
        assert_eq!(
            content_type_for("README", b"text"),
            "application/octet-stream"
        );
        assert_eq!(content_type_for("vector.svg", b"<svg"), "image/svg+xml");
        assert_eq!(attachment_kind("image/svg+xml"), AttachmentKind::File);
        assert_eq!(attachment_kind("image/bmp"), AttachmentKind::File);
        assert_eq!(attachment_kind("audio/x-m4a"), AttachmentKind::Audio);
    }

    fn webp_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (kind, data) in chunks {
            body.extend_from_slice(*kind);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            if data.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend(body);
        file
    }

    #[test]
    fn sources_are_classified_by_format_and_bitstream() {
        let png = png_bytes(&RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255])));
        assert_eq!(classify("image/png", &png), StillClass::Lossless);
        // An APNG keeps its animation: acTL comes before IDAT. The signature
        // and IHDR chunk take the first 33 bytes.
        let mut apng = png[..33].to_vec();
        apng.extend_from_slice(&8_u32.to_be_bytes());
        apng.extend_from_slice(b"acTL");
        apng.extend_from_slice(&[0; 12]);
        apng.extend_from_slice(&png[33..]);
        assert_eq!(classify("image/png", &apng), StillClass::Unchanged);
        assert_eq!(classify("image/bmp", b"BM"), StillClass::Lossless);
        assert_eq!(classify("image/tiff", b"II*\0"), StillClass::Lossless);
        assert_eq!(classify("image/jpeg", b"\xff\xd8\xff"), StillClass::Photo);
        assert_eq!(
            classify("image/webp", &webp_chunks(&[(b"VP8L", &[0x2f, 0, 0])])),
            StillClass::Lossless
        );
        assert_eq!(
            classify("image/webp", &webp_chunks(&[(b"VP8 ", &[0; 4])])),
            StillClass::Photo
        );
        // Extended files: the image chunk decides, after ICCP/ALPH.
        let mut vp8x = [0_u8; 10];
        assert_eq!(
            classify(
                "image/webp",
                &webp_chunks(&[(b"VP8X", &vp8x), (b"ICCP", &[1, 2, 3]), (b"VP8L", &[0x2f])])
            ),
            StillClass::Lossless
        );
        assert_eq!(
            classify(
                "image/webp",
                &webp_chunks(&[(b"VP8X", &vp8x), (b"ALPH", &[0]), (b"VP8 ", &[0])])
            ),
            StillClass::Photo
        );
        vp8x[0] = 0x02;
        assert_eq!(
            classify(
                "image/webp",
                &webp_chunks(&[(b"VP8X", &vp8x), (b"ANIM", &[0; 6])])
            ),
            StillClass::Unchanged
        );
        for unchanged in ["image/gif", "image/svg+xml", "image/avif"] {
            assert_eq!(classify(unchanged, b""), StillClass::Unchanged);
        }
        assert_eq!(classify("image/heic", b""), StillClass::Heic);
    }

    #[test]
    fn heif_stills_are_told_apart_by_their_brands() {
        let ftyp = |major: &[u8], compatible: &[&[u8]]| {
            let mut bytes = ((16 + 4 * compatible.len()) as u32).to_be_bytes().to_vec();
            bytes.extend(b"ftyp");
            bytes.extend(major);
            bytes.extend([0; 4]);
            compatible.iter().for_each(|brand| bytes.extend(*brand));
            // The next box must not be read as a brand.
            bytes.extend(b"\0\0\0\x08avif");
            bytes
        };
        assert_eq!(
            heif_still(&ftyp(b"heic", &[b"mif1", b"heic"])),
            Some("image/heic")
        );
        assert_eq!(
            heif_still(&ftyp(b"mif1", &[b"mif1", b"heic"])),
            Some("image/heic")
        );
        assert_eq!(
            heif_still(&ftyp(b"mif1", &[b"mif1", b"avif"])),
            Some("image/avif")
        );
        assert_eq!(heif_still(&ftyp(b"avif", &[b"mif1"])), Some("image/avif"));
        // Sequences (animated AVIF, HEIC bursts) and videos are not stills.
        for major in [b"avis", b"msf1", b"hevc", b"isom", b"qt  "] {
            assert_eq!(heif_still(&ftyp(major, &[b"mif1"])), None);
        }
        assert_eq!(heif_still(b"\xff\xd8\xff\xe0"), None);
    }

    #[test]
    fn compression_decisions_follow_the_shared_rules() {
        // Photos: kept only when at least 10% smaller.
        assert!(keep_photo(1000, 899));
        assert!(!keep_photo(1000, 900));
        // Lossless: any saving, or always when the original cannot show inline.
        assert!(keep_lossless("image/png", 1000, 999));
        assert!(!keep_lossless("image/png", 1000, 1000));
        assert!(keep_lossless("image/bmp", 1000, 2000));
        assert_eq!(renamed("shot.final.PNG", "image/webp"), "shot.final.webp");
        assert_eq!(renamed("diagram", "image/png"), "diagram.png");
        assert_eq!(renamed(".hidden", "image/jpeg"), ".hidden.jpg");
        assert_eq!(renamed("IMG_1.JPG", "image/avif"), "IMG_1.avif");
        assert_eq!(renamed("clip.mov", "video/mp4"), "clip.mp4");
        assert_eq!(renamed("clip.mov", "video/quicktime"), "clip.mov");
        assert_eq!(fit_within(8000, 4000, 4096), (4096, 2048));
        assert_eq!(fit_within(300, 200, 640), (300, 200));
        assert_eq!(fit_within(300, 200, 0), (300, 200));
        assert_eq!(fit_within(1, 10_000, 640), (1, 640));
        let defaults = Compression::default();
        let lossless = StillClass::Lossless;
        assert_eq!(
            still_encoding(lossless, &defaults, true),
            StillEncoding::Palette
        );
        // Many colours never means lossy for a lossless source.
        assert_eq!(
            still_encoding(lossless, &defaults, false),
            StillEncoding::LosslessWebp
        );
        // Older servers send no imageFormat: WebP photos.
        assert_eq!(
            still_encoding(StillClass::Photo, &defaults, true),
            StillEncoding::LossyWebp
        );
        let avif = Compression {
            image_format: "avif".into(),
            ..Compression::default()
        };
        assert_eq!(
            still_encoding(StillClass::Photo, &avif, false),
            StillEncoding::Avif
        );
        // AVIF never applies to screenshots and graphics.
        assert_eq!(
            still_encoding(lossless, &avif, false),
            StillEncoding::LosslessWebp
        );
        // Only the exact value selects AVIF.
        for other in ["AVIF", "webp", "heic", ""] {
            let settings = Compression {
                image_format: other.into(),
                ..Compression::default()
            };
            assert_eq!(
                still_encoding(StillClass::Photo, &settings, false),
                StillEncoding::LossyWebp,
                "{other:?}"
            );
        }
        // Quality 100 turns lossy re-encoding off in either format.
        let avif_off = Compression {
            image_quality: 100,
            ..avif.clone()
        };
        assert_eq!(
            still_encoding(StillClass::Photo, &avif_off, false),
            StillEncoding::None
        );
        assert_eq!(
            still_encoding(StillClass::Unchanged, &defaults, true),
            StillEncoding::None
        );
        let lossy_off = Compression {
            image_quality: 100,
            ..Compression::default()
        };
        assert_eq!(
            still_encoding(StillClass::Photo, &lossy_off, false),
            StillEncoding::None
        );
        // HEIC converts even then: most clients cannot show the original.
        assert_eq!(
            still_encoding(StillClass::Heic, &lossy_off, false),
            StillEncoding::LossyWebp
        );
        assert_eq!(
            still_encoding(
                StillClass::Heic,
                &Compression {
                    image_format: "avif".into(),
                    ..lossy_off.clone()
                },
                false
            ),
            StillEncoding::Avif
        );
        assert_eq!(
            still_encoding(lossless, &lossy_off, false),
            StillEncoding::LosslessWebp
        );
        let no_palette = Compression {
            palette_colors: 0,
            ..Compression::default()
        };
        assert_eq!(
            still_encoding(lossless, &no_palette, true),
            StillEncoding::LosslessWebp
        );
    }

    #[test]
    fn usage_compression_settings_decode_with_defaults() {
        let parsed: Compression = serde_json::from_str(
            r#"{"imageQuality":80,"imageMaxEdge":2048,"paletteColors":64,"previewEdge":320,"futureSetting":1}"#,
        )
        .unwrap();
        assert_eq!(parsed.image_quality, 80);
        assert_eq!(parsed.image_max_edge, 2048);
        assert_eq!(parsed.palette_colors, 64);
        assert_eq!(parsed.preview_edge, 320);
        assert_eq!(parsed.video_max_height, 1440);
        // Missing photo-format fields keep older servers on WebP.
        assert_eq!(parsed.image_format, "webp");
        assert_eq!(parsed.avif_quality, 85);
        let empty: Compression = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Compression::default());
        let avif: Compression =
            serde_json::from_str(r#"{"imageFormat":"avif","avifQuality":70}"#).unwrap();
        assert_eq!(avif.image_format, "avif");
        assert_eq!(avif.avif_quality, 70);
        assert_eq!(avif.image_quality, 92);
    }

    fn png_bytes(image: &RgbaImage) -> Vec<u8> {
        encoded(
            &DynamicImage::ImageRgba8(image.clone()),
            image::ImageFormat::Png,
        )
    }

    fn encoded(image: &DynamicImage, format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    fn lossless_webp(image: &RgbaImage) -> Vec<u8> {
        encode_lossless_webp(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgba8,
            None,
        )
        .unwrap()
    }

    /// A screenshot-like still with thousands of colours (anti-aliased text
    /// edges as smooth ramps) between flat UI bands.
    fn many_colour_screenshot(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            if (y / 24) % 3 == 0 {
                Rgba([243, 244, 245, 255])
            } else {
                Rgba([
                    (x * 3 % 256) as u8,
                    ((x + y) % 256) as u8,
                    (y * 5 % 256) as u8,
                    255,
                ])
            }
        })
    }

    #[test]
    fn few_colour_screenshots_keep_the_smaller_exact_encoding() {
        // A UI-like still: flat regions, translucent and transparent pixels,
        // and few colours, with rows whose width does not fill a byte.
        let colors = [
            [12, 13, 15, 255],
            [182, 77, 50, 255],
            [243, 244, 245, 255],
            [99, 122, 67, 128],
            [0, 0, 0, 0],
        ];
        let image = RgbaImage::from_fn(333, 211, |x, y| {
            Rgba(colors[((x / 17 + y / 13) as usize + (x * y) as usize % 3) % colors.len()])
        });
        let original = png_bytes(&image);
        let prepared = prepare_image(
            "screen.png",
            original.clone(),
            "image/png",
            &Compression::default(),
        );
        // Both lossless encodings are tried; the smaller wins (the palette
        // PNG on a tie).
        let (palette, indices) = exact_indexed_rgba(&image, 256).unwrap();
        let indexed = encode_indexed_png(333, 211, &palette, &indices, None).unwrap();
        let webp = lossless_webp(&image);
        let (expected_type, expected_name) = if indexed.len() <= webp.len() {
            ("image/png", "screen.png")
        } else {
            ("image/webp", "screen.webp")
        };
        assert_eq!(prepared.content_type, expected_type);
        assert_eq!(prepared.name, expected_name);
        assert_eq!(prepared.bytes.len(), indexed.len().min(webp.len()));
        assert!(prepared.bytes.len() < original.len());
        let decoded = image::load_from_memory(&prepared.bytes).unwrap().to_rgba8();
        assert_eq!(decoded, image, "lossless output must be pixel-exact");
        // The indexed PNG itself is exact too.
        let reader = png::Decoder::new(Cursor::new(&indexed))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().color_type, png::ColorType::Indexed);
        assert_eq!(image::load_from_memory(&indexed).unwrap().to_rgba8(), image);
        assert_eq!((prepared.width, prepared.height), (Some(333), Some(211)));
        assert!(prepared.preview.is_none(), "small stills need no preview");
    }

    #[test]
    fn many_colour_screenshots_stay_lossless_and_full_size() {
        // Larger than the maximum edge: lossless stills are never scaled.
        let image = many_colour_screenshot(1400, 700);
        let original = encoded(
            &DynamicImage::ImageRgba8(image.clone()),
            image::ImageFormat::Bmp,
        );
        let settings = Compression {
            image_max_edge: 1000,
            ..Compression::default()
        };
        let prepared = prepare_image("shot.bmp", original.clone(), "image/bmp", &settings);
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "shot.webp");
        assert_eq!(
            webp_bitstream(&prepared.bytes),
            Some(WebpBitstream::Lossless)
        );
        assert!(prepared.bytes.len() < original.len());
        let decoded = image::load_from_memory(&prepared.bytes).unwrap().to_rgba8();
        assert_eq!(decoded, image, "lossless WebP must be pixel-exact");
        assert_eq!((prepared.width, prepared.height), (Some(1400), Some(700)));
        let preview = image::load_from_memory(prepared.preview.as_ref().unwrap()).unwrap();
        assert_eq!((preview.width(), preview.height()), (640, 320));
        // A PNG with more colours than the palette never becomes JPEG either:
        // lossless WebP when smaller, else the original PNG unchanged.
        let png = png_bytes(&image);
        let prepared = prepare_image("shot.png", png.clone(), "image/png", &settings);
        match prepared.content_type.as_str() {
            "image/webp" => assert!(prepared.bytes.len() < png.len()),
            "image/png" => assert_eq!(prepared.bytes, png),
            other => panic!("lossless source became {other}"),
        }
        let decoded = image::load_from_memory(&prepared.bytes).unwrap().to_rgba8();
        assert_eq!(decoded, image);
    }

    #[test]
    fn lossless_webp_sources_round_trip_exactly() {
        let image = many_colour_screenshot(300, 200);
        let source = lossless_webp(&image);
        assert_eq!(classify("image/webp", &source), StillClass::Lossless);
        let prepared = prepare_image(
            "shot.webp",
            source.clone(),
            "image/webp",
            &Compression::default(),
        );
        // Re-encoded only when smaller, and always exactly.
        assert_eq!(prepared.content_type, "image/webp");
        assert!(prepared.bytes.len() <= source.len());
        assert_eq!((prepared.width, prepared.height), (Some(300), Some(200)));
        assert_eq!(
            image::load_from_memory(&prepared.bytes).unwrap().to_rgba8(),
            image
        );
        // Few colours: an exact indexed PNG when that is smaller.
        let flat = RgbaImage::from_fn(300, 200, |x, _| {
            Rgba(if x < 150 {
                [9, 9, 9, 255]
            } else {
                [200, 1, 2, 90]
            })
        });
        let source = lossless_webp(&flat);
        let prepared = prepare_image(
            "flat.webp",
            source.clone(),
            "image/webp",
            &Compression::default(),
        );
        match prepared.content_type.as_str() {
            "image/png" => assert!(prepared.bytes.len() < source.len()),
            "image/webp" => assert_eq!(prepared.bytes, source),
            other => panic!("lossless source became {other}"),
        }
        assert_eq!(
            image::load_from_memory(&prepared.bytes).unwrap().to_rgba8(),
            flat
        );
    }

    #[test]
    fn deep_colour_stills_upload_unchanged() {
        let image = image::ImageBuffer::<Rgba<u16>, _>::from_fn(64, 64, |x, y| {
            Rgba([(x * 1000) as u16, (y * 1000) as u16, 7, 65_535])
        });
        let original = encoded(&DynamicImage::ImageRgba16(image), image::ImageFormat::Png);
        let prepared = prepare_image(
            "hdr.png",
            original.clone(),
            "image/png",
            &Compression::default(),
        );
        assert_eq!(prepared.bytes, original);
        assert_eq!(prepared.content_type, "image/png");
    }

    fn photo(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            Rgb([
                (x * 7 % 251) as u8,
                (y * 11 % 241) as u8,
                ((x ^ y) % 239) as u8,
            ])
        }))
    }

    fn jpeg(image: &DynamicImage, quality: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode_image(image)
            .unwrap();
        bytes
    }

    #[test]
    fn photos_become_smaller_lossy_webps_scaled_with_previews() {
        let original = jpeg(&photo(1600, 900), 100);
        let settings = Compression {
            image_max_edge: 1200,
            image_quality: 70,
            ..Compression::default()
        };
        let prepared = prepare_image("photo.jpeg", original.clone(), "image/jpeg", &settings);
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "photo.webp");
        assert_eq!(webp_bitstream(&prepared.bytes), Some(WebpBitstream::Lossy));
        assert_eq!((prepared.width, prepared.height), (Some(1200), Some(675)));
        assert!(prepared.bytes.len() < original.len() * 9 / 10);
        let decoded = image::load_from_memory(&prepared.bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1200, 675));
        let preview = image::load_from_memory(prepared.preview.as_ref().unwrap()).unwrap();
        assert_eq!((preview.width(), preview.height()), (640, 360));
        assert!(prepared.preview.unwrap().len() <= PREVIEW_MAX_BYTES);
        assert_eq!(prepared.thumbnail.unwrap().dimensions(), (720, 405));
    }

    /// Deterministic noise: no encoder at a high quality can shrink it much.
    fn noise(width: u32, height: u32) -> DynamicImage {
        let mut state = 0x2545_f491_u32;
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |_, _| {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            };
            Rgb([next(), next(), next()])
        }))
    }

    #[test]
    fn photos_that_do_not_shrink_by_ten_percent_upload_unchanged() {
        // Already well below the server quality: re-encoding saves < 10%.
        let original = jpeg(&noise(800, 600), 40);
        let prepared = prepare_image(
            "photo.jpg",
            original.clone(),
            "image/jpeg",
            &Compression::default(),
        );
        assert_eq!(prepared.bytes, original);
        assert_eq!(prepared.content_type, "image/jpeg");
        assert_eq!((prepared.width, prepared.height), (Some(800), Some(600)));
        // Quality 100 disables lossy re-encoding entirely.
        let large = jpeg(&photo(800, 600), 100);
        let off = Compression {
            image_quality: 100,
            ..Compression::default()
        };
        assert_eq!(
            prepare_image("photo.jpg", large.clone(), "image/jpeg", &off).bytes,
            large
        );
        // A kept original still loses its EXIF block, but stays upright.
        let rotated = with_orientation(&large, 6);
        let kept = prepare_image("photo.jpg", rotated.clone(), "image/jpeg", &off);
        assert_eq!((kept.width, kept.height), (Some(600), Some(800)));
        let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(&kept.bytes)).unwrap();
        assert_eq!(decoder.orientation().unwrap(), Orientation::Rotate90);
    }

    /// A JPEG with an EXIF APP1 segment carrying only an orientation tag.
    fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01".to_vec();
        tiff.extend_from_slice(&0x0112_u16.to_be_bytes());
        tiff.extend_from_slice(&3_u16.to_be_bytes());
        tiff.extend_from_slice(&1_u32.to_be_bytes());
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn photo_orientation_is_applied_and_exif_dropped() {
        let rotated = with_orientation(&jpeg(&photo(400, 200), 100), 6);
        let prepared = prepare_image(
            "portrait.jpg",
            rotated,
            "image/jpeg",
            &Compression {
                image_quality: 70,
                ..Compression::default()
            },
        );
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!((prepared.width, prepared.height), (Some(200), Some(400)));
        let decoded = image::load_from_memory(&prepared.bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (200, 400));
        assert!(
            !prepared
                .bytes
                .windows(6)
                .any(|window| window == b"Exif\0\0"),
            "re-encoding drops EXIF"
        );
    }

    /// An RGB ICC profile whose only tag is an ICC v2 `desc` with this text.
    fn described_profile(description: &str) -> Vec<u8> {
        let mut tag = b"desc\0\0\0\0".to_vec();
        tag.extend_from_slice(&(description.len() as u32 + 1).to_be_bytes());
        tag.extend_from_slice(description.as_bytes());
        tag.push(0);
        let mut icc = vec![0_u8; 128];
        icc[16..20].copy_from_slice(b"RGB ");
        icc.extend_from_slice(&1_u32.to_be_bytes());
        icc.extend_from_slice(b"desc");
        icc.extend_from_slice(&144_u32.to_be_bytes());
        icc.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        icc.extend(tag);
        icc
    }

    #[test]
    fn photos_become_avif_when_the_server_asks() {
        let avif = Compression {
            image_format: "avif".into(),
            image_max_edge: 300,
            ..Compression::default()
        };
        let rotated = with_orientation(&jpeg(&photo(400, 200), 100), 6);
        let prepared = prepare_image("IMG_1.JPG", rotated, "image/jpeg", &avif);
        assert_eq!(prepared.content_type, "image/avif");
        assert_eq!(prepared.name, "IMG_1.avif");
        assert!(sniff("image/avif", &prepared.bytes));
        // Upright, scaled to the maximum edge, without EXIF.
        assert_eq!((prepared.width, prepared.height), (Some(150), Some(300)));
        assert!(!prepared.bytes.windows(4).any(|window| window == b"Exif"));
        // Previews stay displayable everywhere.
        assert!(prepared.preview.is_none(), "small photos need no preview");
        assert_eq!(prepared.thumbnail.unwrap().dimensions(), (150, 300));

        // An sRGB profile is signalled without the profile; another profile
        // cannot be, so that photo keeps WebP, which embeds it.
        let srgb = described_profile("sRGB IEC61966-2.1");
        let tagged = encode_jpeg(&photo(300, 200).to_rgb8(), 100, Some(&srgb)).unwrap();
        let prepared = prepare_image("srgb.jpg", tagged, "image/jpeg", &avif);
        assert_eq!(prepared.content_type, "image/avif");
        let wide = described_profile("Adobe RGB (1998)");
        let tagged = encode_jpeg(&photo(300, 200).to_rgb8(), 100, Some(&wide)).unwrap();
        let prepared = prepare_image("wide.jpg", tagged, "image/jpeg", &avif);
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "wide.webp");
        let mut decoder =
            image::codecs::webp::WebPDecoder::new(Cursor::new(&prepared.bytes)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap(), Some(wide));

        // AVIF here has no alpha: a translucent photo falls back to WebP,
        // which keeps it.
        let translucent = RgbaImage::from_fn(300, 200, |x, y| {
            Rgba([(x * 7 % 251) as u8, (y * 11 % 241) as u8, 40, 128])
        });
        let source = encode_lossy_webp(translucent.as_raw(), 300, 200, true, 100, None).unwrap();
        assert_eq!(classify("image/webp", &source), StillClass::Photo);
        let prepared = prepare_image(
            "glass.webp",
            source,
            "image/webp",
            &Compression {
                image_quality: 60,
                ..avif.clone()
            },
        );
        assert_eq!(prepared.content_type, "image/webp");
        let decoded = image::load_from_memory(&prepared.bytes).unwrap().to_rgba8();
        assert!(decoded.pixels().all(|pixel| pixel[3] < 255));

        // Quality 100 keeps the original in either format.
        let original = jpeg(&photo(300, 200), 100);
        let off = Compression {
            image_quality: 100,
            ..avif
        };
        let prepared = prepare_image("photo.jpg", original.clone(), "image/jpeg", &off);
        assert_eq!(prepared.content_type, "image/jpeg");
        assert_eq!(prepared.bytes, original);
    }

    #[test]
    #[ignore = "needs CAPER_FFMPEG with HEIC tile grids (the bundled release binary)"]
    fn iphone_heic_photos_convert_upright_for_upload() {
        // A 500x400 grid of 256 tiles turned a quarter anticlockwise, tagged
        // Display P3, as iPhones save photos (joswayski/ffmpeg-desktop
        // `test/heic_grid.py`).
        let heic = include_bytes!("../tests/fixtures/iphone-grid.heic").to_vec();
        // Quality 100 keeps other photos as they are; HEIC converts anyway.
        let settings = Compression {
            image_quality: 100,
            ..Compression::default()
        };
        let prepared = prepare_image("IMG_0001.HEIC", heic.clone(), "image/heic", &settings);
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "IMG_0001.webp");
        assert_eq!((prepared.width, prepared.height), (Some(400), Some(500)));
        assert!(prepared.thumbnail.is_some());
        let decoded = image::load_from_memory(&prepared.bytes).unwrap().to_rgb8();
        // Upright, as libheif shows it: green, white / red, blue.
        for ((x, y), expected) in [
            ((50, 50), [0, 1, 0]),
            ((350, 50), [1, 1, 1]),
            ((50, 450), [1, 0, 0]),
            ((350, 450), [0, 0, 1]),
        ] {
            let pixel = decoded.get_pixel(x, y).0;
            assert!(
                pixel
                    .iter()
                    .zip(expected)
                    .all(|(value, high)| (*value > 150) == (high == 1)),
                "({x}, {y}): {pixel:?}"
            );
        }
        let avif = Compression {
            image_format: "avif".into(),
            ..settings
        };
        assert_eq!(
            prepare_image("IMG_0001.HEIC", heic, "image/heic", &avif).content_type,
            "image/avif"
        );
    }

    #[test]
    fn gif_heic_avif_and_undecodable_stills_upload_unchanged() {
        let garbage = b"not an image".to_vec();
        for (name, content_type) in [("x.heic", "image/heic"), ("x.avif", "image/avif")] {
            let prepared =
                prepare_image(name, garbage.clone(), content_type, &Compression::default());
            assert_eq!(prepared.bytes, garbage);
            assert_eq!(prepared.width, None);
            assert!(prepared.thumbnail.is_none());
        }
        // GIFs are never re-encoded but still get dimensions and a preview.
        let gif = encoded(&photo(900, 300), image::ImageFormat::Gif);
        let prepared = prepare_image(
            "anim.gif",
            gif.clone(),
            "image/gif",
            &Compression::default(),
        );
        assert_eq!(prepared.bytes, gif);
        assert_eq!((prepared.width, prepared.height), (Some(900), Some(300)));
        assert!(prepared.preview.is_some());
    }

    #[test]
    fn indexed_png_packing_round_trips_every_bit_depth() {
        for colors in [1_usize, 2, 3, 4, 5, 16, 17, 256] {
            let palette: Vec<[u8; 4]> = (0..colors)
                .map(|index| {
                    let value = index as u8;
                    [
                        value,
                        255 - value,
                        value / 2,
                        if index % 2 == 0 { 255 } else { value },
                    ]
                })
                .collect();
            for width in [1_u32, 3, 7, 8, 9, 17] {
                let height = 5;
                let indices: Vec<u8> = (0..width * height)
                    .map(|index| (index as usize % colors) as u8)
                    .collect();
                let bytes = encode_indexed_png(width, height, &palette, &indices, None).unwrap();
                let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
                let expected: Vec<u8> = indices
                    .iter()
                    .flat_map(|&index| palette[usize::from(index)])
                    .collect();
                assert_eq!(
                    decoded.as_raw(),
                    &expected,
                    "{colors} colours, width {width}"
                );
            }
        }
    }

    #[test]
    fn colour_profiles_are_carried_into_re_encodings() {
        let mut icc = vec![0_u8; 132];
        icc[16..20].copy_from_slice(b"RGB ");
        let png = encode_indexed_png(2, 1, &[[1, 2, 3, 255]], &[0, 0], Some(&icc)).unwrap();
        let mut decoder = image::codecs::png::PngDecoder::new(Cursor::new(&png)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap(), Some(icc.clone()));
        let webp =
            encode_lossless_webp(&[1, 2, 3], 1, 1, ExtendedColorType::Rgb8, Some(&icc)).unwrap();
        let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(&webp)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap(), Some(icc.clone()));
        assert!(rgb_profile(None));
        assert!(rgb_profile(Some(&icc)));
        icc[16..20].copy_from_slice(b"CMYK");
        assert!(!rgb_profile(Some(&icc)));
    }

    #[test]
    fn exact_palette_respects_the_colour_limit() {
        let image = RgbaImage::from_fn(6, 2, |x, y| Rgba([(x + y * 6) as u8 % 3, 0, 0, 255]));
        assert!(exact_indexed_rgba(&image, 2).is_none());
        let (palette, indices) = exact_indexed_rgba(&image, 3).unwrap();
        assert_eq!(palette.len(), 3);
        assert_eq!(indices.len(), 12);
    }

    #[test]
    fn edited_stills_are_always_re_encoded_by_their_source_class() {
        use crate::attachment_edit::{Crop, Edit, Mark};
        let crop = Edit {
            crop: Crop {
                x: 0.5,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            },
            ..Edit::default()
        };
        // An EXIF-rotated photo is edited upright and keeps no EXIF. Noise
        // never shrinks by 10%, but an edit has no original to fall back to.
        let original = with_orientation(&jpeg(&noise(400, 200), 40), 6);
        let prepared = prepare_edited_image(
            "IMG_1.JPG",
            &original,
            "image/jpeg",
            &Compression::default(),
            &crop,
        )
        .unwrap();
        assert_eq!(prepared.content_type, "image/webp");
        assert_eq!(prepared.name, "IMG_1.webp");
        assert_eq!((prepared.width, prepared.height), (Some(100), Some(400)));
        assert!(!prepared.bytes.windows(4).any(|window| window == b"Exif"));
        assert_eq!(
            prepared.thumbnail.as_ref().unwrap().dimensions(),
            (100, 400)
        );
        // Photos scale to the edge limit; lossless sources keep every pixel.
        let scaled = prepare_edited_image(
            "photo.jpg",
            &jpeg(&photo(1600, 900), 90),
            "image/jpeg",
            &Compression {
                image_max_edge: 400,
                ..Compression::default()
            },
            &crop.rotate_left(),
        )
        .unwrap();
        assert_eq!((scaled.width, scaled.height), (Some(400), Some(356)));
        let screenshot = RgbaImage::from_fn(300, 200, |x, _| {
            if x < 150 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let marked = Edit {
            marks: vec![Mark::Stroke {
                color: [255, 255, 255],
                width: 0.1,
                points: vec![0.75, 0.5],
            }],
            ..crop.clone()
        };
        let lossless = prepare_edited_image(
            "shot.png",
            &png_bytes(&screenshot),
            "image/png",
            &Compression {
                image_max_edge: 100,
                ..Compression::default()
            },
            &marked,
        )
        .unwrap();
        assert!(matches!(
            lossless.content_type.as_str(),
            "image/png" | "image/webp"
        ));
        let decoded = image::load_from_memory(&lossless.bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (150, 200));
        assert_eq!(decoded.get_pixel(5, 5).0, [0, 0, 255, 255]);
        assert_eq!(decoded.get_pixel(75, 100).0, [255, 255, 255, 255]);
        // Quality 100 turns lossy encoding off: an edited photo becomes PNG.
        let png = prepare_edited_image(
            "photo.jpeg",
            &jpeg(&photo(64, 32), 90),
            "image/jpeg",
            &Compression {
                image_quality: 100,
                ..Compression::default()
            },
            &crop,
        )
        .unwrap();
        assert_eq!(
            (png.content_type.as_str(), png.name.as_str()),
            ("image/png", "photo.png")
        );
        // Animations and undecodable files cannot be edited: nothing uploads.
        let gif = encoded(&photo(8, 8), image::ImageFormat::Gif);
        assert_eq!(
            prepare_edited_image(
                "party.gif",
                &gif,
                "image/gif",
                &Compression::default(),
                &crop
            )
            .err()
            .as_deref(),
            Some(crate::attachment_edit::FAILED)
        );
        assert!(
            prepare_edited_image(
                "broken.jpg",
                b"\xff\xd8\xffjunk",
                "image/jpeg",
                &Compression::default(),
                &crop
            )
            .is_err()
        );
    }

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn mp4_headers_give_dimensions_duration_and_rotation() {
        let mut mvhd = vec![0; 100];
        mvhd[12..16].copy_from_slice(&600_u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&3_000_u32.to_be_bytes());
        let tkhd = |rotated: bool| {
            let mut tkhd = vec![0; 84];
            let (a, b): (u32, u32) = if rotated {
                (0, 0x0001_0000)
            } else {
                (0x0001_0000, 0)
            };
            tkhd[40..44].copy_from_slice(&a.to_be_bytes());
            tkhd[44..48].copy_from_slice(&b.to_be_bytes());
            tkhd[76..80].copy_from_slice(&(1920_u32 << 16).to_be_bytes());
            tkhd[80..84].copy_from_slice(&(1080_u32 << 16).to_be_bytes());
            tkhd
        };
        for rotated in [false, true] {
            let mut file = mp4_box(b"ftyp", b"isom\0\0\0\0");
            file.extend(mp4_box(b"mdat", &[0; 32]));
            let mut moov = mp4_box(b"mvhd", &mvhd);
            moov.extend(mp4_box(b"trak", &mp4_box(b"tkhd", &tkhd(rotated))));
            file.extend(mp4_box(b"moov", &moov));
            let info = probe_mp4(&mut Cursor::new(file));
            assert_eq!(info.duration_ms, Some(5_000));
            assert_eq!(
                (info.width, info.height),
                if rotated {
                    (Some(1080), Some(1920))
                } else {
                    (Some(1920), Some(1080))
                }
            );
        }
        assert_eq!(
            probe_mp4(&mut Cursor::new(b"\0\0\0\x08junk".to_vec())),
            VideoInfo::default()
        );
        assert_eq!(
            probe_mp4(&mut Cursor::new(Vec::new())),
            VideoInfo::default()
        );
    }
}
