#include "livekit/screen_audio.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <mutex>
#include <thread>
#include <vector>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <audioclient.h>
#include <audioclientactivationparams.h>
#include <mmdeviceapi.h>
#include <objidl.h>
#include <propidl.h>
#endif

#ifdef __linux__
#include <dlfcn.h>
#include <unistd.h>
#include <algorithm>
#include <cstdlib>
#include <deque>
#include <unordered_map>
#endif

namespace livekit_ffi {

namespace {
constexpr uint32_t kSampleRate = 48000;
constexpr uint32_t kChannels = 2;
constexpr size_t kFrameFrames = kSampleRate / 100;  // 480 frames = 10 ms
constexpr size_t kFrameSamples = kFrameFrames * kChannels;  // 960 int16 samples
}  // namespace

#ifdef _WIN32

namespace {

bool windows_supports_process_loopback() {
  using RtlGetVersionFn = LONG(WINAPI*)(OSVERSIONINFOEXW*);
  HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
  if (!ntdll) return false;
  auto rtl_get_version =
      reinterpret_cast<RtlGetVersionFn>(GetProcAddress(ntdll, "RtlGetVersion"));
  if (!rtl_get_version) return false;
  OSVERSIONINFOEXW info{};
  info.dwOSVersionInfoSize = sizeof(info);
  if (rtl_get_version(&info) != 0) return false;
  // Process loopback requires Windows 10 build 20348 or newer (including Windows 11).
  return info.dwMajorVersion > 10 ||
         (info.dwMajorVersion == 10 && info.dwBuildNumber >= 20348);
}

DWORD resolve_target_window_pid(uint64_t window_id) {
  HWND hwnd = reinterpret_cast<HWND>(static_cast<uintptr_t>(window_id));
  if (!hwnd || !IsWindow(hwnd)) return 0;
  DWORD pid = 0;
  GetWindowThreadProcessId(hwnd, &pid);
  wchar_t cls[64] = {};
  if (GetClassNameW(hwnd, cls, 64) > 0 &&
      wcscmp(cls, L"ApplicationFrameWindow") == 0) {
    struct FindChild {
      DWORD host_pid;
      DWORD app_pid;
    } ctx{pid, 0};
    EnumChildWindows(
        hwnd,
        [](HWND child, LPARAM lp) -> BOOL {
          auto* c = reinterpret_cast<FindChild*>(lp);
          DWORD child_pid = 0;
          GetWindowThreadProcessId(child, &child_pid);
          if (child_pid != 0 && child_pid != c->host_pid) {
            c->app_pid = child_pid;
            return FALSE;
          }
          return TRUE;
        },
        reinterpret_cast<LPARAM>(&ctx));
    if (ctx.app_pid != 0) {
      pid = ctx.app_pid;
    }
  }
  return pid;
}

class LoopbackActivationHandler final
    : public IActivateAudioInterfaceCompletionHandler,
      public IAgileObject {
 public:
  LoopbackActivationHandler()
      : ref_count_(1),
        done_event_(CreateEventW(nullptr, TRUE, FALSE, nullptr)),
        activate_hr_(E_FAIL),
        audio_client_(nullptr) {}

  ~LoopbackActivationHandler() {
    if (audio_client_) audio_client_->Release();
    if (done_event_) CloseHandle(done_event_);
  }

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    if (riid == __uuidof(IUnknown) ||
        riid == __uuidof(IActivateAudioInterfaceCompletionHandler)) {
      *ppv = static_cast<IActivateAudioInterfaceCompletionHandler*>(this);
      AddRef();
      return S_OK;
    }
    if (riid == __uuidof(IAgileObject)) {
      *ppv = static_cast<IAgileObject*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }

  ULONG STDMETHODCALLTYPE AddRef() override {
    return static_cast<ULONG>(ref_count_.fetch_add(1, std::memory_order_relaxed) + 1);
  }

  ULONG STDMETHODCALLTYPE Release() override {
    ULONG count =
        static_cast<ULONG>(ref_count_.fetch_sub(1, std::memory_order_acq_rel) - 1);
    if (count == 0) delete this;
    return count;
  }

  HRESULT STDMETHODCALLTYPE
  ActivateCompleted(IActivateAudioInterfaceAsyncOperation* operation) override {
    HRESULT hr_result = E_FAIL;
    IUnknown* punk = nullptr;
    HRESULT hr = operation ? operation->GetActivateResult(&hr_result, &punk) : E_POINTER;
    if (SUCCEEDED(hr) && SUCCEEDED(hr_result) && punk) {
      IAudioClient* client = nullptr;
      hr_result = punk->QueryInterface(__uuidof(IAudioClient),
                                       reinterpret_cast<void**>(&client));
      if (SUCCEEDED(hr_result)) {
        audio_client_ = client;
      }
      punk->Release();
    } else if (FAILED(hr)) {
      hr_result = hr;
    }
    activate_hr_ = hr_result;
    if (done_event_) SetEvent(done_event_);
    return S_OK;
  }

  bool wait_for_client(DWORD timeout_ms, IAudioClient** out_client) {
    if (!done_event_) return false;
    if (WaitForSingleObject(done_event_, timeout_ms) != WAIT_OBJECT_0) {
      return false;
    }
    if (FAILED(activate_hr_) || !audio_client_) return false;
    audio_client_->AddRef();
    *out_client = audio_client_;
    return true;
  }

 private:
  std::atomic<long> ref_count_;
  HANDLE done_event_;
  HRESULT activate_hr_;
  IAudioClient* audio_client_;
};

}  // namespace

struct ScreenAudioCapturer::Impl {
  HANDLE stop_event = nullptr;
  HANDLE ready_event = nullptr;
  std::atomic<bool> init_ok{false};
  std::atomic<bool> stopping{false};
  std::thread worker;
  rust::Box<ScreenAudioCallbackWrapper> callback;

