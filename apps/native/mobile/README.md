# Shared mobile logic

`caper-mobile` gives the Android and Apple apps the same Rust logic the
desktop clients and the API compile, while their UI stays native (Jetpack
Compose; SwiftUI, UIKit and AppKit through CaperCore). It has its own
workspace, so mobile builds never compile the desktop client's media stack.

| Module | Sources | Android | Apple |
| --- | --- | --- | --- |
| Message formatting | `shared/messages/formatting.rs` | `data/Formatting.kt` | `MessageFormatting.swift` |
| Composer typing and toolbar toggles | `shared/messages/composer.rs` | `data/Formatting.kt` (`composerEdit`) | `MessageFormatting.swift` (`ComposerTyping`) |
| Edit-history highlights | `shared/messages/history_diff.rs` | `data/Edits.kt` (`messageDiff`) | `Models.swift` (`messageDiff`) |
| Emoji autocomplete | `shared/messages/emoji.rs`, searching the catalog the app ships (`emoji_catalog`) | `EmojiAutocomplete.kt`, `ui/EmojiArtwork.kt` | `EmojiAutocomplete.swift`, `EmojiArtwork.swift` |
| Invite codes | `shared/invites/code.rs` | `data/InviteLinks.kt` (`inviteCode`) | `InviteLinks.swift` (`code(from:)`) |
| Links | `shared/messages/links.rs` | `data/Links.kt` | `MessageLinks.swift` |
| Mention tokens | `shared/messages/mentions.rs` | `MentionAutocomplete.kt` (`mentionSpans`) | `MentionAutocomplete.swift` (`tokens`) |
| Upload metadata | `shared/media/metadata.rs` | `data/MetadataStrip.kt` | C ABI `caper_mobile_clean_metadata` |
| Name characters | `apps/native/client/src/names.rs` | `model/Names.kt` | `Names.swift` |
| Space and channel names | `apps/native/client/src/names.rs` | `MainActivity.kt` (`spaceNameError`, `channelNameError`) | `Models.swift` (`WorkspaceValidation`) |
| DPDFNet noise suppression | `apps/native/denoise` | `CaperDenoisePipeline.cpp` | `CaperRTCBridge` (`CaperDpdfnet.h`) |

The host code keeps its own types and editing helpers and calls Rust for the
parse. Text results are flat `i32` arrays of offsets into the caller's string
(UTF-16 code units, plus UTF-8 bytes for Swift), so text never round-trips
through a second encoding; `src/lib.rs` documents each layout.

- **Apple:** the C ABI in `include/caper_mobile.h` (module `CaperMobile`),
  built by `build-apple.sh` into a static `CaperMobile.xcframework` with iOS
  device, iOS simulator (arm64, x86_64) and macOS (arm64, x86_64) slices.
  `apps/native/apple/prepare.sh` runs it for every Apple build.
- **Android:** JNI functions for `chat.caper.android.data.CaperMobile`
  (feature `jni`). The app's Gradle build runs cargo-ndk for arm64-v8a,
  armeabi-v7a, x86 and x86_64 (16 KiB-aligned on 64-bit ABIs) and builds the
  library for the host so JVM unit tests run the same code.

`src/denoise.rs` exports the denoiser as C functions matching both apps'
`CaperDpdfnet.h`: `CaperDpdfnetCreate(modelPath)` compiles the model (once per
path; later captures share it) and returns a fresh streaming state,
`CaperDpdfnetProcess` denoises one 480-sample 48 kHz hop (0 on invalid output),
and `CaperDpdfnetReset`/`CaperDpdfnetDestroy` restart or free it.

Metadata cleaning accepts source path, destination path and content type as
UTF-8. `caper_mobile_clean_metadata` takes pointer/length pairs; JNI exposes
`CaperMobile.cleanMetadata(String, String, String)`. Status 0 means the cleaned
file was written, 1 unsupported media, 2 malformed media, and 3 an I/O error.
The destination must not exist. The source is unchanged; failed copies remove
their partial output. Parsing returns edits applied by a streaming `Read + Seek`
adapter, so large audio/video payloads are not loaded into memory. The host owns
the cleaned file and deletes it after uploads and retries finish.

Each client's tests run the shared case files (`shared/messages/*-cases.json`,
`shared/names/*.json`, `shared/invites/invite-cases.json`) through its bridge. Here:

```sh
cargo fmt -- --check
cargo clippy --locked --all-targets --features jni -- -D warnings
cargo test --locked --features jni
```
