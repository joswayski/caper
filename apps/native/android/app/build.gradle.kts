import java.net.URI

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
    id("androidx.baselineprofile")
}

val firebaseEnabled = file("google-services.json").isFile
if (firebaseEnabled) apply(plugin = "com.google.gms.google-services")

val releaseStore = providers.environmentVariable("CAPER_ANDROID_KEYSTORE")
val releaseStorePassword = providers.environmentVariable("CAPER_ANDROID_KEYSTORE_PASSWORD")
val releaseKeyAlias = providers.environmentVariable("CAPER_ANDROID_KEY_ALIAS")
val releaseKeyPassword = providers.environmentVariable("CAPER_ANDROID_KEY_PASSWORD")
val releaseSigningInputs = listOf(releaseStore, releaseStorePassword, releaseKeyAlias, releaseKeyPassword)
val releaseSigningAvailable = releaseSigningInputs.all { it.isPresent }
val apiBaseUrl = providers.gradleProperty("caperApiBaseUrl").orElse("https://caper.chat")
val fixtureMode = providers.gradleProperty("caperFixtureMode").orElse("false")
val sourceRevision = providers.environmentVariable("CAPER_RELEASE_SHA").orElse(
    providers.exec {
        workingDir(rootProject.projectDir)
        commandLine("git", "rev-parse", "HEAD")
        isIgnoreExitValue = true
    }.standardOutput.asText.map { it.trim() }
).map {
    require(Regex("^[0-9a-f]{40}$").matches(it)) { "CAPER_RELEASE_SHA must be a full lowercase source SHA." }
    it
}
// Native release build (release.yml), e.g. 2026111903 for version 2026.11.19.3.
// Google Play and APK updates need a versionCode higher than the installed one;
// local builds stay at 1.
val buildNumber = providers.environmentVariable("CAPER_BUILD_NUMBER").map { it.toInt() }.orElse(1)
val releaseVersion = providers.environmentVariable("CAPER_VERSION").orElse("0.0.0-dev")

if (fixtureMode.get().toBoolean()) {
    val fixtureOrigin = URI(apiBaseUrl.get())
    require(
        fixtureOrigin.scheme == "http" && fixtureOrigin.host in setOf("localhost", "127.0.0.1", "::1") &&
            fixtureOrigin.rawUserInfo == null && fixtureOrigin.rawQuery == null && fixtureOrigin.rawFragment == null
    ) {
        "Fixture mode only permits an HTTP loopback API URL."
    }
}

// Shared Rust logic (apps/native/mobile): libcaper_mobile.so, built by cargo-ndk for
// every ABI the app ships, and once for this machine so JVM unit tests load the same code.
val mobileCrate = rootProject.file("../mobile")
val rustJniLibs = layout.buildDirectory.dir("rust-jniLibs")
val rustHost = layout.buildDirectory.dir("rust-host")
val rustInputs = files(
    mobileCrate.resolve("src"), mobileCrate.resolve("Cargo.toml"), mobileCrate.resolve("Cargo.lock"),
    rootProject.file("../denoise/src"), rootProject.file("../denoise/Cargo.toml"),
    rootProject.file("../../../shared/messages"), rootProject.file("../../../shared/media"), rootProject.file("../client/src/names.rs")
)