  explicit Impl(rust::Box<ScreenAudioCallbackWrapper> cb)
      : callback(std::move(cb)) {}

  ~Impl() { stop(); }

  bool start(uint64_t window_id, bool include_window_only) {
    stop_event = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    ready_event = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    if (!stop_event || !ready_event) return false;

    DWORD self_pid = GetCurrentProcessId();
    DWORD target_pid = self_pid;
    PROCESS_LOOPBACK_MODE mode = PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE;
    if (include_window_only && window_id != 0) {
      DWORD win_pid = resolve_target_window_pid(window_id);
      if (win_pid != 0 && win_pid != self_pid) {
        target_pid = win_pid;
        mode = PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;
      }
    }

    worker = std::thread([this, target_pid, mode]() { run(target_pid, mode); });
    WaitForSingleObject(ready_event, 5000);
    if (!init_ok.load(std::memory_order_acquire)) {
      stop();
      return false;
    }
    return true;
  }

  void stop() {
    if (!stopping.exchange(true, std::memory_order_acq_rel)) {
      if (stop_event) SetEvent(stop_event);
    }
    if (worker.joinable()) {
      worker.join();
    }
    if (stop_event) {
      CloseHandle(stop_event);
      stop_event = nullptr;
    }
    if (ready_event) {
      CloseHandle(ready_event);
      ready_event = nullptr;
    }
  }

