# Changes from libde265 1.1.3

This copy of [libde265](https://github.com/strukturag/libde265) 1.1.3 differs
from the release in one place, marked in the source:

- 2026-12-18, `libde265/vui.cc`: the VUI colour description keeps the
  ITU-T H.273 codes added after this release (Display P3 primaries 12, HLG
  transfer 18, matrix coefficients up to 14). The release replaced them with
  2, "unspecified", so HLG videos read as SDR and were not tone mapped.

`apps/native/media/build.rs` also compiles it without logging, through
preprocessor definitions; no source change is involved.