android {
    namespace = "chat.caper.android"
    compileSdk = 36
    buildToolsVersion = "36.0.0"

    signingConfigs {
        if (releaseSigningAvailable) create("release") {
            storeFile = file(releaseStore.get())
            storePassword = releaseStorePassword.get()
            keyAlias = releaseKeyAlias.get()
            keyPassword = releaseKeyPassword.get()
        }
    }

    defaultConfig {
        applicationId = "chat.caper.android"
        minSdk = 26
        targetSdk = 36
        versionCode = buildNumber.get()
        versionName = releaseVersion.get()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // The Play bundle carries native symbols so Android vitals can show
        // readable stack traces for crashes in WebRTC or the audio pipeline.
        ndk {
            debugSymbolLevel = "FULL"
            // -PcaperPhoneApk builds the direct-download APK for phones without
            // Google Play, which are all ARM. The Play bundle keeps x86 and x86_64
            // (Chromebooks) and Play delivers each device only its own ABI.
            // packaging excludes can't do this: pickFirsts below overrides them.
            if (providers.gradleProperty("caperPhoneApk").isPresent) abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
        buildConfigField("boolean", "ENABLE_NATIVE_VOICE", "true")
        buildConfigField("boolean", "FIREBASE_ENABLED", firebaseEnabled.toString())
        externalNativeBuild { cmake { cppFlags += "-std=c++17" } }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            buildConfigField("String", "SOURCE_REVISION", "\"\"")
            buildConfigField("String", "API_BASE_URL", "\"${apiBaseUrl.get()}\"")
            buildConfigField("boolean", "FIXTURE_MODE", fixtureMode.get())
            manifestPlaceholders["usesCleartextTraffic"] = fixtureMode.get()
            // Debug installs beside the release app; the label tells them apart.
            manifestPlaceholders["appLabel"] = "Caper (Development)"
        }
        release {
            buildConfigField("String", "SOURCE_REVISION", "\"${sourceRevision.get()}\"")
            buildConfigField("String", "API_BASE_URL", "\"${apiBaseUrl.get()}\"")
            buildConfigField("boolean", "FIXTURE_MODE", "false")
            manifestPlaceholders["usesCleartextTraffic"] = "false"
            manifestPlaceholders["appLabel"] = "Caper"
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = if (releaseSigningAvailable) signingConfigs.getByName("release") else null
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }
    // The prepare scripts generate these inputs before Gradle, not through Gradle tasks.
    sourceSets["main"].apply {
        assets.directories += listOf(
            "../third_party",
            rootProject.file("../../../shared/emoji").path,
            // The mascots' 100 designs (AvatarArtwork.kt).
            rootProject.file("../../../shared/avatars").path,
            rootProject.file("../../../shared/sounds").path,
            // Permission labels, descriptions and role templates (model/Permissions.kt).
            rootProject.file("../../../shared/permissions").path,
            layout.buildDirectory.dir("generated/caper-fonts/assets").get().asFile.path,
            layout.buildDirectory.dir("native-inputs/assets").get().asFile.path
        )
        jniLibs.directories += rustJniLibs.get().asFile.path
        res.directories += layout.buildDirectory.dir("generated/caper-fonts/res").get().asFile.path
    }
    ndkVersion = "27.2.12479018"
    externalNativeBuild { cmake { path = file("src/main/cpp/CMakeLists.txt"); version = "3.22.1" } }
    packaging.resources.excludes += setOf("/META-INF/{AL2.0,LGPL2.1}")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint.abortOnError = true
}

val buildRustAndroid by tasks.registering(Exec::class) {
    val ndk = androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/${android.ndkVersion}").asFile.path }
    inputs.files(rustInputs)
    outputs.dir(rustJniLibs)
    workingDir(mobileCrate)
    doFirst { environment("ANDROID_NDK_HOME", ndk.get()) }
    commandLine(
        "cargo", "ndk", "--platform", "26", "-t", "arm64-v8a", "-t", "armeabi-v7a", "-t", "x86", "-t", "x86_64",
        "-o", rustJniLibs.get().asFile.path, "build", "--locked", "--release", "--lib", "--features", "jni"
    )
}
val buildRustHost by tasks.registering(Exec::class) {
    inputs.files(rustInputs)
    outputs.dir(rustHost)
    workingDir(mobileCrate)
    commandLine("cargo", "build", "--locked", "--release", "--lib", "--features", "jni", "--target-dir", rustHost.get().asFile.path)
}
tasks.withType<Test>().configureEach {
    dependsOn(buildRustHost)
    systemProperty("java.library.path", rustHost.get().dir("release").asFile.path)
}

tasks.configureEach {
    if (name.startsWith("merge") && name.endsWith("JniLibFolders")) dependsOn(buildRustAndroid)
    // libcaper_audio.so links libcaper_mobile.so (DPDFNet).
    if (name.startsWith("configureCMake") || name.startsWith("buildCMake")) dependsOn(buildRustAndroid)
    if (name.startsWith("configureCMake") || name.startsWith("merge") && name.endsWith("Assets")) {
        doFirst {
            check(file("build/native-inputs/rnnoise/src/rnnoise_data.c").isFile) { "Run prepare-audio.sh before Gradle." }
            check(file("build/native-inputs/avif/lib/arm64-v8a/libaom.a").isFile) { "Run prepare-audio.sh (which runs prepare-avif.sh) before Gradle." }
        }
    }
}

// The Baseline Profile plugin adds `benchmarkRelease` and `nonMinifiedRelease`: release code for
// :benchmark to measure and profile, never shipped. They install beside the shipped app as
// chat.caper.android.benchmark (debug-signed) and talk to the loopback bench fixture over cleartext.
val benchmarkBuildTypes = setOf("benchmarkRelease", "nonMinifiedRelease")
androidComponents {
    finalizeDsl { android ->
        android.buildTypes.matching { it.name in benchmarkBuildTypes }.configureEach {
            applicationIdSuffix = ".benchmark"
            signingConfig = android.signingConfigs.getByName("debug")
        }
    }
    onVariants(selector().all()) { variant ->
        if (variant.buildType !in benchmarkBuildTypes) return@onVariants
        variant.buildConfigFields?.put("API_BASE_URL", com.android.build.api.variant.BuildConfigField("String", "\"http://localhost:3001\"", null))
        // google-services.json lists only the shipped and debug application IDs.
        variant.buildConfigFields?.put("FIREBASE_ENABLED", com.android.build.api.variant.BuildConfigField("boolean", "false", null))
        variant.manifestPlaceholders.put("usesCleartextTraffic", "true")
    }
}
tasks.configureEach {
    if (name.endsWith("GoogleServices") && benchmarkBuildTypes.any { name.contains(it, ignoreCase = true) }) enabled = false
}

baselineProfile {
    // Generated on a connected phone (`./gradlew :app:generateBaselineProfile`), then committed
    // under src/release/generated/baselineProfiles; builds never regenerate it.
    automaticGenerationDuringBuild = false
}

if (!releaseSigningAvailable) {
    tasks.configureEach {
        if (name in setOf("assembleRelease", "bundleRelease")) doFirst {
            error("All four release-signing variables are required; refusing to produce an unsigned release artifact.")
        }
    }
}

if (fixtureMode.get().toBoolean()) {
    tasks.configureEach {
        if (name in setOf("assembleRelease", "bundleRelease")) doFirst {
            error("Fixture mode is debug-only; refusing a release build.")
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.09.01")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.4")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.4")
    implementation("androidx.core:core-ktx:1.17.0")
    // Installs the Baseline Profile (and Compose's own) on sideloaded APKs; Play does this itself.
    implementation("androidx.profileinstaller:profileinstaller:1.4.1")
    baselineProfile(project(":benchmark"))
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-play-services:1.10.2")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
    implementation("com.squareup.okhttp3:okhttp:5.1.0")
    // Bundled BoringSSL-backed TLS provider: defaults to hybrid post-quantum
    // X25519MLKEM768 across API 26–36 regardless of the device's OS Mainline
    // Conscrypt flags (16 KB page-aligned).
    implementation("org.conscrypt:conscrypt-android:2.10.0")
    // Attachments: images keyed by attachment ID (so re-signed URLs reuse the
    // cache) over the app's OkHttp; Media3 plays video/audio and transcodes
    // video to H.264/AAC (with HDR tone mapping) before upload.
    implementation("io.coil-kt.coil3:coil-compose:3.3.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.3.0")
    // GIFs upload unchanged; the media viewer plays them (and animated WebP)
    // with Coil's own decoders, the platform ImageDecoder from API 28.
    implementation("io.coil-kt.coil3:coil-gif:3.3.0")
    implementation("androidx.media3:media3-exoplayer:1.8.0")
    implementation("androidx.media3:media3-ui:1.8.0")
    implementation("androidx.media3:media3-transformer:1.8.0")
    implementation("androidx.media3:media3-effect:1.8.0")
    // Photo orientation, applied when re-encoding (which drops EXIF/GPS).
    implementation("androidx.exifinterface:exifinterface:1.4.1")
    // AOMedia libavif (dav1d decoder, ~0.9 MB per ABI): Android only decodes AVIF
    // itself from API 31; used below that. Photos are encoded to AVIF by
    // libcaper_avif.so (libavif + libaom encoder, prepare-avif.sh), not this.
    implementation("org.aomedia.avif.android:avif:1.3.0.841110fd")
    implementation("io.github.webrtc-sdk:android:150.7871.01")
    implementation(platform("com.google.firebase:firebase-bom:34.3.0"))
    implementation("com.google.firebase:firebase-messaging")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:5.1.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-tooling")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