  void run(DWORD target_pid, PROCESS_LOOPBACK_MODE mode) {
    HRESULT co_hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    bool co_init = SUCCEEDED(co_hr);

    IAudioClient* audio_client = nullptr;
    IAudioCaptureClient* capture_client = nullptr;
    HANDLE sample_event = nullptr;

    do {
      AUDIOCLIENT_ACTIVATION_PARAMS params{};
      params.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
      params.ProcessLoopbackParams.TargetProcessId = target_pid;
      params.ProcessLoopbackParams.ProcessLoopbackMode = mode;

      PROPVARIANT activate_params{};
      activate_params.vt = VT_BLOB;
      activate_params.blob.cbSize = sizeof(params);
      activate_params.blob.pBlobData = reinterpret_cast<BYTE*>(&params);

      auto* handler = new LoopbackActivationHandler();
      IActivateAudioInterfaceAsyncOperation* async_op = nullptr;
      HRESULT hr = ActivateAudioInterfaceAsync(
          VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
          __uuidof(IAudioClient),
          &activate_params,
          handler,
          &async_op);
      if (FAILED(hr)) {
        handler->Release();
        break;
      }
      bool got_client = handler->wait_for_client(4000, &audio_client);
      if (async_op) async_op->Release();
      handler->Release();
      if (!got_client || !audio_client) break;

      WAVEFORMATEX fmt{};
      fmt.wFormatTag = WAVE_FORMAT_PCM;
      fmt.nChannels = static_cast<WORD>(kChannels);
      fmt.nSamplesPerSec = kSampleRate;
      fmt.wBitsPerSample = 16;
      fmt.nBlockAlign = static_cast<WORD>(kChannels * sizeof(int16_t));
      fmt.nAvgBytesPerSec = kSampleRate * fmt.nBlockAlign;

      DWORD flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
      hr = audio_client->Initialize(
          AUDCLNT_SHAREMODE_SHARED, flags, 200000, 0, &fmt, nullptr);
      if (FAILED(hr)) {
        flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
                 AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        hr = audio_client->Initialize(
            AUDCLNT_SHAREMODE_SHARED, flags, 200000, 0, &fmt, nullptr);
      }
      if (FAILED(hr)) break;

      sample_event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
      if (!sample_event) break;
      if (FAILED(audio_client->SetEventHandle(sample_event))) break;

      hr = audio_client->GetService(__uuidof(IAudioCaptureClient),
                                    reinterpret_cast<void**>(&capture_client));
      if (FAILED(hr) || !capture_client) break;

      if (FAILED(audio_client->Start())) break;

      init_ok.store(true, std::memory_order_release);
      SetEvent(ready_event);

      std::vector<int16_t> accum;
      accum.reserve(kFrameSamples * 4);
      const std::vector<int16_t> silence(kFrameSamples, 0);
      HANDLE handles[2] = {stop_event, sample_event};

      while (!stopping.load(std::memory_order_acquire)) {
        DWORD wait = WaitForMultipleObjects(2, handles, FALSE, 20);
        if (wait == WAIT_OBJECT_0) {
          break;
        }
        if (wait == WAIT_TIMEOUT) {
          if (accum.size() < kFrameSamples) {
            callback->on_audio_frame(
                rust::Slice<const int16_t>(silence.data(), silence.size()),
                kSampleRate,
                kChannels);
          }
          continue;
        }
        if (wait != WAIT_OBJECT_0 + 1) {
          break;
        }

        UINT32 packet_frames = 0;
        while (SUCCEEDED(capture_client->GetNextPacketSize(&packet_frames)) &&
               packet_frames > 0) {
          BYTE* data = nullptr;
          UINT32 num_frames = 0;
          DWORD buf_flags = 0;
          HRESULT get_hr = capture_client->GetBuffer(
              &data, &num_frames, &buf_flags, nullptr, nullptr);
          if (FAILED(get_hr)) break;

          size_t sample_count = static_cast<size_t>(num_frames) * kChannels;
          if ((buf_flags & AUDCLNT_BUFFERFLAGS_SILENT) != 0 || !data) {
            accum.insert(accum.end(), sample_count, 0);
          } else {
            const auto* pcm = reinterpret_cast<const int16_t*>(data);
            accum.insert(accum.end(), pcm, pcm + sample_count);
          }
          capture_client->ReleaseBuffer(num_frames);

          size_t offset = 0;
          while (accum.size() - offset >= kFrameSamples) {
            callback->on_audio_frame(
                rust::Slice<const int16_t>(accum.data() + offset, kFrameSamples),
                kSampleRate,
                kChannels);
            offset += kFrameSamples;
          }
          if (offset > 0) {
            accum.erase(accum.begin(), accum.begin() + static_cast<ptrdiff_t>(offset));
          }
        }
      }

      audio_client->Stop();
    } while (false);

    if (!init_ok.load(std::memory_order_acquire) && ready_event) {
      SetEvent(ready_event);
    }
    if (capture_client) capture_client->Release();
    if (audio_client) audio_client->Release();
    if (sample_event) CloseHandle(sample_event);
    if (co_init) CoUninitialize();
  }
};

bool supports_screen_audio() {
  return windows_supports_process_loopback();
}

#elif defined(__linux__)

namespace {

// Minimal ABI-stable libpulse.so.0 declarations (frozen C ABI across
// PulseAudio and pipewire-pulse).
constexpr unsigned int kPaChannelsMax = 32;
constexpr int kPaSampleS16Le = 3;
constexpr int kPaContextReady = 4;
constexpr int kPaContextFailed = 5;
constexpr int kPaContextTerminated = 6;
constexpr int kPaStreamAdjustLatency = 0x2000;
constexpr unsigned int kPaSubMaskSinkInput = 0x0004U;
constexpr unsigned int kPaSubEventFacilityMask = 0x000FU;
constexpr unsigned int kPaSubEventSinkInput = 0x0002U;
constexpr unsigned int kPaSubEventTypeMask = 0x0030U;
constexpr unsigned int kPaSubEventRemove = 0x0020U;

struct pa_threaded_mainloop;
struct pa_mainloop_api;
struct pa_context;
struct pa_stream;
struct pa_operation;
struct pa_proplist;

struct pa_sample_spec {
  int format;
  uint32_t rate;
  uint8_t channels;
};

struct pa_channel_map {
  uint8_t channels;
  int map[kPaChannelsMax];
};

struct pa_cvolume {
  uint8_t channels;
  uint32_t values[kPaChannelsMax];
};

struct pa_buffer_attr {
  uint32_t maxlength;
  uint32_t tlength;
  uint32_t prebuf;
  uint32_t minreq;
  uint32_t fragsize;
};

struct pa_sink_input_info {
  uint32_t index;
  const char* name;
  uint32_t owner_module;
  uint32_t client;
  uint32_t sink;
  pa_sample_spec sample_spec;
  pa_channel_map channel_map;
  pa_cvolume volume;
  uint64_t buffer_usec;
  uint64_t sink_usec;
  const char* resample_method;
  const char* driver;
  int mute;
  pa_proplist* proplist;
  int corked;
  int has_volume;
  int volume_writable;
  void* format;
};

using pa_context_notify_cb_t = void (*)(pa_context*, void*);
using pa_context_subscribe_cb_t = void (*)(pa_context*, unsigned int, uint32_t, void*);
using pa_sink_input_info_cb_t = void (*)(pa_context*, const pa_sink_input_info*, int, void*);
using pa_stream_request_cb_t = void (*)(pa_stream*, size_t, void*);

struct PulseApi {
  void* lib = nullptr;
  pa_threaded_mainloop* (*mainloop_new)() = nullptr;
  void (*mainloop_free)(pa_threaded_mainloop*) = nullptr;
  int (*mainloop_start)(pa_threaded_mainloop*) = nullptr;
  void (*mainloop_stop)(pa_threaded_mainloop*) = nullptr;
  void (*mainloop_lock)(pa_threaded_mainloop*) = nullptr;
  void (*mainloop_unlock)(pa_threaded_mainloop*) = nullptr;
  void (*mainloop_wait)(pa_threaded_mainloop*) = nullptr;
  void (*mainloop_signal)(pa_threaded_mainloop*, int) = nullptr;
  pa_mainloop_api* (*mainloop_get_api)(pa_threaded_mainloop*) = nullptr;

