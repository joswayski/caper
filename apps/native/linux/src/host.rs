//! The GTK window as the background worker's host.
//!
//! The worker calls from its own threads, so every request crosses to the GTK
//! main loop through a channel that `App` drains there.

use caper_client::Host;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How close a requested wake must be to a pending timer to share it.
const SAME_WAKE: Duration = Duration::from_millis(2);

pub enum Signal {
    /// Drain the worker's events.
    Wake,
    Title(String),
    Front,
    /// An uploaded picture finished loading: its frames, one for a still
    /// (`None` on failure), and precomputed glow colours when not whole.
    Picture {
        generation: u64,
        asset: String,
        url: String,
        premultiplied_bgra: bool,
        image: Option<caper_client::pictures::Frames>,
        /// Precomputed space-icon glow colours, only for space icons.
        glow: Option<Option<[caper_client::space_glow::Rgb; 2]>>,
        /// What an animation's frames were kept at (`Images::loaded`).
        edge: u32,
    },
    /// Message media wants fresh signed URLs.
    RefreshMedia,
    /// Message media finished loading (`crate::media`).
    Media {
        generation: u64,
        key: String,
        url: String,
        premultiplied_bgra: bool,
        result: Result<Vec<(caper_client::Rgba, std::time::Duration)>, Option<u16>>,
    },
}

/// Every clone shares one pending wake: a burst of worker events queues one
/// `Signal::Wake`, so the app drains and renders once, not once per event.
#[derive(Clone)]
pub struct Wakes {
    pub sender: async_channel::Sender<Signal>,
    pending: Arc<AtomicBool>,
    /// When the pending `wake_after` timers fire.
    timers: Arc<Mutex<Vec<Instant>>>,
}

impl Wakes {
    pub fn new(sender: async_channel::Sender<Signal>) -> Self {
        Self {
            sender,
            pending: Arc::default(),
            timers: Arc::default(),
        }
    }

    /// The main loop is about to drain: anything sent from now on wakes it
    /// again.
    pub fn draining(&self) {
        self.pending.store(false, Ordering::SeqCst);
    }
}

impl Host for Wakes {
    fn wake(&self) {
        if !self.pending.swap(true, Ordering::SeqCst) {
            let _ = self.sender.try_send(Signal::Wake);
        }
    }

    /// A main-loop timer, not a sleeping thread per request. A call asks
    /// again for the same deadline ("Still sharing?", speaking
    /// release) with every voice report, so a request a pending timer
    /// already covers shares it instead of adding another.
    fn wake_after(&self, delay: Duration) {
        if delay.is_zero() {
            return self.wake();
        }
        let at = Instant::now() + delay;
        {
            let mut timers = self.timers.lock().unwrap_or_else(PoisonError::into_inner);
            if timers
                .iter()
                .any(|&timer| timer <= at + SAME_WAKE && at <= timer + SAME_WAKE)
            {
                return;
            }
            timers.push(at);
        }
        let wakes = self.clone();
        gtk::glib::timeout_add_once(delay, move || {
            wakes
                .timers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|&timer| timer != at);
            wakes.wake();
        });
    }

    fn bring_to_front(&self) {
        let _ = self.sender.try_send(Signal::Front);
    }

    fn set_title(&self, title: String) {
        let _ = self.sender.try_send(Signal::Title(title));
    }
}
