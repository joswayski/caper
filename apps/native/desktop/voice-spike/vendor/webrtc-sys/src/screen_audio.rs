use crate::impl_thread_safety;

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/screen_audio.h");

        type ScreenAudioCapturer;

        fn supports_screen_audio() -> bool;
        fn new_screen_audio_capturer(
            window_id: u64,
            include_window_only: bool,
            callback: Box<ScreenAudioCallbackWrapper>,
        ) -> UniquePtr<ScreenAudioCapturer>;
        fn stop(self: Pin<&mut ScreenAudioCapturer>);
    }

    extern "Rust" {
        type ScreenAudioCallbackWrapper;

        fn on_audio_frame(
            self: &mut ScreenAudioCallbackWrapper,
            samples: &[i16],
            sample_rate: u32,
            num_channels: u32,
        );
    }
}

impl_thread_safety!(ffi::ScreenAudioCapturer, Send + Sync);

pub trait ScreenAudioCallback: Send {
    fn on_audio_frame(&mut self, samples: &[i16], sample_rate: u32, num_channels: u32);
}

pub struct ScreenAudioCallbackWrapper {
    callback: Box<dyn ScreenAudioCallback>,
}

impl ScreenAudioCallbackWrapper {
    pub fn new(callback: Box<dyn ScreenAudioCallback>) -> Self {
        Self { callback }
    }

    fn on_audio_frame(&mut self, samples: &[i16], sample_rate: u32, num_channels: u32) {
        self.callback
            .on_audio_frame(samples, sample_rate, num_channels);
    }
}