  pa_context* (*context_new)(pa_mainloop_api*, const char*) = nullptr;
  void (*context_unref)(pa_context*) = nullptr;
  int (*context_connect)(pa_context*, const char*, int, const void*) = nullptr;
  void (*context_disconnect)(pa_context*) = nullptr;
  int (*context_get_state)(const pa_context*) = nullptr;
  void (*context_set_state_callback)(pa_context*, pa_context_notify_cb_t, void*) = nullptr;
  void (*context_set_subscribe_callback)(pa_context*, pa_context_subscribe_cb_t, void*) = nullptr;
  pa_operation* (*context_subscribe)(pa_context*, unsigned int, void*, void*) = nullptr;
  pa_operation* (*context_get_sink_input_info_list)(pa_context*, pa_sink_input_info_cb_t, void*) = nullptr;
  pa_operation* (*context_get_sink_input_info)(pa_context*, uint32_t, pa_sink_input_info_cb_t, void*) = nullptr;

  pa_stream* (*stream_new)(pa_context*, const char*, const pa_sample_spec*, const pa_channel_map*) = nullptr;
  void (*stream_unref)(pa_stream*) = nullptr;
  int (*stream_set_monitor_stream)(pa_stream*, uint32_t) = nullptr;
  void (*stream_set_read_callback)(pa_stream*, pa_stream_request_cb_t, void*) = nullptr;
  int (*stream_connect_record)(pa_stream*, const char*, const pa_buffer_attr*, int) = nullptr;
  int (*stream_disconnect)(pa_stream*) = nullptr;
  int (*stream_peek)(pa_stream*, const void**, size_t*) = nullptr;
  int (*stream_drop)(pa_stream*) = nullptr;

