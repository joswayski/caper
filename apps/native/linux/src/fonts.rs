//! Caper's bundled fonts (Figtree, Nunito and Paper Mono) for Pango, through
//! fontconfig.
//!
//! GTK 4.8's Pango (1.50) cannot add a font file to its font map, and this
//! crate forbids the unsafe fontconfig calls that could. Instead the bundled
//! fonts are written to the cache directory with a fontconfig file that
//! includes the system configuration plus that directory, and the process
//! re-executes itself once with `FONTCONFIG_FILE` pointing at it, before GTK
//! or any thread starts. The same re-exec caps glibc's malloc arenas
//! (`ARENAS`), which is also read only at startup.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

const FONTS: [(&str, &[u8]); 9] = [
    (
        "Figtree-Regular.ttf",
        include_bytes!("../../../../shared/fonts/Figtree-Regular.ttf"),
    ),
    (
        "Figtree-Medium.ttf",
        include_bytes!("../../../../shared/fonts/Figtree-Medium.ttf"),
    ),
    (
        "Figtree-Bold.ttf",
        include_bytes!("../../../../shared/fonts/Figtree-Bold.ttf"),
    ),
    (
        "Figtree-Black.ttf",
        include_bytes!("../../../../shared/fonts/Figtree-Black.ttf"),
    ),
    (
        "Nunito-Bold.ttf",
        include_bytes!("../../../../shared/fonts/Nunito-Bold.ttf"),
    ),
    (
        "Nunito-ExtraBold.ttf",
        include_bytes!("../../../../shared/fonts/Nunito-ExtraBold.ttf"),
    ),
    (
        "PaperMono-Regular.ttf",
        include_bytes!("../../../../shared/fonts/PaperMono-Regular.ttf"),
    ),
    (
        "PaperMono-Medium.ttf",
        include_bytes!("../../../../shared/fonts/PaperMono-Medium.ttf"),
    ),
    (
        "PaperMono-Bold.ttf",
        include_bytes!("../../../../shared/fonts/PaperMono-Bold.ttf"),
    ),
];

/// Set on the re-executed process.
const PREPARED: &str = "CAPER_LINUX_FONTS";

/// glibc gives every thread that allocates an arena of its own, and an arena
/// keeps the memory its busiest moment needed. Pictures and media decode on
/// short-lived threads, whose arenas held tens of megabytes of freed decode
/// buffers. With two arenas, the main loop's and one the other threads
/// share, the next decode reuses them. glibc reads this as the process
/// starts, so it rides on the re-exec; a value already set stays.
const ARENAS: (&str, &str) = ("MALLOC_ARENA_MAX", "2");

/// Returns only when the fonts are configured, or when they cannot be (the
/// client then falls back to the system's fonts).
pub fn prepare() {
    if std::env::var_os(PREPARED).is_some() {
        return;
    }
    let Some(directory) = directory() else {
        return;
    };
    let configuration = match install(&directory) {
        Ok(configuration) => configuration,
        Err(error) => {
            eprintln!("Bundled fonts are unavailable: {error}");
            return;
        }
    };
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let mut command = std::process::Command::new(program);
    command
        .args(std::env::args_os().skip(1))
        .env(PREPARED, "1")
        .env("FONTCONFIG_FILE", configuration);
    if std::env::var_os(ARENAS.0).is_none() {
        command.env(ARENAS.0, ARENAS.1);
    }
    let error = command.exec();
    eprintln!("Bundled fonts are unavailable: {error}");
}

fn directory() -> Option<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))?;
    Some(cache.join("caper-linux").join("fonts"))
}

fn font_stamp() -> String {
    // Deterministic FNV-1a fingerprint over bundled font names and bytes so
    // cold starts avoid reading ~1 MB of TTFs from disk while still rewriting
    // automatically whenever bundled fonts change.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, bytes) in FONTS {
        for &byte in name.as_bytes().iter().chain(bytes) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("v1:{hash:016x}")
}

fn install(directory: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(directory)?;
    let stamp_path = directory.join(".stamp");
    let expected_stamp = font_stamp();
    let fonts_fresh = std::fs::read_to_string(&stamp_path).ok().as_deref()
        == Some(expected_stamp.as_str())
        && FONTS.iter().all(|(name, bytes)| {
            std::fs::metadata(directory.join(name))
                .ok()
                .is_some_and(|meta| meta.len() == bytes.len() as u64)
        });
    if !fonts_fresh {
        for (name, bytes) in FONTS {
            let path = directory.join(name);
            if std::fs::read(&path).ok().as_deref() != Some(bytes) {
                std::fs::write(&path, bytes)?;
            }
        }
        std::fs::write(&stamp_path, expected_stamp)?;
    }
    let system =
        std::env::var("FONTCONFIG_FILE").unwrap_or_else(|_| "/etc/fonts/fonts.conf".into());
    let configuration = directory.join("fonts.conf");
    let text = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n  <include ignore_missing=\"yes\">{}</include>\n  <dir>{}</dir>\n</fontconfig>\n",
        escape(&system),
        escape(&directory.to_string_lossy()),
    );
    if std::fs::read_to_string(&configuration).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&configuration, text)?;
    }
    Ok(configuration)
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
