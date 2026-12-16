//! How long the computer has gone without keyboard or mouse input in any app,
//! as Discord's desktop app reads it. The worker looks every 10 s and counts
//! input since its last look as using Caper here, so this computer, not a
//! phone used a moment ago, is the device in use while you work in other apps.
//! `None` where the system doesn't say (KDE on Wayland, builds for macOS,
//! whose app reads it in Swift): input in Caper's own windows still counts.

use std::time::Duration;

// SAFETY: GetLastInputInfo only writes the LASTINPUTINFO we own, whose cbSize
// is set as it requires; GetTickCount takes nothing.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn idle() -> Option<Duration> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // Both are milliseconds since boot that wrap after 49.7 days.
    unsafe { GetLastInputInfo(&mut info) }
        .as_bool()
        .then(|| Duration::from_millis(unsafe { GetTickCount() }.wrapping_sub(info.dwTime).into()))
}

#[cfg(target_os = "windows")]
pub fn active() -> bool {
    true
}

#[cfg(target_os = "linux")]
static LINUX_IDLE_MISSES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(target_os = "linux")]
pub fn active() -> bool {
    LINUX_IDLE_MISSES.load(std::sync::atomic::Ordering::Relaxed) < 3
}

/// GNOME's idle monitor, else KDE's screen saver (which answers in
/// milliseconds, though the freedesktop spec says seconds, and refuses on
/// Wayland). A desktop where neither has answered three times running has
/// neither, and stops being asked.
#[cfg(target_os = "linux")]
pub fn idle() -> Option<Duration> {
    use std::sync::atomic::Ordering;
    if LINUX_IDLE_MISSES.load(Ordering::Relaxed) >= 3 {
        return None;
    }
    let idle = session_idle();
    if idle.is_some() {
        LINUX_IDLE_MISSES.store(0, Ordering::Relaxed);
    } else {
        LINUX_IDLE_MISSES.fetch_add(1, Ordering::Relaxed);
    }
    idle
}

#[cfg(target_os = "linux")]
fn session_idle() -> Option<Duration> {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, Ordering};
    use zbus::blocking::{Connection, connection::Builder};
    static SESSION: OnceLock<Option<Connection>> = OnceLock::new();
    // 0 = unknown, 1 = GNOME Mutter, 2 = freedesktop ScreenSaver
    static BACKEND: AtomicU8 = AtomicU8::new(0);
    let session = SESSION
        .get_or_init(|| {
            Builder::session()
                .ok()?
                // A stuck bus never holds up the worker that asks.
                .method_timeout(Duration::from_millis(500))
                .build()
                .ok()
        })
        .as_ref()?;
    let ask = |service: &str, path: &str, interface: &str, method: &str| {
        session
            .call_method(Some(service), path, Some(interface), method, &())
            .ok()
    };
    let backend = BACKEND.load(Ordering::Relaxed);
    if backend != 2
        && let Some(reply) = ask(
            "org.gnome.Mutter.IdleMonitor",
            "/org/gnome/Mutter/IdleMonitor/Core",
            "org.gnome.Mutter.IdleMonitor",
            "GetIdletime",
        )
        && let Ok(ms) = reply.body().deserialize::<u64>()
    {
        BACKEND.store(1, Ordering::Relaxed);
        return Some(Duration::from_millis(ms));
    }
    if let Some(reply) = ask(
        "org.freedesktop.ScreenSaver",
        "/ScreenSaver",
        "org.freedesktop.ScreenSaver",
        "GetSessionIdleTime",
    ) && let Ok(ms) = reply.body().deserialize::<u32>()
    {
        BACKEND.store(2, Ordering::Relaxed);
        return Some(Duration::from_millis(ms.into()));
    }
    // Reset cached backend if the chosen service vanished so the next tick probes again.
    if backend != 0 {
        BACKEND.store(0, Ordering::Relaxed);
    }
    None
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn active() -> bool {
    false
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn idle() -> Option<Duration> {
    None
}