  const char* (*proplist_gets)(const pa_proplist*, const char*) = nullptr;
  void (*operation_unref)(pa_operation*) = nullptr;

  bool load() {
    lib = dlopen("libpulse.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return false;
    auto sym = [this](auto& fn, const char* name) -> bool {
      fn = reinterpret_cast<std::decay_t<decltype(fn)>>(dlsym(lib, name));
      return fn != nullptr;
    };
    return sym(mainloop_new, "pa_threaded_mainloop_new") &&
           sym(mainloop_free, "pa_threaded_mainloop_free") &&
           sym(mainloop_start, "pa_threaded_mainloop_start") &&
           sym(mainloop_stop, "pa_threaded_mainloop_stop") &&
           sym(mainloop_lock, "pa_threaded_mainloop_lock") &&
           sym(mainloop_unlock, "pa_threaded_mainloop_unlock") &&
           sym(mainloop_wait, "pa_threaded_mainloop_wait") &&
           sym(mainloop_signal, "pa_threaded_mainloop_signal") &&
           sym(mainloop_get_api, "pa_threaded_mainloop_get_api") &&
           sym(context_new, "pa_context_new") &&
           sym(context_unref, "pa_context_unref") &&
           sym(context_connect, "pa_context_connect") &&
           sym(context_disconnect, "pa_context_disconnect") &&
           sym(context_get_state, "pa_context_get_state") &&
           sym(context_set_state_callback, "pa_context_set_state_callback") &&
           sym(context_set_subscribe_callback, "pa_context_set_subscribe_callback") &&
           sym(context_subscribe, "pa_context_subscribe") &&
           sym(context_get_sink_input_info_list, "pa_context_get_sink_input_info_list") &&
           sym(context_get_sink_input_info, "pa_context_get_sink_input_info") &&
           sym(stream_new, "pa_stream_new") &&
           sym(stream_unref, "pa_stream_unref") &&
           sym(stream_set_monitor_stream, "pa_stream_set_monitor_stream") &&
           sym(stream_set_read_callback, "pa_stream_set_read_callback") &&
           sym(stream_connect_record, "pa_stream_connect_record") &&
           sym(stream_disconnect, "pa_stream_disconnect") &&
           sym(stream_peek, "pa_stream_peek") &&
           sym(stream_drop, "pa_stream_drop") &&
           sym(proplist_gets, "pa_proplist_gets") &&
           sym(operation_unref, "pa_operation_unref");
  }

  ~PulseApi() {
    if (lib) dlclose(lib);
  }
};

struct MonitorStream {
  uint32_t sink_input_index = 0;
  pa_stream* stream = nullptr;
  std::deque<int16_t> samples;
};

}  // namespace

struct ScreenAudioCapturer::Impl {
  PulseApi pa;
  pa_threaded_mainloop* loop = nullptr;
  pa_context* ctx = nullptr;
  pid_t self_pid = 0;
  std::atomic<bool> stopping{false};
  std::mutex streams_mu;
  std::unordered_map<uint32_t, std::unique_ptr<MonitorStream>> streams;
  std::thread mixer;
  rust::Box<ScreenAudioCallbackWrapper> callback;

