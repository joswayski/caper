//! Builds the vendored libde265 1.1.3 (vendor/libde265, LGPL-3.0) as a static
//! library: the same sources and per-file instruction sets as its CMake build,
//! with logging compiled out (it would print to stdout, which carries frames).

use std::path::Path;

fn main() {
    let root = Path::new("vendor/libde265");
    println!("cargo:rerun-if-changed={}", root.display());
    let target = std::env::var("TARGET").unwrap_or_default();
    let host = std::env::var("HOST").unwrap_or_default();
    let msvc = target.contains("msvc");
    // `cargo check --target x86_64-pc-windows-msvc` from Linux type-checks
    // the Rust; there is no MSVC compiler to build the C++ with.
    if msvc && !host.contains("windows") {
        println!("cargo:warning=libde265 is not compiled for {target} on {host}");
        return;
    }
    let x86 = target.starts_with("x86_64") || target.starts_with("i686");
    let base = || {
        let mut build = cc::Build::new();
        build
            .cpp(true)
            .include(root)
            .include(root.join("libde265"))
            .define("LIBDE265_STATIC_BUILD", None)
            .define("HAVE_STDINT_H", None)
            .warnings(false)
            .opt_level(3);
        if msvc {
            build.flag("/std:c++17").flag("/EHsc");
        } else {
            build.flag("-std=c++17").define("HAVE_POSIX_MEMALIGN", None);
        }
        if x86 {
            build.define("HAVE_SSE4_1", "1");
        }
        build
    };
    let sources = [
        "alloc_pool",
        "bitstream",
        "cabac",
        "contextmodel",
        "de265",
        "deblock",
        "decctx",
        "dpb",
        "fallback-dct",
        "fallback-deblk",
        "fallback-intrapred",
        "fallback-motion",
        "fallback",
        "image-io",
        "image",
        "intrapred",
        "md5",
        "motion",
        "nal-parser",
        "nal",
        "pps",
        "quality",
        "refpic",
        "sao",
        "scan",
        "sei",
        "slice",
        "sps",
        "threads",
        "transform",
        "util",
        "visualize",
        "vps",
        "vui",
    ];
    let mut core = base();
    for source in sources {
        core.file(root.join(format!("libde265/{source}.cc")));
    }
    if x86 {
        core.file(root.join("libde265/x86/sse.cc"));
    }
    if msvc {
        core.file(root.join("extra/win32cond.c"));
    }
    core.compile("de265");
    if x86 {
        // SSE4.1 kernels, chosen at run time by sse.cc's CPU check.
        let mut sse = base();
        if !msvc {
            sse.flag("-msse4.1");
        }
        for source in ["sse-motion", "sse-dct", "sse-intrapred", "sse-deblk"] {
            sse.file(root.join(format!("libde265/x86/{source}.cc")));
        }
        sse.compile("de265_sse");
    }
}
