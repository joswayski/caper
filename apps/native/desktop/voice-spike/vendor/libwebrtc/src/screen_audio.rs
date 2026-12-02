use cxx::UniquePtr;
use webrtc_sys::screen_audio::{self as sys_sa, ffi};

pub fn supports_screen_audio() -> bool {
    ffi::supports_screen_audio()
}

pub struct ScreenAudioCapturer {
    sys_handle: UniquePtr<ffi::ScreenAudioCapturer>,
}

impl ScreenAudioCapturer {
    pub fn start<F>(window_id: u64, include_window_only: bool, callback: F) -> Option<Self>
    where
        F: FnMut(&[i16], u32, u32) + Send + 'static,
    {
        struct ClosureCallback<F>(F);
        impl<F: FnMut(&[i16], u32, u32) + Send> sys_sa::ScreenAudioCallback for ClosureCallback<F> {
            fn on_audio_frame(&mut self, samples: &[i16], sample_rate: u32, num_channels: u32) {
                (self.0)(samples, sample_rate, num_channels);
            }
        }
        let wrapper = sys_sa::ScreenAudioCallbackWrapper::new(Box::new(ClosureCallback(callback)));
        let sys_handle =
            ffi::new_screen_audio_capturer(window_id, include_window_only, Box::new(wrapper));
        if sys_handle.is_null() {
            None
        } else {
            Some(Self { sys_handle })
        }
    }
}

impl Drop for ScreenAudioCapturer {
    fn drop(&mut self) {
        if let Some(pin) = self.sys_handle.as_mut() {
            pin.stop();
        }
    }
}