  explicit Impl(rust::Box<ScreenAudioCallbackWrapper> cb)
      : self_pid(getpid()), callback(std::move(cb)) {}

  ~Impl() { stop(); }

  static void on_context_state(pa_context*, void* userdata) {
    auto* self = static_cast<Impl*>(userdata);
    self->pa.mainloop_signal(self->loop, 0);
  }

  static void on_stream_read(pa_stream* s, size_t, void* userdata) {
    auto* self = static_cast<Impl*>(userdata);
    const void* data = nullptr;
    size_t nbytes = 0;
    if (self->pa.stream_peek(s, &data, &nbytes) < 0) return;
    if (nbytes > 0) {
      std::lock_guard<std::mutex> lock(self->streams_mu);
      for (auto& [idx, entry] : self->streams) {
        if (entry->stream != s) continue;
        size_t count = nbytes / sizeof(int16_t);
        if (data) {
          const auto* pcm = static_cast<const int16_t*>(data);
          entry->samples.insert(entry->samples.end(), pcm, pcm + count);
        } else {
          entry->samples.insert(entry->samples.end(), count, 0);
        }
        // Cap per-stream buffer at ~100 ms to avoid latency buildup.
        constexpr size_t kMaxBuffered = kFrameSamples * 10;
        if (entry->samples.size() > kMaxBuffered) {
          entry->samples.erase(
              entry->samples.begin(),
              entry->samples.begin() +
                  static_cast<ptrdiff_t>(entry->samples.size() - kMaxBuffered));
        }
        break;
      }
    }
    if (nbytes > 0 || data) {
      self->pa.stream_drop(s);
    }
  }

  void attach_sink_input(const pa_sink_input_info* info) {
    if (!info || !info->proplist) return;
    const char* pid_str = pa.proplist_gets(info->proplist, "application.process.id");
    // Require a known non-self PID so Caper's own call playback is never echoed.
    if (!pid_str || !pid_str[0]) return;
    long pid = std::strtol(pid_str, nullptr, 10);
    if (pid <= 0 || static_cast<pid_t>(pid) == self_pid) return;

    {
      std::lock_guard<std::mutex> lock(streams_mu);
      if (streams.find(info->index) != streams.end()) return;
    }

    pa_sample_spec ss{};
    ss.format = kPaSampleS16Le;
    ss.rate = kSampleRate;
    ss.channels = static_cast<uint8_t>(kChannels);
    pa_stream* stream = pa.stream_new(ctx, "caper-screen-audio", &ss, nullptr);
    if (!stream) return;
    if (pa.stream_set_monitor_stream(stream, info->index) < 0) {
      pa.stream_unref(stream);
      return;
    }

    auto entry = std::make_unique<MonitorStream>();
    entry->sink_input_index = info->index;
    entry->stream = stream;
    {
      std::lock_guard<std::mutex> lock(streams_mu);
      streams[info->index] = std::move(entry);
    }

    pa.stream_set_read_callback(stream, &Impl::on_stream_read, this);
    pa_buffer_attr attr{};
    attr.maxlength = static_cast<uint32_t>(-1);
    attr.tlength = static_cast<uint32_t>(-1);
    attr.prebuf = static_cast<uint32_t>(-1);
    attr.minreq = static_cast<uint32_t>(-1);
    attr.fragsize = static_cast<uint32_t>(kFrameSamples * sizeof(int16_t));
    if (pa.stream_connect_record(stream, nullptr, &attr, kPaStreamAdjustLatency) < 0) {
      std::lock_guard<std::mutex> lock(streams_mu);
      streams.erase(info->index);
      pa.stream_unref(stream);
    }
  }

