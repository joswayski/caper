//! Self-updates through `caper-updater` (apps/native/updater), which ships
//! beside the app in release packages. Each client passes a `wake` that
//! redraws it when a check finishes.
//!
//! A background thread asks the updater shortly after launch and every minute
//! whether a newer signed release exists. When the user accepts, the app
//! starts `caper-updater apply` and quits; the updater swaps the new version in
//! and reopens Caper. Development builds carry no build number and never check.
//!
//! Once a check finds an update this copy can install, the same thread runs
//! `caper-updater prepare`, which downloads, verifies and unpacks it beside the
//! install while Caper keeps running. Restart to update then only swaps it in,
//! and quitting Caper normally installs it ([`Updates::install_on_quit`]).
//! A restart that leaves a call saves a [`Rejoin`], and the reopened Caper
//! joins that call again.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// The installer for a copy that cannot update in place, e.g. the Linux .deb.
pub const DOWNLOAD_URL: &str = if cfg!(windows) {
    "https://github.com/joswayski/caper/releases/download/native-latest/Caper-Windows-x64-Setup.exe"
} else {
    "https://github.com/joswayski/caper/releases/download/native-latest/Caper-Linux-x64.deb"
};
/// The call a restart to update left, saved by the client before it quits
/// and joined again once the reopened Caper can (`take`n once).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejoin {
    /// The call's space; `None` for a DM's call.
    pub space: Option<String>,
    pub channel: String,
    /// When it was saved (Unix ms).
    pub saved_at: u64,
}

/// A rejoin older than this is a restart that never reopened: dropped.
const REJOIN_FOR: Duration = Duration::from_secs(10 * 60);

impl Rejoin {
    pub fn new(space: Option<String>, channel: String) -> Self {
        Self {
            space,
            channel,
            saved_at: now_ms(),
        }
    }

