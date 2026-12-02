/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "livekit/desktop_capturer.h"

#include "modules/desktop_capture/desktop_capture_options.h"

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <dwmapi.h>
#include <algorithm>
#include <cstring>
#include <string>
#endif

using SourceList = webrtc::DesktopCapturer::SourceList;

namespace livekit_ffi {

std::unique_ptr<DesktopCapturer> new_desktop_capturer(
    DesktopCapturerOptions options) {
  webrtc::DesktopCaptureOptions webrtc_options =
      webrtc::DesktopCaptureOptions::CreateDefault();
#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
  webrtc_options.set_allow_sck_capturer(true);
  webrtc_options.set_allow_sck_system_picker(options.allow_sck_system_picker);
#endif /* defined(WEBRTC_MAC) && !defined(WEBRTC_IOS) */
#ifdef _WIN64
  switch (options.source_type) {
    case SourceType::Screen:
      webrtc_options.set_allow_wgc_screen_capturer(true);
      break;
    case SourceType::Window:
      webrtc_options.set_allow_wgc_window_capturer(true);
      // https://github.com/webrtc-sdk/webrtc/blob/m137_release/modules/desktop_capture/desktop_capture_options.h#L133-L142
      webrtc_options.set_enumerate_current_process_windows(false);
      break;
    default:
      break;
  }
  webrtc_options.set_allow_directx_capturer(true);
#endif /* _WIN64 */
#ifdef WEBRTC_USE_PIPEWIRE
  webrtc_options.set_allow_pipewire(true);
#endif /* WEBRTC_USE_PIPEWIRE */

  // prefer_cursor_embedded indicate that the capturer should try to include the
  // cursor in the frame
  webrtc_options.set_prefer_cursor_embedded(options.include_cursor);

  std::unique_ptr<webrtc::DesktopCapturer> capturer = nullptr;
  switch (options.source_type) {
    case SourceType::Window:
      capturer = webrtc::DesktopCapturer::CreateWindowCapturer(webrtc_options);
      break;
    case SourceType::Screen:
      capturer = webrtc::DesktopCapturer::CreateScreenCapturer(webrtc_options);
      break;
    case SourceType::Generic:
      capturer = webrtc::DesktopCapturer::CreateGenericCapturer(webrtc_options);
      break;
    default:
      return nullptr;
  }

  if (!capturer) {
    return nullptr;
  }
  return std::make_unique<DesktopCapturer>(std::move(capturer));
}

void DesktopCapturer::start(
    rust::Box<DesktopCapturerCallbackWrapper> callback) {
  this->callback = std::move(callback);
  capturer->Start(this);
}

void DesktopCapturer::OnCaptureResult(
    webrtc::DesktopCapturer::Result result,
    std::unique_ptr<webrtc::DesktopFrame> frame) {
  CaptureResult ret_result = CaptureResult::ErrorPermanent;
  switch (result) {
    case webrtc::DesktopCapturer::Result::SUCCESS:
      ret_result = CaptureResult::Success;
      break;
    case webrtc::DesktopCapturer::Result::ERROR_PERMANENT:
      ret_result = CaptureResult::ErrorPermanent;
      break;
    case webrtc::DesktopCapturer::Result::ERROR_TEMPORARY:
      ret_result = CaptureResult::ErrorTemporary;
      break;
    default:
      break;
  }
  if (callback) {
    (*callback)->on_capture_result(
        ret_result, std::make_unique<DesktopFrame>(std::move(frame)));
  }
}

rust::Vec<Source> DesktopCapturer::get_source_list() const {
  SourceList list{};
  bool res = capturer->GetSourceList(&list);
  rust::Vec<Source> source_list{};
  if (res) {
    for (auto& source : list) {
      source_list.push_back(Source{static_cast<uint64_t>(source.id),
                                   source.title, source.display_id});
    }
  }
  return source_list;
}

#ifdef _WIN32
namespace {

DWORD resolve_window_pid(HWND hwnd) {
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

std::string utf8_from_wide(const wchar_t* wide, int len) {
  if (!wide || len == 0) return {};
  int needed = WideCharToMultiByte(CP_UTF8, 0, wide, len, nullptr, 0, nullptr, nullptr);
  if (needed <= 0) return {};
  std::string out(static_cast<size_t>(needed), '\0');
  WideCharToMultiByte(CP_UTF8, 0, wide, len, out.data(), needed, nullptr, nullptr);
  while (!out.empty() && out.back() == '\0') out.pop_back();
  return out;
}

std::string window_app_name(HWND hwnd) {
  DWORD pid = resolve_window_pid(hwnd);
  if (pid == 0) return {};
  HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  if (!proc) return {};
  wchar_t path[MAX_PATH * 2] = {};
  DWORD size = static_cast<DWORD>(sizeof(path) / sizeof(path[0]));
  std::string name;
  if (QueryFullProcessImageNameW(proc, 0, path, &size) && size > 0) {
    std::wstring full(path, size);
    size_t slash = full.find_last_of(L"\\/");
    std::wstring base = (slash == std::wstring::npos) ? full : full.substr(slash + 1);
    if (base.size() > 4 && _wcsicmp(base.c_str() + base.size() - 4, L".exe") == 0) {
      base.resize(base.size() - 4);
    }
    name = utf8_from_wide(base.c_str(), static_cast<int>(base.size()));
    if (!name.empty() && name[0] >= 'a' && name[0] <= 'z') {
      name[0] = static_cast<char>(name[0] - ('a' - 'A'));
    }
  }
  CloseHandle(proc);
  return name;
}

}  // namespace
#endif

bool is_window_shareable(uint64_t id) {
#ifdef _WIN32
  HWND hwnd = reinterpret_cast<HWND>(static_cast<uintptr_t>(id));
  if (!hwnd || !IsWindow(hwnd) || !IsWindowVisible(hwnd)) {
    return false;
  }
  DWORD cloaked = 0;
  if (SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))) &&
      cloaked != 0) {
    return false;
  }
  wchar_t cls[96] = {};
  if (GetClassNameW(hwnd, cls, 96) > 0) {
    if (wcscmp(cls, L"Progman") == 0 || wcscmp(cls, L"WorkerW") == 0 ||
        wcscmp(cls, L"Shell_TrayWnd") == 0 ||
        wcscmp(cls, L"Shell_SecondaryTrayWnd") == 0 ||
        wcscmp(cls, L"Windows.UI.Core.CoreWindow") == 0) {
      return false;
    }
  }
  if (!IsIconic(hwnd)) {
    RECT rc{};
    if (!GetWindowRect(hwnd, &rc) || (rc.right - rc.left) < 40 ||
        (rc.bottom - rc.top) < 40) {
      return false;
    }
  }
  return true;
