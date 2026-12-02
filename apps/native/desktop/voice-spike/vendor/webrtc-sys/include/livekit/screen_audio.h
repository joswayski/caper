#pragma once

#include <cstdint>
#include <memory>

#include "rust/cxx.h"

namespace livekit_ffi {
class ScreenAudioCapturer;
struct ScreenAudioCallbackWrapper;
}  // namespace livekit_ffi

#include "webrtc-sys/src/screen_audio.rs.h"

namespace livekit_ffi {

class ScreenAudioCapturer {
 public:
  struct Impl;

  explicit ScreenAudioCapturer(std::unique_ptr<Impl> impl);
  ~ScreenAudioCapturer();

  void stop();

 private:
  std::unique_ptr<Impl> impl_;
};

bool supports_screen_audio();

std::unique_ptr<ScreenAudioCapturer> new_screen_audio_capturer(
    uint64_t window_id,
    bool include_window_only,
    rust::Box<ScreenAudioCallbackWrapper> callback);

}  // namespace livekit_ffi