  void detach_sink_input(uint32_t index) {
    pa_stream* stream = nullptr;
    {
      std::lock_guard<std::mutex> lock(streams_mu);
      auto it = streams.find(index);
      if (it == streams.end()) return;
      stream = it->second->stream;
      streams.erase(it);
    }
    if (stream) {
      pa.stream_set_read_callback(stream, nullptr, nullptr);
      pa.stream_disconnect(stream);
      pa.stream_unref(stream);
    }
  }

  static void on_sink_input_info(pa_context*, const pa_sink_input_info* info, int eol, void* userdata) {
    auto* self = static_cast<Impl*>(userdata);
    if (eol != 0 || !info) return;
    self->attach_sink_input(info);
  }

  static void on_subscribe(pa_context*, unsigned int event, uint32_t idx, void* userdata) {
    auto* self = static_cast<Impl*>(userdata);
    if ((event & kPaSubEventFacilityMask) != kPaSubEventSinkInput) return;
    unsigned int kind = event & kPaSubEventTypeMask;
    if (kind == kPaSubEventRemove) {
      self->detach_sink_input(idx);
    } else {
      if (pa_operation* op = self->pa.context_get_sink_input_info(
              self->ctx, idx, &Impl::on_sink_input_info, self)) {
        self->pa.operation_unref(op);
      }
    }
  }

  bool start(uint64_t, bool) {
    if (!pa.load()) return false;
    loop = pa.mainloop_new();
    if (!loop) return false;
    ctx = pa.context_new(pa.mainloop_get_api(loop), "Caper");
    if (!ctx) {
      pa.mainloop_free(loop);
      loop = nullptr;
      return false;
    }
    pa.context_set_state_callback(ctx, &Impl::on_context_state, this);
    if (pa.context_connect(ctx, nullptr, 0, nullptr) < 0) {
      pa.context_unref(ctx);
      pa.mainloop_free(loop);
      ctx = nullptr;
      loop = nullptr;
      return false;
    }
    if (pa.mainloop_start(loop) < 0) {
      pa.context_disconnect(ctx);
      pa.context_unref(ctx);
      pa.mainloop_free(loop);
      ctx = nullptr;
      loop = nullptr;
      return false;
    }

    pa.mainloop_lock(loop);
    bool ready = false;
    for (;;) {
      int st = pa.context_get_state(ctx);
      if (st == kPaContextReady) {
        ready = true;
        break;
      }
      if (st == kPaContextFailed || st == kPaContextTerminated) {
        break;
      }
      pa.mainloop_wait(loop);
    }
    if (ready) {
      pa.context_set_subscribe_callback(ctx, &Impl::on_subscribe, this);
      if (pa_operation* op = pa.context_subscribe(ctx, kPaSubMaskSinkInput, nullptr, nullptr)) {
        pa.operation_unref(op);
      }
      if (pa_operation* op =
              pa.context_get_sink_input_info_list(ctx, &Impl::on_sink_input_info, this)) {
        pa.operation_unref(op);
      }
    }
    pa.mainloop_unlock(loop);

    if (!ready) {
      stop();
      return false;
    }

    mixer = std::thread([this]() { run_mixer(); });
    return true;
  }