#else
  (void)id;
  return true;
#endif
}

SourcePreview capture_source_preview(SourceType source_type,
                                     uint64_t id,
                                     uint32_t max_width,
                                     uint32_t max_height) {
  SourcePreview out{0, 0, {}, "", false};
#ifdef _WIN32
  if (source_type != SourceType::Window || max_width < 2 || max_height < 2) {
    return out;
  }
  HWND hwnd = reinterpret_cast<HWND>(static_cast<uintptr_t>(id));
  if (!hwnd || !IsWindow(hwnd)) {
    return out;
  }
  std::string app = window_app_name(hwnd);
  if (IsIconic(hwnd)) {
    out.detail = app.empty() ? "Minimized" : (app + " \xC2\xB7 Minimized");
    return out;
  }
  out.detail = app;

  RECT rc{};
  if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &rc, sizeof(rc))) ||
      rc.right <= rc.left || rc.bottom <= rc.top) {
    if (!GetWindowRect(hwnd, &rc)) {
      return out;
    }
  }
  int src_w = rc.right - rc.left;
  int src_h = rc.bottom - rc.top;
  if (src_w < 2 || src_h < 2) {
    return out;
  }

  double scale = std::min(static_cast<double>(max_width) / src_w,
                          static_cast<double>(max_height) / src_h);
  if (scale > 1.0) scale = 1.0;
  int dst_w = std::max(2, static_cast<int>(src_w * scale));
  int dst_h = std::max(2, static_cast<int>(src_h * scale));

  HDC screen_dc = GetDC(nullptr);
  if (!screen_dc) return out;
  HDC src_dc = CreateCompatibleDC(screen_dc);
  HDC dst_dc = CreateCompatibleDC(screen_dc);
  if (!src_dc || !dst_dc) {
    if (src_dc) DeleteDC(src_dc);
    if (dst_dc) DeleteDC(dst_dc);
    ReleaseDC(nullptr, screen_dc);
    return out;
  }

  BITMAPINFO src_bi{};
  src_bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  src_bi.bmiHeader.biWidth = src_w;
  src_bi.bmiHeader.biHeight = -src_h;
  src_bi.bmiHeader.biPlanes = 1;
  src_bi.bmiHeader.biBitCount = 32;
  src_bi.bmiHeader.biCompression = BI_RGB;
  void* src_bits = nullptr;
  HBITMAP src_bmp = CreateDIBSection(src_dc, &src_bi, DIB_RGB_COLORS, &src_bits, nullptr, 0);

  BITMAPINFO dst_bi{};
  dst_bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  dst_bi.bmiHeader.biWidth = dst_w;
  dst_bi.bmiHeader.biHeight = -dst_h;
  dst_bi.bmiHeader.biPlanes = 1;
  dst_bi.bmiHeader.biBitCount = 32;
  dst_bi.bmiHeader.biCompression = BI_RGB;
  void* dst_bits = nullptr;
  HBITMAP dst_bmp = CreateDIBSection(dst_dc, &dst_bi, DIB_RGB_COLORS, &dst_bits, nullptr, 0);

  if (src_bmp && dst_bmp && src_bits && dst_bits) {
    HGDIOBJ old_src = SelectObject(src_dc, src_bmp);
    HGDIOBJ old_dst = SelectObject(dst_dc, dst_bmp);
    constexpr UINT kRenderFullContent = 0x00000002;
    BOOL ok = PrintWindow(hwnd, src_dc, kRenderFullContent);
    if (!ok) {
      ok = PrintWindow(hwnd, src_dc, 0);
    }
    if (ok) {
      SetStretchBltMode(dst_dc, HALFTONE);
      SetBrushOrgEx(dst_dc, 0, 0, nullptr);
      if (StretchBlt(dst_dc, 0, 0, dst_w, dst_h, src_dc, 0, 0, src_w, src_h, SRCCOPY)) {
        size_t bytes = static_cast<size_t>(dst_w) * static_cast<size_t>(dst_h) * 4;
        const auto* raw = static_cast<const uint8_t*>(dst_bits);
        out.pixels.reserve(bytes);
        bool any_nonzero = false;
        for (size_t i = 0; i < bytes; i += 4) {
          uint8_t b = raw[i];
          uint8_t g = raw[i + 1];
          uint8_t r = raw[i + 2];
          if ((b | g | r) != 0) any_nonzero = true;
          out.pixels.push_back(b);
          out.pixels.push_back(g);
          out.pixels.push_back(r);
          out.pixels.push_back(0xFF);
        }
        if (any_nonzero) {
          out.width = static_cast<uint32_t>(dst_w);
          out.height = static_cast<uint32_t>(dst_h);
          out.valid = true;
        } else {
          out.pixels.clear();
        }
      }
    }
    SelectObject(src_dc, old_src);
    SelectObject(dst_dc, old_dst);
  }

  if (src_bmp) DeleteObject(src_bmp);
  if (dst_bmp) DeleteObject(dst_bmp);
  DeleteDC(src_dc);
  DeleteDC(dst_dc);
  ReleaseDC(nullptr, screen_dc);
  return out;
#else
  (void)source_type;
  (void)id;
  (void)max_width;
  (void)max_height;
  return out;
#endif
}
}  // namespace livekit_ffi