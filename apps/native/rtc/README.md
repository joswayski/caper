# caper-rtc

Caper's own real-time media stack, written to replace libwebrtc in the native
clients. It speaks the same Cloudflare Realtime SFU/TURN contract as the
libwebrtc engine (see `docs/media.md`).

The Linux and Windows desktop clients can join calls on it through Settings →
Voice & audio → "Use Caper’s own voice engine". The switch is off by default,
and libwebrtc stays the default until the two engines have been compared on
real calls. It carries voice, screen shares with computer sound, and watched
shares, and uses the system default audio devices. macOS, iOS and Android do
not use it yet.

## What it is made of

| Piece | Module | Source |
|---|---|---|
| ICE, DTLS-SRTP, RTP/RTCP, NACK, TWCC bandwidth estimate, packetizers | `peer` | [str0m](https://crates.io/crates/str0m) (sans-IO) with aws-lc-rs crypto; the socket loop (app calls send at once; the thread wakes only for timers), per-MID loss and round-trip time from receiver reports, and offer/answer around Caper's contract are ours |
| STUN binding, TURN allocation over UDP and TCP | `stun`, `turn` | ours |
| Opus encode and decode, deep PLC, OSCE (LACE) | `audio` | libopus 1.6 through [opusic-c](https://crates.io/crates/opusic-c); bitrate, packet time and in-band FEC follow the link (`link_bitrate`, `report_loss`, `report_rtt`): Opus follows the bandwidth estimate down when a queue builds, and keeps its full rate in 20 ms packets under loss without one. DTX packets decode without the neural PLC. Ours |
| Jitter buffer, loss concealment, time stretching | `jitter`, `stretch` | ours; Opus PLC/FEC/DRED decode the missing audio |
| Echo cancellation (AEC3), noise suppression, gain control (AGC2) | `audio::VoiceProcessing` | [sonora](https://crates.io/crates/sonora), a Rust port of libwebrtc's audio processing |
| Screen-share video: VP8 out, VP8 or H.264 in | `video` | libvpx 1.17, built VP8-only, through a vendored copy of [shiguredo_libvpx](https://crates.io/crates/shiguredo_libvpx) in `vendor/` (symbols renamed, so it links beside libwebrtc's libvpx; its `Cargo.toml` lists Caper's changes), set up as libwebrtc sets VP8 up for screens; Cisco OpenH264 through [openh264](https://crates.io/crates/openh264) decodes H.264; [yuv](https://crates.io/crates/yuv) converts to BGRA. Keyframes only on request, bitrate from the bandwidth estimate. Software H.264 encoding took over a core at 1080p30, so it is not used |
| Computer sound | `audio::SoundEncoder` | libopus, 48 kHz stereo at 128 kbps |

The desktop session that drives it (`desktop/voice-spike/src/rtc_session.rs`)
runs echo cancellation first, then DPDFNet noise suppression, then gain control.

## Tests and benches

`cargo test -p caper-rtc` runs the unit tests and a two-peer loopback call.
libvpx builds from a checksum-pinned release tarball, which needs curl, nasm,
libclang (`LIBCLANG_PATH`) and rustup's `llvm-tools`.
`tests/turn_relay.rs` needs a TURN server and is ignored by default; its header
says how to run it.

The examples measure the stack on one machine. They are mocks: they do not
prove Cloudflare interop, other networks or real devices.

- `speech_bench` sends a WAV through Opus and the jitter buffer under an
  emulated network (`clean`, `loss5`–`loss30`, `burst`, `jitter`, `squeeze`;
  `NETEM_SEED` picks the loss pattern) and prints CPU per call second.
  `CAPER_TRACE` records the packets for replay.
- `jitter_replay` plays a recorded trace through the jitter buffer alone.
- `chromium_interop` calls headless Chromium (libwebrtc) under the same
  emulator; with `CAPER_PACKETS` NetEq receives the identical packets.
- `transport_bench` sends recorded Opus packets between two peers without
  codec or jitter buffer, for comparing transports.
- `screen_bench` encodes and decodes raw I420 video for SSIM scoring, and
  prints encode CPU and how bursty the stream is.