  void run_mixer() {
    std::vector<int32_t> mix(kFrameSamples, 0);
    std::vector<int16_t> out(kFrameSamples, 0);
    auto next_tick = std::chrono::steady_clock::now();
    while (!stopping.load(std::memory_order_acquire)) {
      next_tick += std::chrono::milliseconds(10);
      std::fill(mix.begin(), mix.end(), 0);
      {
        std::lock_guard<std::mutex> lock(streams_mu);
        for (auto& [idx, entry] : streams) {
          size_t avail = std::min(entry->samples.size(), kFrameSamples);
          for (size_t i = 0; i < avail; ++i) {
            mix[i] += entry->samples[i];
          }
          if (avail > 0) {
            entry->samples.erase(entry->samples.begin(),
                                 entry->samples.begin() + static_cast<ptrdiff_t>(avail));
          }
        }
      }
      for (size_t i = 0; i < kFrameSamples; ++i) {
        out[i] = static_cast<int16_t>(std::clamp(mix[i], -32768, 32767));
      }
      callback->on_audio_frame(
          rust::Slice<const int16_t>(out.data(), out.size()), kSampleRate, kChannels);
      std::this_thread::sleep_until(next_tick);
    }
  }

  void stop() {
    stopping.store(true, std::memory_order_release);
    if (mixer.joinable()) {
      mixer.join();
    }
    if (loop) {
      pa.mainloop_lock(loop);
      std::vector<pa_stream*> to_close;
      {
        std::lock_guard<std::mutex> lock(streams_mu);
        for (auto& [idx, entry] : streams) {
          if (entry->stream) to_close.push_back(entry->stream);
        }
        streams.clear();
      }
      for (pa_stream* s : to_close) {
        pa.stream_set_read_callback(s, nullptr, nullptr);
        pa.stream_disconnect(s);
        pa.stream_unref(s);
      }
      if (ctx) {
        pa.context_set_subscribe_callback(ctx, nullptr, nullptr);
        pa.context_set_state_callback(ctx, nullptr, nullptr);
        pa.context_disconnect(ctx);
        pa.context_unref(ctx);
        ctx = nullptr;
      }
      pa.mainloop_unlock(loop);
      pa.mainloop_stop(loop);
      pa.mainloop_free(loop);
      loop = nullptr;
    }
  }
};

bool supports_screen_audio() {
  void* lib = dlopen("libpulse.so.0", RTLD_LAZY | RTLD_LOCAL);
  if (!lib) return false;
  bool ok = dlsym(lib, "pa_stream_set_monitor_stream") != nullptr;
  dlclose(lib);
  return ok;
}

#else

struct ScreenAudioCapturer::Impl {
  explicit Impl(rust::Box<ScreenAudioCallbackWrapper>) {}
  bool start(uint64_t, bool) { return false; }
  void stop() {}
};

bool supports_screen_audio() {
  return false;
}

#endif

ScreenAudioCapturer::ScreenAudioCapturer(std::unique_ptr<Impl> impl)
    : impl_(std::move(impl)) {}

ScreenAudioCapturer::~ScreenAudioCapturer() {
  stop();
}

void ScreenAudioCapturer::stop() {
  if (impl_) {
    impl_->stop();
  }
}

std::unique_ptr<ScreenAudioCapturer> new_screen_audio_capturer(
    uint64_t window_id,
    bool include_window_only,
    rust::Box<ScreenAudioCallbackWrapper> callback) {
  auto impl = std::make_unique<ScreenAudioCapturer::Impl>(std::move(callback));
  if (!impl->start(window_id, include_window_only)) {
    return nullptr;
  }
  return std::make_unique<ScreenAudioCapturer>(std::move(impl));
}

}  // namespace livekit_ffi
