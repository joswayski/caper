//! Badge updates must keep running when a minimized window stops painting.
//! No notification is created: Windows uses its badge API; Linux emits the
//! Unity launcher protocol (only desktops implementing that protocol show it).
use crate::Host;
use crate::api::Api;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often the count is read while nothing else reads it. New alerts read
/// it straight away (`refresh`), so this only catches reads made on other
/// devices, which nothing announces to a hidden window.
const POLL: Duration = Duration::from_secs(60);
/// How long after the window's own read the badge waits to read for itself.
/// The window in front reads every 15 s, so without the slack the two
/// timers race and about every other interval both send the request.
const AFTER_OBSERVED: Duration = Duration::from_secs(20);
/// How long a read acknowledgement waits before the count is read again, so
/// reading a busy conversation (one acknowledgement per message) costs one
/// read of the count per burst instead of one per message.
const SETTLE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    token: Option<String>,
    revision: u64,
    stopped: bool,
    /// The count last shown, so a poll that finds no change wakes
    /// nothing and leaves the title, launcher and taskbar badge alone.
    shown: Option<u64>,
    /// When the next poll is due; `None` polls now. A poll puts it `POLL`
    /// ahead and the window reading the same count itself (`Badge::observed`)
    /// `AFTER_OBSERVED`; a read acknowledgement brings it to `SETTLE` ahead.
    due: Option<Instant>,
}

impl State {
    fn show(&mut self, host: &impl Host, count: u64) {
        if self.shown.replace(count) != Some(count) {
            publish(host, count);
        }
    }
}

pub struct Badge<H: Host> {
    shared: Arc<(Mutex<State>, Condvar)>,
    host: H,
}

impl<H: Host> Badge<H> {
    pub fn new(api: Api, host: H) -> Self {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker = shared.clone();
        let repaint = host.clone();
        std::thread::spawn(move || {
            let (lock, wake) = &*worker;
            let mut state = lock.lock().unwrap();
            loop {
                if state.stopped {
                    break;
                }
                if let Some(token) = state.token.clone() {
                    if let Some(left) = state
                        .due
                        .map(|due| due.saturating_duration_since(Instant::now()))
                        .filter(|left| !left.is_zero())
                    {
                        state = wake.wait_timeout(state, left).unwrap().0;
                        continue;
                    }
                    let revision = state.revision;
                    // Acknowledgements while this poll is in flight wait
                    // `SETTLE` instead of polling again straight after it.
                    state.due = Some(Instant::now() + POLL);
                    drop(state);
                    let result = api.unread_spaces(&token);
                    state = lock.lock().unwrap();
                    // Account changes and read acknowledgements invalidate in-flight polls.
                    if state.revision != revision {
                        continue;
                    }
                    match result {
                        Ok(unread) => {
                            if let Some(count) = unread.badge_count {
                                state.show(&repaint, count);
                            }
                        }
                        Err(error) if error.status == Some(reqwest::StatusCode::UNAUTHORIZED) => {
                            state.show(&repaint, 0);
                        }
                        Err(_) => {} // Keep the last known count during an outage.
                    }
                } else {
                    state = wake.wait(state).unwrap();
                }
            }
        });
        Self { shared, host }
    }

    pub fn account(&self, token: Option<String>) {
        let mut state = self.shared.0.lock().unwrap();
        state.revision = state.revision.wrapping_add(1);
        state.due = None;
        state.token = token;
        state.show(&self.host, 0);
        self.shared.1.notify_one();
    }

    /// Something read or unread changed: reads the count again once a burst
    /// of acknowledgements has settled, or sooner if a poll was due anyway.
    pub fn refresh(&self) {
        let mut state = self.shared.0.lock().unwrap();
        state.revision = state.revision.wrapping_add(1);
        let soon = Instant::now() + SETTLE;
        if state.due.is_some_and(|due| due > soon) {
            state.due = Some(soon);
        }
        self.shared.1.notify_one();
    }

