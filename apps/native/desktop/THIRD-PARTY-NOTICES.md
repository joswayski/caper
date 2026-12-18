# Third-party software

## Twemoji / emoji picker data

The embedded emoji sprite sheets use Twemoji graphics © Twitter, Inc. and other
contributors under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/).
Picker names and keywords are derived from emoji-picker-react under the MIT
license. Full source notices are maintained in `shared/emoji/NOTICE.txt`,
`shared/emoji/PACKAGE-LICENSE.txt`, and `shared/emoji/PICKER-LICENSE.txt`.

Caper Desktop is distributed with Rust dependencies listed exactly in `Cargo.lock`.
Their package metadata and license identifiers are available from crates.io and
the corresponding source repositories. The application does not bundle a browser,
WebView, or JavaScript runtime. Link preview video players use the operating
system's own web engine through wry (Apache-2.0 OR MIT): the installed
Microsoft Edge WebView2 Runtime on Windows, reached through Microsoft's
WebView2 SDK loader linked statically by webview2-com-sys (MIT; the loader
under Microsoft's WebView2 SDK license), and the system WebKitGTK on Linux,
used only by the separate `caper-web-player` helper through the gtk-rs and
webkit2gtk-rs bindings (MIT). It statically links the verified Google WebRTC
archive distributed by LiveKit, without using LiveKit rooms or servers. The
unchanged `libwebrtc-LICENSE.md` and `webrtc-sys-NOTICE.md` accompany both
desktop packages.

Principal UI/network dependencies are gtk4-rs (MIT) on Linux, windows-rs (MIT
OR Apache-2.0) on Windows, resvg (Apache-2.0 OR MIT), reqwest (MIT OR
Apache-2.0), tungstenite (MIT OR Apache-2.0), and keyring (MIT OR Apache-2.0).

## Attachments

Attachment images are decoded with the pure-Rust `image` crate codecs
(`png`, `zune-jpeg`, `image-webp`, `gif`, `tiff`, BMP; MIT OR Apache-2.0,
zune-jpeg also Zlib) and encoded with `png` (MIT OR Apache-2.0),
`jpeg-encoder` ((MIT OR Apache-2.0) AND IJG: this software is based in part
on the work of the Independent JPEG Group), WebP through
[libwebp](https://chromium.googlesource.com/webm/libwebp) 1.6.0
(BSD-3-Clause, Copyright (c) 2010, Google Inc.; with Google's additional
WebM patent grant), compiled from the source vendored in `libwebp-sys` 0.14.4
(MIT) and called through `webpx` 0.4.0 (MIT OR Apache-2.0), and AVIF through
[rav1e](https://github.com/xiph/rav1e) 0.8.1 (BSD-2-Clause, Copyright (c)
2017-2023, the rav1e contributors; with the Alliance for Open Media Patent
License 1.0) and `avif-serialize` 0.8.9 (BSD-3-Clause, Copyright (c) 2020,
Cloudflare, Inc.). Their full licence texts ship beside the app as
`libwebp-LICENSE.txt`, `rav1e-LICENSE.txt` and `avif-serialize-LICENSE.txt`. The
exact-palette indexed PNG writer and JPEG settings are adapted from Caper's
sibling project Captures (`joswayski/captures`, Apache-2.0). The file dialog
uses `rfd` (MIT). Edits drawn before sending are rasterised with `tiny-skia`
(BSD-3-Clause, through `resvg`) and text outlines read with `ab_glyph`
(Apache-2.0).

## Media helper on Windows (video compression, playback and AVIF/HEIC decoding)

The Windows package includes `caper-media.exe` (Apache-2.0, built from
`apps/native/media`), run by Caper as a separate program. It uses the
operating system's Media Foundation for H.264 and AAC, loads
`caper-codecs.dll`, and bundles two decoders.

`caper-codecs.dll` holds [FFmpeg](https://ffmpeg.org) 9.0.2's HEVC, VP9 and
VP8 decoders behind a small C API, licensed under the GNU LGPL version 2.1 or
later and built from pinned sources, with no GPL parts, by
[joswayski/ffmpeg-desktop](https://github.com/joswayski/ffmpeg-desktop)
(`./build.sh codecs-windows-x64`). `caper-media.exe` loads it at run time, so
it can be replaced with a modified build of the same API. Its licence texts,
the API's source (`caper_codecs.c`), the build recipe and `SOURCES.txt` with
the exact source links ship beside the app in `caper-codecs-licenses/`.

- [libde265](https://github.com/strukturag/libde265) 1.1.3 (HEVC), licensed
  under the GNU LGPL version 3, linked statically. Its source is in this
  repository at `apps/native/media/vendor/libde265`, with one change, to keep
  newer colour codes, described in its `CAPER-CHANGES.md`, and from which
  `caper-media.exe` can be rebuilt with a modified copy (`cargo build
  --package caper-media` in `apps/native/desktop`). Its licence texts ship
  beside the app as `LIBDE265-COPYING`.
- [rav1d](https://github.com/memorysafety/rav1d) 1.1.0 (AV1), the Rust port of
  dav1d, BSD-2-Clause, Copyright (c) 2018-2019 VideoLAN and dav1d authors,
  2023-2024 VideoLAN, dav1d authors and Internet Security Research Group. Its
  licence ships beside the app as `RAV1D-COPYING`.

## FFmpeg on Linux (video compression, playback and AVIF/HEIC decoding)

The Linux packages include a separate `ffmpeg` executable: a static, trimmed
[FFmpeg](https://ffmpeg.org) 9.0.2 with [x264](https://code.videolan.org/videolan/x264),
[dav1d](https://code.videolan.org/videolan/dav1d) 1.5.4 and
[zimg](https://github.com/sekrit-twc/zimg) 3.0.6, built from pinned sources by
[joswayski/ffmpeg-desktop](https://github.com/joswayski/ffmpeg-desktop). Because it includes x264 it is licensed under the
GNU GPL version 2 or later; Caper runs it as a separate program over pipes and
does not link it. Its licence texts (`FFmpeg-COPYING.GPLv2`,
`FFmpeg-LICENSE.md`, `x264-COPYING`, `dav1d-COPYING` (BSD-2-Clause),
`zimg-COPYING` (WTFPL)), the exact source links and the build recipe ship
beside it in `ffmpeg-licenses/`.

## Native audio

The bundled DPDFNet-8 HR model is the same Apache-2.0 asset used by the web
client (`DPDFNET-LICENSE`). Caper runs it with its own engine
(`apps/native/denoise`, Apache-2.0); no ONNX Runtime ships. The pure-Rust RNNoise fallback, nnnoiseless 0.5.2, uses
BSD-3-Clause (`nnnoiseless-COPYING.md`) and includes rustfft
(MIT OR Apache-2.0). Native effects playback uses rodio and CPAL
(MIT OR Apache-2.0) with the existing Caper WAV assets.

## Lucide icons

The bundled vectors are exported from the web client's pinned lucide-react
0.468.0 package by `scripts/native-icons.mjs`. They render locally through resvg; no browser or JavaScript runtime is used by the application.

ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

## Invitation artwork

Twemoji graphics © Twitter, Inc. and other contributors, licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Sources: https://github.com/twitter/twemoji and https://github.com/jdecked/twemoji.
The incoming-envelope illustration is Twemoji 15.0.0 from `@twemoji/svg` 15.0.0,
rasterized directly from `1f4e8.svg` as a 64×64 RGBA PNG with `rsvg-convert`.
Desktop embeds the canonical `apps/web/public/images/invitation/1f4e8.png`
directly; it does not rely on a system emoji font.
