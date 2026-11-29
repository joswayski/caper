//! Interpolated wheel scrolling for the message histories
//! (`caper_client::wheel`). The glide steps once per drawn frame, which the
//! message loop paces to the compositor clock (the display's refresh). A
//! 16 ms `SetTimer` would not do: Windows' default 15.6 ms tick fires it
//! only every 31 ms, out of step with the display.
use crate::App;
use std::time::Instant;

impl App {
    /// Each frame, before the history lays out: both histories' share of
    /// their glides, and another frame while either still moves.
    pub fn wheel_tick(&mut self) {
        let (now, px) = (Instant::now(), 1.0 / f64::from(self.scale));
        let step = self.wheel.tick(now, px);
        if step != 0.0 {
            self.scroll_by(step);
        }
        let step = self.thread.as_mut().map_or(0.0, |t| t.wheel.tick(now, px));
        if step != 0.0 {
            self.scroll_thread_by(step as f32);
        }
        if self.wheel.active() || self.thread.as_ref().is_some_and(|t| t.wheel.active()) {
            self.need = true;
        }
    }
}