    /// The window read the unread count itself (`GET api/spaces/unread`,
    /// as this polls): shown now, and it counts as this interval's poll, so
    /// a window that polls on its own doesn't read it twice.
    pub fn observed(&self, token: &str, count: u64) {
        let mut state = self.shared.0.lock().unwrap();
        // Not a read made for an account since signed out of.
        if state.token.as_deref() != Some(token) {
            return;
        }
        state.revision = state.revision.wrapping_add(1);
        let next_due = Instant::now() + AFTER_OBSERVED;
        let earlier = state.due.is_none_or(|due| next_due < due);
        state.due = Some(next_due);
        state.show(&self.host, count);
        if earlier {
            self.shared.1.notify_one();
        }
    }
}

impl<H: Host> Drop for Badge<H> {
    fn drop(&mut self) {
        let mut state = self.shared.0.lock().unwrap();
        state.stopped = true;
        state.revision = state.revision.wrapping_add(1);
        state.show(&self.host, 0);
        self.shared.1.notify_one();
    }
}

fn publish(host: &impl Host, count: u64) {
    host.set_title(if count == 0 {
        "Caper".into()
    } else {
        format!("({count}) Caper")
    });
    host.wake();
    // Unsupported shell/settings, missing session bus, unpackaged Windows
    // execution, etc. leave the title fallback intact.
    let _ = platform(count);
}

