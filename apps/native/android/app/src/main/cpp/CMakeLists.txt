cmake_minimum_required(VERSION 3.22.1)
project(caper_audio LANGUAGES C CXX)
set(CMAKE_CXX_STANDARD 17)
# CI/orbs can have many reported CPUs but little RAM. The RNNoise model
# source must not spawn one compiler per reported core.
set_property(GLOBAL PROPERTY JOB_POOLS caper_compile=1)
set(CMAKE_JOB_POOL_COMPILE caper_compile)
set(DEPENDENCIES "${CMAKE_CURRENT_LIST_DIR}/../../../build/native-inputs")
set(RN "${DEPENDENCIES}/rnnoise")

# DPDFNet runs in the shared Rust library (apps/native/mobile, src/denoise.rs),
# which Gradle's buildRustAndroid task builds for each ABI before this.
add_library(caper_mobile SHARED IMPORTED)
# The Rust cdylib has no SONAME; without IMPORTED_NO_SONAME the linker records
# this absolute build path as caper_audio's dependency, which no device can load.
set_target_properties(caper_mobile PROPERTIES
    IMPORTED_LOCATION "${CMAKE_CURRENT_LIST_DIR}/../../../build/rust-jniLibs/${ANDROID_ABI}/libcaper_mobile.so"
    IMPORTED_NO_SONAME TRUE)
add_library(caper_audio SHARED AudioCapture.cpp CaperDenoisePipeline.cpp CaperVoiceDSP.c
    "${RN}/src/denoise.c" "${RN}/src/rnn.c" "${RN}/src/pitch.c" "${RN}/src/kiss_fft.c"
    "${RN}/src/celt_lpc.c" "${RN}/src/nnet.c" "${RN}/src/nnet_default.c"
    "${RN}/src/parse_lpcnet_weights.c" "${RN}/src/rnnoise_data.c" "${RN}/src/rnnoise_tables.c")
target_include_directories(caper_audio PRIVATE "${RN}/include" "${RN}/src")
target_compile_definitions(caper_audio PRIVATE RNNOISE_BUILD=1 DISABLE_DEBUG_FLOAT=1)
target_compile_options(caper_audio PRIVATE -O2)
target_link_options(caper_audio PRIVATE "-Wl,-z,max-page-size=16384" "-Wl,-z,common-page-size=16384")
target_link_libraries(caper_audio PRIVATE caper_mobile log m)

# AVIF photo encoder (prepare-avif.sh): libavif 1.4.2's sources compiled here over a prebuilt
# static libaom 3.15.1. A library of its own, so photos fall back to WebP if it cannot load.
set(AVIF "${DEPENDENCIES}/avif")
add_library(aom STATIC IMPORTED)
set_target_properties(aom PROPERTIES IMPORTED_LOCATION "${AVIF}/lib/${ANDROID_ABI}/libaom.a")
set(LIBAVIF_SOURCES alpha avif colr colrconvert diag exif gainmap io mem obu properties rawdata read reformat
    reformat_libsharpyuv reformat_libyuv sampletransform scale stream utils write codec_aom)
list(TRANSFORM LIBAVIF_SOURCES PREPEND "${AVIF}/libavif/src/")
list(TRANSFORM LIBAVIF_SOURCES APPEND ".c")
set(LIBAVIF_YUV scale scale_common scale_any row_common planar_functions)
list(TRANSFORM LIBAVIF_YUV PREPEND "${AVIF}/libavif/third_party/libyuv/source/")
list(TRANSFORM LIBAVIF_YUV APPEND ".c")
add_library(caper_avif SHARED CaperAvif.c ${LIBAVIF_SOURCES} ${LIBAVIF_YUV})
target_include_directories(caper_avif PRIVATE "${AVIF}/libavif/include" "${AVIF}/libavif/third_party/libyuv/include" "${AVIF}/include")
target_compile_definitions(caper_avif PRIVATE AVIF_CODEC_AOM=1 AVIF_CODEC_AOM_ENCODE=1)
target_compile_options(caper_avif PRIVATE -O2 -fvisibility=hidden -ffunction-sections -fdata-sections -Wno-unused-parameter)
target_link_options(caper_avif PRIVATE "-Wl,--gc-sections" "-Wl,--exclude-libs,ALL" "-Wl,-z,max-page-size=16384" "-Wl,-z,common-page-size=16384")
target_link_libraries(caper_avif PRIVATE aom jnigraphics log m)
