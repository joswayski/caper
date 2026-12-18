//! Caper's native Linux client, in GTK 4. `apps/native/desktop/build.sh`
//! ships it in the Linux release packages as `caper-desktop`.

mod animate;
mod app;
pub(crate) use app::settings;
mod autoscroll;
mod clicker;
mod composing;
mod content;
mod file_drop;
mod fill_bar;
mod fonts;
#[allow(dead_code)]
#[path = "../../../../shared/messages/formatting.rs"]
mod formatting;
mod glow;
mod host;
mod hover;
mod images;
#[allow(dead_code)]
#[path = "../../../../shared/messages/links.rs"]
mod links;
mod markup;
mod media;
mod people;
mod picker;
mod playback;
mod prefs;
mod rows;
mod squishy;
mod suggest;
mod ui;
mod update_shine;
mod uploads;
mod video;
mod viewer;
mod web_player;
mod wheel;
mod wrap;
mod zoom;

use gtk::{gio, glib, prelude::*};

fn main() -> glib::ExitCode {
    let process_start = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let base = args
        .windows(2)
        .find(|pair| pair[0] == "--api-url")
        .map(|pair| pair[1].clone())
        .or_else(|| std::env::var("CAPER_API_URL").ok())
        .unwrap_or_else(|| "https://caper.chat".into());
    // caper:// invite links (`caper_client::app_link`), as on egui: a click
    // while Caper is open goes to that window instead of a second copy.
    // Checked before `fonts::prepare()` so a handoff never re-execs.
    let launch_invite = caper_client::app_link::launch_code(&args);
    if launch_invite
        .as_deref()
        .is_some_and(|code| caper_client::app_link::hand_off_at(&app::link_handoff(), code))
    {
        return glib::ExitCode::SUCCESS;
    }
    // Opening Caper again brings back the running one, which may be
    // minimized after its window closed. Development and test runs open
    // their own window.
    if launch_invite.is_none()
        && !cfg!(debug_assertions)
        && base == "https://caper.chat"
        && caper_client::app_link::hand_off_at(&app::link_handoff(), caper_client::app_link::OPEN)
    {
        return glib::ExitCode::SUCCESS;
    }
    caper_client::init_tls();
    // System Monitor and top show the process name, which is otherwise the
    // installed binary's (caper-desktop).
    let _ = std::fs::write("/proc/self/comm", "Caper");
    fonts::prepare();
    if !cfg!(debug_assertions)
        && let Err(error) = caper_client::app_link::register()
    {
        eprintln!("Caper could not register caper:// links: {error}");
    }
    let application = gtk::Application::builder()
        .application_id("chat.caper.linux")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(move |application| {
        app::start(application, &base, process_start, launch_invite.clone())
    });
    // GTK must not read Caper's own arguments.
    application.run_with_args::<&str>(&[])
}