#[cfg(target_os = "linux")]
fn platform(count: u64) -> Result<(), Box<dyn std::error::Error>> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    use zbus::zvariant::Value;
    // Keep the sender alive: launchers associate entries with its bus name.
    static BUS: OnceLock<Mutex<Option<zbus::blocking::Connection>>> = OnceLock::new();
    let mut bus = BUS.get_or_init(|| Mutex::new(None)).lock().unwrap();
    if bus.is_none() {
        *bus = Some(zbus::blocking::Connection::session()?);
    }
    let properties = HashMap::from([
        ("count", Value::I64(count.min(i64::MAX as u64) as i64)),
        ("count-visible", Value::Bool(count > 0)),
    ]);
    // build.sh installs /usr/share/applications/caper.desktop; Wayland app_id is caper.
    let result = bus.as_ref().unwrap().emit_signal(
        None::<&str>,
        "/com/canonical/Unity/LauncherEntry",
        "com.canonical.Unity.LauncherEntry",
        "Update",
        &("application://caper.desktop", properties),
    );
    if result.is_err() {
        *bus = None;
    }
    result?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn platform(count: u64) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::OnceLock;
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{BadgeNotification, BadgeUpdateManager},
        core::HSTRING,
    };
    const APP_ID: &str = "chat.caper.desktop";
    // Registering writes the app's AppUserModelId keys under HKCU; once per
    // process is enough (a failure is retried on the next change).
    static REGISTERED: OnceLock<()> = OnceLock::new();
    if REGISTERED.get().is_none() {
        winrt_toast_reborn::register(APP_ID, "Caper", None)?;
        let _ = REGISTERED.set(());
    }
    let updater =
        BadgeUpdateManager::CreateBadgeUpdaterForApplicationWithId(&HSTRING::from(APP_ID))?;
    if count == 0 {
        updater.Clear()?;
    } else {
        let xml = XmlDocument::new()?;
        // Windows renders numeric badges above 99 as 99+.
        xml.LoadXml(&HSTRING::from(format!(
            "<badge value=\"{}\"/>",
            count.min(100)
        )))?;
        updater.Update(&BadgeNotification::CreateBadgeNotification(&xml)?)?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform(_: u64) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
        time::Instant,
    };

    /// Keeps every title and reports each wake.
    #[derive(Clone)]
    struct Recorder {
        titles: Arc<Mutex<Vec<String>>>,
        repaints: mpsc::Sender<()>,
    }

    impl Host for Recorder {
        fn wake(&self) {
            let _ = self.repaints.send(());
        }
        fn wake_after(&self, _: Duration) {}
        fn bring_to_front(&self) {}
        fn set_title(&self, title: String) {
            self.titles.lock().unwrap().push(title);
        }
    }

    #[test]
    fn badge_counts_are_optional_unsigned_and_not_estimated_from_channel_sequences() {
        for (extra, expected) in [
            ("", None),
            (",\"badgeCount\":0", Some(0)),
            (",\"badgeCount\":18446744073709551615", Some(u64::MAX)),
        ] {
            let unread: crate::model::UnreadSpaces =
                serde_json::from_str(&format!("{{\"spaces\":[]{extra}}}")).unwrap();
            assert_eq!(unread.badge_count, expected);
        }
        assert!(
            serde_json::from_str::<crate::model::UnreadSpaces>("{\"spaces\":[],\"badgeCount\":-1}")
                .is_err()
        );
    }

    #[test]
    fn badge_refreshes_without_ui_frames_and_rejects_old_account_responses() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (blocked, received) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let server = std::thread::spawn(move || {
            for (i, count) in [7, 99, 2].into_iter().enumerate() {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, "GET /api/spaces/unread HTTP/1.1\r\n");
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                if i == 1 {
                    blocked.send(()).unwrap();
                    released.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                let body = format!("{{\"spaces\":[],\"badgeCount\":{count}}}");
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let (repaints, repaint_rx) = mpsc::channel();
        let host = Recorder {
            titles: Arc::default(),
            repaints,
        };
        let badge = Badge::new(api, host.clone());
        badge.account(Some("old-account".into()));
        // No UI pass is needed for the authoritative fetch or platform update.
        let titles = &host.titles;
        let wait_for = |wanted: &str| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                if titles
                    .lock()
                    .unwrap()
                    .last()
                    .is_some_and(|title| title == wanted)
                {
                    break;
                }
                assert!(
                    Instant::now() < until,
                    "missing {wanted}: {:?}",
                    titles.lock().unwrap()
                );
                let _ = repaint_rx.recv_timeout(Duration::from_millis(20));
            }
        };
        wait_for("(7) Caper");
        badge.refresh();
        received.recv_timeout(Duration::from_secs(5)).unwrap();
        badge.account(Some("new-account".into()));
        release.send(()).unwrap();
        wait_for("(2) Caper");
        badge.account(None);
        wait_for("Caper");
        assert!(
            !titles
                .lock()
                .unwrap()
                .iter()
                .any(|title| title == "(99) Caper")
        );
        server.join().unwrap();
    }

    #[test]
    fn a_burst_of_read_acknowledgements_reads_the_count_once() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let requests = Arc::new(Mutex::new(0u64));
        let served = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let count = {
                    let mut requests = served.lock().unwrap();
                    *requests += 1;
                    *requests
                };
                let body = format!("{{\"spaces\":[],\"badgeCount\":{count}}}");
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let (repaints, repaint_rx) = mpsc::channel();
        let host = Recorder {
            titles: Arc::default(),
            repaints,
        };
        let badge = Badge::new(api, host.clone());
        badge.account(Some("account".into()));
        let wait_for = |wanted: &str| {
            let until = Instant::now() + Duration::from_secs(5);
            while host.titles.lock().unwrap().last().map(String::as_str) != Some(wanted) {
                assert!(Instant::now() < until, "missing {wanted}");
                let _ = repaint_rx.recv_timeout(Duration::from_millis(20));
            }
        };
        wait_for("(1) Caper");
        // Reading a busy conversation acknowledges every message as it lands.
        for _ in 0..10 {
            badge.refresh();
            std::thread::sleep(Duration::from_millis(30));
        }
        wait_for("(2) Caper");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*requests.lock().unwrap(), 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run under dbus-run-session; validates the wire protocol, not a desktop shell"]
    fn launcher_badge_emits_numeric_count_and_clear_for_packaged_identity() {
        let connection = zbus::blocking::Connection::session().unwrap();
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("com.canonical.Unity.LauncherEntry")
            .unwrap()
            .member("Update")
            .unwrap()
            .build();
        let mut messages =
            zbus::blocking::MessageIterator::for_match_rule(rule, &connection, Some(2)).unwrap();
        let (sent, received) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for _ in 0..2 {
                let message = messages.next().unwrap().unwrap();
                let body: (
                    String,
                    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
                ) = message.body().deserialize().unwrap();
                sent.send(body).unwrap();
            }
        });
        for count in [42, 0] {
            platform(count).unwrap();
            let (identity, properties) = received.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(identity, "application://caper.desktop");
            assert_eq!(
                i64::try_from(properties.get("count").unwrap()).unwrap(),
                count as i64
            );
            assert_eq!(
                bool::try_from(properties.get("count-visible").unwrap()).unwrap(),
                count > 0
            );
        }
        reader.join().unwrap();
    }
}