    /// The saved call, unless it is broken or stale.
    pub fn restore(json: &str) -> Option<Self> {
        let rejoin: Self = serde_json::from_str(json).ok()?;
        let age = now_ms().saturating_sub(rejoin.saved_at);
        (age < REJOIN_FOR.as_millis() as u64).then_some(rejoin)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Whether the reopened Caper has waited too long to join it again.
    pub fn expired(&self) -> bool {
        now_ms().saturating_sub(self.saved_at) >= REJOIN_FOR.as_millis() as u64
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(15 * 60);
const CHECK_EVERY_WHEN_AVAILABLE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Available {
    pub version: String,
    pub notes: String,
    pub changelog: Vec<ChangelogEntry>,
    pub history_complete: bool,
    /// Every release being installed, stacked newest first. `None` when the
    /// highlights could not be read, so the plain `notes` explain why.
    pub highlights: Option<Vec<Highlight>>,
    /// The newest highlighted release's date (YYYY-MM-DD).
    pub released: Option<String>,
    /// The update's source commit, linked from its version.
    pub revision: Option<String>,
    /// The update's highlights sequence, marked read when it is installed.
    pub sequence: Option<u64>,
    pub last_error: Option<String>,
    /// False when the updater cannot replace this install, e.g. the .deb.
    pub can_apply: bool,
    /// Bytes the update downloads: a patch from this build when the release
    /// has one, else the full archive. `None` from updaters that predate it.
    pub download_size: Option<u64>,
}

impl Available {
    /// "1.5 MB" or "Under 0.1 MB", shown beside the version.
    pub fn download_label(&self) -> Option<String> {
        let megabytes = self.download_size? as f64 / 1_000_000.0;
        Some(if megabytes < 0.1 {
            "Under 0.1 MB".to_owned()
        } else {
            format!("{megabytes:.1} MB")
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Highlight {
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ChangelogEntry {
    pub version: String,
    pub notes: String,
}

#[derive(Deserialize)]
struct CheckOutput {
    update: bool,
    #[serde(default)]
    deferred: bool,
    #[serde(default)]
    version: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    changelog: Vec<ChangelogEntry>,
    #[serde(default)]
    history_complete: bool,
    #[serde(default)]
    highlights: Option<Vec<Highlight>>,
    #[serde(default)]
    released: Option<String>,
    #[serde(default)]
    revision: Option<String>,
    #[serde(default)]
    sequence: Option<u64>,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    can_apply: bool,
    #[serde(default)]
    download_size: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Deferred,
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Checked(Box<Option<Available>>),
    Deferred,
}

#[derive(Default)]
struct State {
    available: Option<Available>,
    status: Status,
    reviewing: bool,
    show_after_check: bool,
    /// The available update is prepared beside the install.
    ready: bool,
}

impl State {
    fn finish(&mut self, result: Result<Option<Available>, String>) {
        match result {
            Ok(found) => {
                self.status = if found.is_some() {
                    Status::Available
                } else {
                    Status::UpToDate
                };
                self.reviewing = found.is_some() && (self.reviewing || self.show_after_check);
                self.available = found;
            }
            Err(error) => self.status = Status::Failed(error),
        }
        self.show_after_check = false;
    }
}

pub struct Updates {
    install: Option<Install>,
    state: Arc<Mutex<State>>,
    requests: Option<mpsc::Sender<()>>,
    preparing: Arc<Mutex<Preparing>>,
    /// Restart to update started the updater; quitting must not start another.
    applying: bool,
    pub error: Option<String>,
}

/// The background `prepare` process, stopped before Caper hands the install
/// to `apply` so the two never touch it at once.
#[derive(Default)]
struct Preparing {
    child: Option<Child>,
    stopped: bool,
}

#[derive(Clone)]
struct Install {
    build: u64,
    updater: PathBuf,
    folder: PathBuf,
}

impl Updates {
    /// Starts background checks when this is a release build with an updater.
    pub fn start(wake: impl Fn() + Send + 'static, enabled: bool) -> Self {
        Self::with_install(wake, enabled.then(locate).flatten())
    }

    fn with_install(wake: impl Fn() + Send + 'static, install: Option<Install>) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let preparing = Arc::new(Mutex::new(Preparing::default()));
        let mut requests = None;
        if let Some(install) = install.clone() {
            let state = Arc::clone(&state);
            let preparing = Arc::clone(&preparing);
            let (sender, receiver) = mpsc::channel();
            if std::thread::Builder::new()
                .name("caper-update-check".into())
                .spawn(move || {
                    let mut delay = FIRST_CHECK;
                    while let Ok(manual) =
                        receiver
                            .recv_timeout(delay)
                            .map(|()| true)
                            .or_else(|err| match err {
                                mpsc::RecvTimeoutError::Timeout => Ok(false),
                                mpsc::RecvTimeoutError::Disconnected => Err(()),
                            })
                    {
                        let (prev_status, prev_available, prev_reviewing) = {
                            let mut guard = state.lock().unwrap();
                            let prev = (
                                guard.status.clone(),
                                guard.available.clone(),
                                guard.reviewing,
                            );
                            if manual {
                                guard.status = Status::Checking;
                            }
                            prev
                        };
                        if manual {
                            wake();
                        }
                        let result = check(&install);
                        let deferred = matches!(result, Ok(Outcome::Deferred));
                        let (changed, has_available) = {
                            let mut guard = state.lock().unwrap();
                            match result {
                                Ok(Outcome::Deferred) => {
                                    guard.status = Status::Deferred;
                                    guard.show_after_check = false;
                                }
                                Ok(Outcome::Checked(found)) => guard.finish(Ok(*found)),
                                Err(error) => guard.finish(Err(error)),
                            }
                            let changed = manual
                                || guard.status != prev_status
                                || guard.available != prev_available
                                || guard.reviewing != prev_reviewing;
                            (changed, guard.available.is_some())
                        };
                        if changed {
                            wake();
                        }
                        let installable = !deferred
                            && state
                                .lock()
                                .unwrap()
                                .available
                                .as_ref()
                                .is_some_and(|available| available.can_apply);
                        // Checked again by `prepare`, which is a no-op once
                        // this release is ready.
                        let ready = installable && prepare(&install, &preparing);
                        state.lock().unwrap().ready = ready;
                        delay = if has_available {
                            CHECK_EVERY_WHEN_AVAILABLE
                        } else {
                            CHECK_EVERY
                        };
                    }
                })
                .is_ok()
            {
                requests = Some(sender);
            }
        }
        Self {
            install,
            state,
            requests,
            preparing,
            applying: false,
            error: None,
        }
    }

    /// The notice as a release would show it, for the `parity-update` fixture.
    pub fn preview(available: Available) -> Self {
        Self {
            install: None,
            state: Arc::new(Mutex::new(State {
                available: Some(available),
                status: Status::Available,
                reviewing: true,
                show_after_check: false,
                ready: false,
            })),
            requests: None,
            preparing: Arc::default(),
            applying: false,
            error: None,
        }
    }

    /// Static check feedback for Settings fixtures; never runs the updater.
    pub fn preview_status(status: Status) -> Self {
        let updates = Self::with_install(|| {}, None);
        updates.state.lock().unwrap().status = status;
        updates
    }

    /// Records a finished check, as the background worker does; for
    /// fixtures and tests.
    pub fn finish_check(&self, result: Result<Option<Available>, String>) {
        self.state.lock().unwrap().finish(result);
    }

    /// Takes over the worker's wake-ups, so a test sees each manual check.
    #[doc(hidden)]
    pub fn watch_checks(&mut self) -> mpsc::Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        self.requests = Some(sender);
        receiver
    }

    pub fn available(&self) -> Option<Available> {
        let state = self.state.lock().unwrap();
        state.available.clone().filter(|_| state.reviewing)
    }

    /// Whether [`Self::available`] has an update, without copying its notes:
    /// layout asks several times a frame.
    pub fn has_available(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.reviewing && state.available.is_some()
    }

    /// Later hides the notice, not the account bar's update action.
    pub fn known_available(&self) -> Option<Available> {
        self.state.lock().unwrap().available.clone()
    }

    pub fn show_available(&mut self) {
        self.state.lock().unwrap().reviewing = true;
    }

    pub fn dismiss(&mut self) {
        self.state.lock().unwrap().reviewing = false;
    }

    pub fn can_check(&self) -> bool {
        self.requests.is_some()
    }

    pub fn status(&self) -> Status {
        self.state.lock().unwrap().status.clone()
    }

    /// Wakes the same worker used by automatic checks, without overlapping them.
    pub fn check_now(&mut self) {
        let Some(requests) = &self.requests else {
            return;
        };
        self.error = None;
        let mut state = self.state.lock().unwrap();
        state.show_after_check = true;
        if state.status != Status::Checking {
            state.status = match requests.send(()) {
                Ok(()) => Status::Checking,
                Err(_) => Status::Failed(
                    "Could not start the update check. Restart Caper to retry.".into(),
                ),
            };
        }
    }

    /// Starts the updater, which waits for this process to exit. The caller
    /// closes the window once this succeeds.
    ///
    /// `in_front` says Caper was the active app, so the copy the updater
    /// reopens comes to the front (see [`reopened_in_front`]). On Linux,
    /// `activation_token` is the window system's permission for it to take
    /// focus; GTK in the reopened copy uses it for its first window.
    pub fn apply(&mut self, in_front: bool, activation_token: Option<&str>) -> bool {
        let Some(install) = &self.install else {
            return false;
        };
        stop_preparing(&self.preparing);
        let mut command = Command::new(&install.updater);
        // The updater and the copy it reopens inherit these.
        if in_front {
            command.env(REOPEN_IN_FRONT, "1");
        } else {
            command.env_remove(REOPEN_IN_FRONT);
        }
        for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
            match activation_token {
                Some(token) => command.env(name, token),
                None => command.env_remove(name),
            };
        }
        command
            .arg("apply")
            .arg("--current-build")
            .arg(install.build.to_string())
            .arg("--install")
            .arg(&install.folder)
            .arg("--wait-pid")
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        match command.spawn() {
            Ok(_) => {
                self.applying = true;
                true
            }
            Err(error) => {
                self.preparing.lock().unwrap().stopped = false;
                self.error = Some(format!("Could not start the update: {error}"));
                false
            }
        }
    }

    /// Caper is quitting normally (not restarting to update): when an update
    /// is prepared, starts the updater to install it once this process exits,
    /// without reopening Caper. The next launch is the new version.
    pub fn install_on_quit(&mut self) {
        let Some(install) = &self.install else {
            return;
        };
        if self.applying || !self.state.lock().unwrap().ready {
            return;
        }
        stop_preparing(&self.preparing);
        let mut command = Command::new(&install.updater);
        command
            .env_remove(REOPEN_IN_FRONT)
            .arg("apply")
            .arg("--current-build")
            .arg(install.build.to_string())
            .arg("--install")
            .arg(&install.folder)
            .arg("--wait-pid")
            .arg(std::process::id().to_string())
            .arg("--on-quit")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        self.applying = command.spawn().is_ok();
    }
}

/// Runs `caper-updater prepare` and reports whether the update is ready.
/// [`stop_preparing`] ends it early.
fn prepare(install: &Install, preparing: &Mutex<Preparing>) -> bool {
    #[derive(Deserialize)]
    struct Output {
        prepared: bool,
    }
    {
        let mut slot = preparing.lock().unwrap();
        if slot.stopped {
            return false;
        }
        let mut command = Command::new(&install.updater);
        command
            .arg("prepare")
            .arg("--current-build")
            .arg(install.build.to_string())
            .arg("--install")
            .arg(&install.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        hide_console(&mut command);
        match command.spawn() {
            Ok(child) => slot.child = Some(child),
            Err(_) => return false,
        }
    }
    loop {
        let mut slot = preparing.lock().unwrap();
        let Some(child) = slot.child.as_mut() else {
            return false; // Stopped.
        };
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(_)) => {
                // Exited: collecting its output does not wait.
                let Ok(output) = slot.child.take().unwrap().wait_with_output() else {
                    return false;
                };
                let line = output
                    .stdout
                    .split(|byte| *byte == b'\n')
                    .next()
                    .unwrap_or_default();
                return output.status.success()
                    && serde_json::from_slice::<Output>(line).is_ok_and(|output| output.prepared);
            }
            Err(_) => {
                slot.child = None;
                return false;
            }
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Ends a running `prepare` and keeps another from starting. Its partial
/// stage is replaced by the next prepare or removed by `apply`.
fn stop_preparing(preparing: &Mutex<Preparing>) {
    let mut slot = preparing.lock().unwrap();
    slot.stopped = true;
    if let Some(mut child) = slot.child.take() {
        child.kill().ok();
        child.wait().ok();
    }
}

/// Set for the updater by a Caper that was in front when it restarted to
/// update, and inherited by the copy the updater reopens.
const REOPEN_IN_FRONT: &str = "CAPER_REOPEN_IN_FRONT";

/// Whether this copy was reopened by a restart to update while Caper was in
/// front, so it should bring its window to the front.
pub fn reopened_in_front() -> bool {
    std::env::var_os(REOPEN_IN_FRONT).is_some()
}

fn build_number() -> Option<u64> {
    option_env!("CAPER_BUILD_NUMBER")
        .and_then(|build| build.parse().ok())
        .filter(|build| *build > 0)
}

/// The installed release's version, "2026.11.19.3" (release.yml sets
/// `CAPER_VERSION` beside the build it compares, 2026111903).
fn installed(build: u64) -> String {
    option_env!("CAPER_VERSION")
        .filter(|version| !version.is_empty())
        .map_or_else(|| build.to_string(), str::to_owned)
}

/// The link under an empty release's notes, for anyone curious what changed.
pub const CHANGES_LABEL: &str = "See what changed on GitHub";

fn is_revision(revision: &str) -> bool {
    revision.len() == 40
        && revision
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A build's source on GitHub, or `None` for anything but a full commit SHA.
pub fn commit_url(revision: &str) -> Option<String> {
    is_revision(revision).then(|| format!("https://github.com/joswayski/caper/commit/{revision}"))
}

/// Every commit from the installed build `from` to `to` on GitHub; the
/// history up to `to` when the installed build is unknown or the same.
pub fn changes_url(from: &str, to: &str) -> Option<String> {
    if !is_revision(to) {
        return None;
    }
    Some(if is_revision(from) && from != to {
        format!("https://github.com/joswayski/caper/compare/{from}...{to}")
    } else {
        format!("https://github.com/joswayski/caper/commits/{to}")
    })
}

/// The installed app's version in What's new, distinct from an available update.
pub fn version_label() -> String {
    build_number().map_or_else(
        || "Development build".into(),
        |build| format!("Installed version {}", installed(build)),
    )
}

/// The installed app, not the latest release returned by the update server:
/// "Caper 2026.11.19.3", or "Development build".
pub fn installed_version() -> String {
    build_number().map_or_else(
        || "Development build".into(),
        |build| format!("Caper {}", installed(build)),
    )
}

/// Settings' copyable version control, in place of a raw commit. Clicking
/// it (or Enter/Space) copies [`InstalledVersion::copy_text`] and shows
/// [`VERSION_COPIED`] briefly. Development builds have nothing to copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledVersion {
    /// "Version 2026.11.19.3", or "Development build".
    pub label: String,
    /// One line for bug reports: "Caper 2026.11.19.3 for Linux (5c00469)".
    pub copy_text: Option<String>,
    /// The tooltip and accessible description.
    pub details: Option<String>,
    /// "Version 2026.11.19.3, copy".
    pub accessible_name: String,
}

/// The version control's feedback after a copy, read by screen readers.
pub const VERSION_COPIED: &str = "Copied";
/// The platform in the copied version line.
pub const PLATFORM_NAME: &str = if cfg!(windows) { "Windows" } else { "Linux" };

impl InstalledVersion {
    pub fn current() -> Self {
        Self::of(
            build_number().map(|build| (build, installed(build))),
            crate::whats_new::REVISION,
            PLATFORM_NAME,
        )
    }

    /// `release` is the installed build and its version.
    pub fn of(release: Option<(u64, String)>, revision: &str, platform: &str) -> Self {
        let Some((build, version)) = release else {
            return Self {
                label: "Development build".into(),
                copy_text: None,
                details: None,
                accessible_name: "Development build".into(),
            };
        };
        let short = &revision[..7.min(revision.len())];
        Self {
            label: format!("Version {version}"),
            copy_text: Some(format!("Caper {version} for {platform} ({short})")),
            details: Some(format!(
                "Click to copy the version\nCaper {version} for {platform}, build {build}, commit {revision}"
            )),
            accessible_name: format!("Version {version}, copy"),
        }
    }
}

fn locate() -> Option<Install> {
    let build = build_number()?;
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let folder = exe.parent()?.to_path_buf();
    let name = if cfg!(windows) {
        "caper-updater.exe"
    } else {
        "caper-updater"
    };
    let updater = [
        folder.join(name),
        // The .deb keeps it beside its libraries; it can only check there.
        Path::new("/usr/lib/caper-desktop").join(name),
    ]
    .into_iter()
    .find(|path| path.is_file())?;
    Some(Install {
        build,
        updater,
        folder,
    })
}

fn check(install: &Install) -> Result<Outcome, String> {
    let mut command = Command::new(&install.updater);
    command
        .arg("check")
        .arg("--current-build")
        .arg(install.build.to_string())
        .arg("--install")
        .arg(&install.folder)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if !crate::whats_new::REVISION.is_empty() {
        command
            .arg("--current-revision")
            .arg(crate::whats_new::REVISION);
    }
    hide_console(&mut command);
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("update check failed with {}", output.status));
    }
    parse(&output.stdout)
}

fn parse(stdout: &[u8]) -> Result<Outcome, String> {
    let line = stdout
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let output: CheckOutput = serde_json::from_slice(line).map_err(|error| error.to_string())?;
    if output.deferred {
        return Ok(Outcome::Deferred);
    }
    Ok(Outcome::Checked(Box::new(output.update.then_some(
        Available {
            version: output.version,
            notes: output.notes,
            changelog: output.changelog,
            history_complete: output.history_complete,
            highlights: output.highlights,
            released: output.released,
            revision: output.revision,
            sequence: output.sequence,
            last_error: output.last_error,
            can_apply: output.can_apply,
            download_size: output.download_size,
        },
    ))))
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Available {
        Available {
            version: version.into(),
            notes: "Release notes".into(),
            changelog: Vec::new(),
            history_complete: false,
            highlights: None,
            released: None,
            revision: None,
            sequence: None,
            last_error: None,
            can_apply: true,
            download_size: None,
        }
    }

    #[test]
    fn a_saved_rejoin_restores_until_it_goes_stale() {
        let fresh = Rejoin::new(Some("space".into()), "channel".into());
        assert_eq!(Rejoin::restore(&fresh.to_json()), Some(fresh.clone()));
        let stale = Rejoin {
            saved_at: fresh.saved_at - REJOIN_FOR.as_millis() as u64,
            ..fresh
        };
        assert!(stale.expired());
        assert_eq!(Rejoin::restore(&stale.to_json()), None);
        assert_eq!(Rejoin::restore("broken"), None);
    }

    #[test]
    fn the_installed_version_reads_as_a_version_and_copies_one_report_line() {
        let sha = "5c004697a8d1b0c2e3f4a5b6c7d8e9f0a1b2c3d4";
        let version =
            InstalledVersion::of(Some((2026111903, "2026.11.19.3".into())), sha, "Windows");
        assert_eq!(version.label, "Version 2026.11.19.3");
        assert_eq!(
            version.copy_text.as_deref(),
            Some("Caper 2026.11.19.3 for Windows (5c00469)")
        );
        assert_eq!(version.accessible_name, "Version 2026.11.19.3, copy");
        let details = version.details.unwrap();
        assert!(details.starts_with("Click to copy the version\n"));
        assert!(details.contains(sha) && details.contains("build 2026111903"));

        let development = InstalledVersion::of(None, sha, "Linux");
        assert_eq!(development.label, "Development build");
        assert_eq!(development.copy_text, None);
        assert_eq!(development.details, None);
    }

    #[test]
    fn checks_on_the_configured_cadence_with_the_existing_startup_delay() {
        assert_eq!(FIRST_CHECK.as_secs(), 20);
        assert_eq!(CHECK_EVERY.as_secs(), 15 * 60);
        assert_eq!(CHECK_EVERY_WHEN_AVAILABLE.as_secs(), 30 * 60);
    }

    #[test]
    fn manual_checks_coalesce_and_restore_a_dismissed_update() {
        let mut updates = Updates::preview(release("0.1.18"));
        let (sender, receiver) = mpsc::channel();
        updates.requests = Some(sender);
        updates.error = Some("Previous install failed".into());
        updates.dismiss();
        assert!(updates.available().is_none());

        updates.check_now();
        assert!(
            updates.available().is_none(),
            "manual review waits for completion"
        );
        assert_eq!(updates.status(), Status::Checking);
        assert!(updates.error.is_none());
        receiver.try_recv().unwrap();
        updates.check_now();
        assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));

        updates
            .state
            .lock()
            .unwrap()
            .finish(Ok(Some(release("0.1.19"))));
        assert_eq!(updates.available(), Some(release("0.1.19")));
        updates.state.lock().unwrap().finish(Ok(None));
        assert_eq!(updates.status(), Status::UpToDate);
        assert!(updates.available().is_none());
        updates.check_now();
        receiver.try_recv().unwrap();
        updates.state.lock().unwrap().finish(Err("Offline".into()));
        assert_eq!(updates.status(), Status::Failed("Offline".into()));
        updates.check_now();
        receiver.try_recv().unwrap();
        assert_eq!(updates.status(), Status::Checking);
    }

    #[test]
    fn automatic_checks_advertise_quietly_and_failed_checks_keep_known_updates() {
        let mut updates = Updates::preview(release("0.1.18"));
        updates.dismiss();
        assert_eq!(updates.known_available(), Some(release("0.1.18")));
        assert!(
            !updates.has_available(),
            "a known update is not under review"
        );
        updates.show_available();
        assert_eq!(updates.available(), Some(release("0.1.18")));
        assert!(updates.has_available());
        updates.dismiss();
        updates
            .state
            .lock()
            .unwrap()
            .finish(Ok(Some(release("0.1.18"))));
        assert!(updates.available().is_none());
        assert!(!updates.has_available());
        updates
            .state
            .lock()
            .unwrap()
            .finish(Ok(Some(release("0.1.19"))));
        assert!(updates.available().is_none());
        assert_eq!(updates.known_available(), Some(release("0.1.19")));
        updates.state.lock().unwrap().finish(Err("Offline".into()));
        assert!(updates.available().is_none());
        assert_eq!(updates.known_available(), Some(release("0.1.19")));
        assert_eq!(updates.status(), Status::Failed("Offline".into()));
    }

    #[test]
    fn a_manual_check_wakes_the_worker_without_waiting_twenty_seconds() {
        let mut updates = Updates::with_install(
            || {},
            Some(Install {
                build: 18,
                updater: std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()),
                folder: std::env::temp_dir(),
            }),
        );
        assert!(updates.can_check());
        assert_eq!(updates.status(), Status::Idle);
        updates.check_now();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while updates.status() == Status::Checking {
            assert!(
                std::time::Instant::now() < deadline,
                "manual check stayed asleep"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(updates.status(), Status::Failed(_)));
    }

    #[test]
    #[cfg(unix)]
    fn a_quit_installs_a_prepared_update_once_and_never_after_a_restart() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder).unwrap();
        let calls = folder.join("calls");
        let updater = folder.join("updater");
        std::fs::write(
            &updater,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\ncase $1 in\n\
                 check) echo '{{\"update\":true,\"version\":\"0.1.19\",\"can_apply\":true}}' ;;\n\
                 prepare) echo '{{\"prepared\":true,\"build\":19}}' ;;\nesac\n",
                calls.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&updater, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = || {
            let mut updates = Updates::with_install(
                || {},
                Some(Install {
                    build: 18,
                    updater: updater.clone(),
                    folder: folder.clone(),
                }),
            );
            updates.check_now();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !updates.state.lock().unwrap().ready {
                assert!(Instant::now() < deadline, "the update was never prepared");
                std::thread::sleep(Duration::from_millis(5));
            }
            updates
        };
        let applies = || {
            // Give a wrongly started second updater time to log itself.
            std::thread::sleep(Duration::from_millis(300));
            std::fs::read_to_string(&calls)
                .unwrap_or_default()
                .lines()
                .filter(|line| line.starts_with("apply"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };

        let mut updates = start();
        updates.install_on_quit();
        updates.install_on_quit();
        let quit = applies();
        assert_eq!(quit.len(), 1, "{quit:?}");
        assert!(quit[0].ends_with("--on-quit"), "{}", quit[0]);
        drop(updates);

        // Restart to update already started the updater, which reopens Caper.
        std::fs::remove_file(&calls).unwrap();
        let mut updates = start();
        assert!(updates.apply(false, None));
        updates.install_on_quit();
        let restart = applies();
        assert_eq!(restart.len(), 1, "{restart:?}");
        assert!(!restart[0].contains("--on-quit"), "{}", restart[0]);
        drop(updates);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    #[cfg(unix)]
    fn deferred_checks_keep_known_updates() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder).unwrap();
        let updater = folder.join("updater");
        std::fs::write(
            &updater,
            "#!/bin/sh\nprintf '%s\\n' '{\"update\":false,\"deferred\":true}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&updater, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut updates = Updates::with_install(
            || {},
            Some(Install {
                build: 18,
                updater,
                folder: folder.clone(),
            }),
        );
        {
            let mut state = updates.state.lock().unwrap();
            state.finish(Ok(Some(release("0.1.19"))));
        }
        updates.check_now();
        let deadline = Instant::now() + Duration::from_secs(3);
        while updates.status() == Status::Checking {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(updates.status(), Status::Deferred);
        assert_eq!(updates.known_available(), Some(release("0.1.19")));
        assert!(
            updates.available().is_none(),
            "throttling must not open a review"
        );
        updates.state.lock().unwrap().finish(Err("Offline".into()));
        assert_eq!(updates.known_available(), Some(release("0.1.19")));
        updates.state.lock().unwrap().finish(Ok(None));
        assert!(updates.known_available().is_none());
        drop(updates);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn development_builds_and_fixtures_never_start_manual_checks() {
        let mut updates = Updates::start(|| {}, false);
        assert!(!updates.can_check());
        updates.check_now();
        assert_eq!(updates.status(), Status::Idle);
        let mut preview = Updates::preview(release("0.1.18"));
        assert!(!preview.can_check());
        preview.check_now();
        assert_eq!(preview.status(), Status::Available);
    }

    #[test]
    fn links_an_update_s_changes_from_the_installed_build() {
        let (old, new) = ("a".repeat(40), "b".repeat(40));
        assert_eq!(
            changes_url(&old, &new).as_deref(),
            Some(format!("https://github.com/joswayski/caper/compare/{old}...{new}").as_str())
        );
        // A development build has no revision: the update's history instead.
        let history = format!("https://github.com/joswayski/caper/commits/{new}");
        assert_eq!(changes_url("", &new).as_deref(), Some(history.as_str()));
        assert_eq!(changes_url(&new, &new).as_deref(), Some(history.as_str()));
        assert_eq!(changes_url(&old, "main"), None);
    }

    #[test]
    fn parses_the_updater_check_line() {
        assert_eq!(
            parse(b"{\"update\":false}\n").unwrap(),
            Outcome::Checked(Box::new(None))
        );
        assert_eq!(
            parse(br#"{"update":false,"deferred":true}"#).unwrap(),
            Outcome::Deferred
        );
        assert_eq!(
            parse(
                b"{\"update\":true,\"build\":7,\"version\":\"0.1.7\",\"notes\":\"Screen sharing\",\"can_apply\":true}\n"
            )
            .unwrap(),
            Outcome::Checked(Box::new(Some(Available {
                version: "0.1.7".into(),
                notes: "Screen sharing".into(),
                changelog: Vec::new(),
                history_complete: false,
                highlights: None,
                released: None,
                revision: None,
                sequence: None,
                last_error: None,
                can_apply: true,
                download_size: None,
            })))
        );
        // Without --install permission details the app offers a direct download.
        assert!(
            !parsed_update(b"{\"update\":true,\"version\":\"0.1.7\"}")
                .unwrap()
                .can_apply
        );
        assert!(parse(b"not json").is_err());
        let failed =
            parsed_update(br#"{"update":true,"version":"0.1.7","last_error":"Access denied"}"#)
                .unwrap();
        assert_eq!(failed.last_error.as_deref(), Some("Access denied"));
        assert_eq!(
            failed.download_label(),
            None,
            "older updaters report no size"
        );
    }

    #[test]
    fn the_review_names_the_real_download_for_a_patch_or_the_full_archive() {
        let patch = parsed_update(
            br#"{"update":true,"version":"0.1.9","download_size":1516875,"patch":true}"#,
        )
        .unwrap();
        assert_eq!(patch.download_label().as_deref(), Some("1.5 MB"));
        let full = parsed_update(br#"{"update":true,"version":"0.1.9","download_size":80066856}"#)
            .unwrap();
        assert_eq!(full.download_label().as_deref(), Some("80.1 MB"));
        let tiny = parsed_update(
            br#"{"update":true,"version":"0.1.9","download_size":2048,"patch":true}"#,
        )
        .unwrap();
        assert_eq!(tiny.download_label().as_deref(), Some("Under 0.1 MB"));
    }

    fn parsed_update(bytes: &[u8]) -> Option<Available> {
        let Outcome::Checked(found) = parse(bytes).unwrap() else {
            panic!("expected a completed check")
        };
        *found
    }

    #[test]
    fn parses_stacked_notes_and_the_explicit_history_gap() {
        let output = br#"{"update":true,"version":"0.1.42","notes":"Latest only","changelog":[{"build":42,"version":"0.1.42","notes":"Newest"},{"build":39,"version":"0.1.39","notes":"Skipped"}],"history_complete":true,"can_apply":true}"#;
        let available = parsed_update(output).unwrap();
        assert!(available.history_complete);
        assert_eq!(available.changelog.len(), 2);
        assert_eq!(available.changelog[1].notes, "Skipped");
        assert_eq!(available.changelog[1].version, "0.1.39");
        assert_eq!(available.highlights, None);
    }

    #[test]
    fn parses_structured_highlights_and_their_date() {
        let output = br#"{"update":true,"version":"0.1.82","notes":"plain","history_complete":true,"highlights":[{"title":"Voice in the channel list","body":"Hop in with one click."}],"released":"2026-10-18","revision":"377205cd7c68e109b0d77f31a97c2cb3b2d40c39","sequence":4,"can_apply":true}"#;
        let available = parsed_update(output).unwrap();
        assert_eq!(
            available.highlights,
            Some(vec![Highlight {
                title: "Voice in the channel list".into(),
                body: "Hop in with one click.".into(),
            }])
        );
        assert_eq!(available.released.as_deref(), Some("2026-10-18"));
        assert_eq!(
            available.revision.as_deref(),
            Some("377205cd7c68e109b0d77f31a97c2cb3b2d40c39")
        );
        assert_eq!(available.sequence, Some(4));
    }
}
