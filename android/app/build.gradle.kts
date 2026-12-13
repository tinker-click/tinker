import com.github.triplet.gradle.androidpublisher.ResolutionStrategy
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("com.github.triplet.play")
}

android {
    namespace = "com.gepsoft.tinker"
    compileSdk = 36
    // Also strips the engine's debug symbols when packaging (cargo-ndk picks the newest NDK).
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "com.gepsoft.tinker"
        minSdk = 26
        targetSdk = 36
        versionCode = 3
        versionName = "0.9.4"
    }

    // The upload key for Google Play, from keystore.properties (git-ignored; see
    // android/README.md): storeFile, storePassword, keyAlias, keyPassword.
    val keystore = rootProject.file("keystore.properties").takeIf { it.exists() }?.let { f ->
        Properties().apply { f.inputStream().use { load(it) } }
    }
    signingConfigs {
        if (keystore != null) create("upload") {
            storeFile = rootProject.file(keystore.getProperty("storeFile"))
            storePassword = keystore.getProperty("storePassword")
            keyAlias = keystore.getProperty("keyAlias")
            keyPassword = keystore.getProperty("keyPassword")
        }
    }

    buildTypes {
        release {
            // R8 shrinks and obfuscates the code and drops unused resources (proguard-rules.pro).
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // Without the upload key, the debug key: the build installs for testing, and Play refuses it.
            signingConfig = signingConfigs.findByName("upload") ?: signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures {
        compose = true
        buildConfig = true
    }
}

// Uploading to Google Play: `./gradlew publishReleaseBundle` builds the bundle and sends it to
// internal testing, with the service account's key from play-service-account.json (git-ignored;
// see android/README.md). The version code is set when publishing, one above the highest on Play,
// so the versionCode above only matters for local builds.
val playKey = rootProject.file("play-service-account.json")
play {
    enabled.set(playKey.exists())
    serviceAccountCredentials.set(playKey)
    track.set("internal")
    defaultToAppBundles.set(true)
    resolutionStrategy.set(ResolutionStrategy.AUTO)
}

// What the app shares with the desktop and iOS is copied at build time (into
// app/src/main/assets, git-ignored) so it can never drift: the widget runtime,
// PptxGenJS (create_presentation; it runs in a web view, so without the desktop's
// prelude for a bare engine), the themes and the slash
// commands' names (exported for iOS by scripts/export-{themes,commands}.py), three.js
// for the tutorial's sample, the wording of the two forms of address (Tone.json, made by
// scripts/ios-tone.mjs; Tone in Strings.kt), and the welcome tour's samples.
val copyRuntime by tasks.registering(Copy::class) {
    from("../../src-tauri/src") { include("widget_runtime.js", "widget_runtime.css", "widget_kit.js", "widget_kit.css", "openui_renderer.js") }
    from("../../src-tauri/vendor/pptxgenjs") { include("pptxgen.bundle.js") }
    // The SoundFont synthesizer behind tk.synth (SoundFonts.kt), named as iOS names it.
    from("../../src-tauri/vendor/spessasynth") { include("synth.js", "synth_worklet.js"); rename("synth(.*)", "spessasynth$1") }
    from("../../ios/Tinker/Runtime") { include("themes.json", "commands.json", "three.min.js") }
    from("../../ios/Tinker") { include("Tone.json") }
    into("src/main/assets/runtime")
}
// Shared data on GUN (DataHost.kt): GUN as the desktop pins it, the data host as one classic
// script (scripts/bundle-data-host.mjs) and the page a hidden web view loads them in.
val copyDataHost by tasks.registering(Sync::class) {
    from("../../ui/vendor/gun") { include("gun.js", "sea.js", "radix.js", "radisk.js", "store.js", "rindexed.js", "tinker-data-host.js") }
    from("../../ui/js/data") { include("datahost.html", "datahost.js") }
    into("src/main/assets/datahost")
}
val copySamples by tasks.registering(Copy::class) {
    from("../../src-tauri/samples") { include("*.html") }
    into("src/main/assets/samples")
}

// The desktop's first-start intro as it is (Intro.kt): its script, stylesheet, fonts and translations, and its page
// for the wordmark, around the little that stands in for the rest of the desktop (../intro-shell).
val copyIntro by tasks.registering(Sync::class) {
    from("../intro-shell")
    from("../../ui") {
        include("i18n.js", "index.html", "js/intro.js", "js/intro-orb.js", "css/intro.css", "css/motion.css", "fonts/**", "locales/*/messages.js")
    }
    into("src/main/assets/intro")
}

// View source (ViewSource.kt): its page (../viewsource), with the desktop's own code coloring and Markdown, so the
// code looks the same as in the desktop's View source card.
val copyViewSource by tasks.registering(Sync::class) {
    from("../viewsource")
    from("../../ui/js/core") { include("highlight.js", "md.js", "find.js") }
    into("src/main/assets/viewsource")
}

// The interface's translations (Strings.kt): iOS's string catalog, plus what only
// Android says (../strings-android.json: English text → language → translation),
// as one table per language, English text → translation (assets/strings, git-ignored).
val copyStrings by tasks.registering {
    val catalog = file("../../ios/Tinker/Localizable.xcstrings")
    val extra = file("../strings-android.json")
    val out = file("src/main/assets/strings")
    inputs.files(catalog, extra)
    outputs.dir(out)
    doLast {
        val tables = sortedMapOf<String, MutableMap<String, String>>()
        @Suppress("UNCHECKED_CAST")
        val strings = (groovy.json.JsonSlurper().parse(catalog) as Map<String, Any?>)["strings"] as Map<String, Map<String, Any?>>
        for ((key, entry) in strings) {
            @Suppress("UNCHECKED_CAST")
            val localizations = entry["localizations"] as? Map<String, Map<String, Map<String, Any?>>> ?: continue
            for ((lang, l) in localizations) {
                val unit = l["stringUnit"] ?: continue
                val value = unit["value"] as? String ?: continue
                if (unit["state"] == "translated" && value.isNotEmpty()) tables.getOrPut(lang) { sortedMapOf() }[key] = value
            }
        }
        // What only Android says may also have the other form of address, under the desktop's code for it
        // (de-formal, …): that goes to strings/tone.json, in Tone.json's shape (language → tone → text), for `Tone`.
        val toneCodes = mapOf("de-formal" to ("de" to "formal"), "es-formal" to ("es" to "formal"),
            "nl-formal" to ("nl" to "formal"), "pt-informal" to ("pt" to "informal"))
        val tones = sortedMapOf<String, MutableMap<String, MutableMap<String, String>>>()
        @Suppress("UNCHECKED_CAST")
        val android = (groovy.json.JsonSlurper().parse(extra) as Map<String, Any?>)["strings"] as Map<String, Map<String, String>>
        for ((key, values) in android) for ((lang, value) in values) {
            val tone = toneCodes[lang]
            if (tone != null) tones.getOrPut(tone.first) { sortedMapOf() }.getOrPut(tone.second) { sortedMapOf() }[key] = value
            else tables.getOrPut(lang) { sortedMapOf() }[key] = value
        }
        out.deleteRecursively()
        out.mkdirs()
        for ((lang, table) in tables) {
            file("$out/$lang.json").writeText(groovy.json.JsonOutput.prettyPrint(groovy.json.JsonOutput.toJson(table)), Charsets.UTF_8)
        }
        file("$out/tone.json").writeText(groovy.json.JsonOutput.prettyPrint(groovy.json.JsonOutput.toJson(tones)), Charsets.UTF_8)
    }
}

// Tinker's engine (the tinker-ffi crate), as libtinker_ffi.so for each ABI in
// src/main/jniLibs (git-ignored), and its Kotlin bindings (UniFFI), generated
// from the library just built. Needs the NDK and `cargo install cargo-ndk`
// (android/MIGRATION.md).
val repoRoot = rootDir.parentFile
val coreProfile = if (gradle.startParameter.taskNames.any { it.contains("Release", ignoreCase = true) }) "release" else "debug"
val bindingsDir = layout.buildDirectory.dir("generated/uniffi")
val isWindows = System.getProperty("os.name").startsWith("Windows")

// The ninja.exe in the newest Visual Studio that has its CMake tools, found with the vswhere.exe its installer leaves.
fun visualStudioNinja(): File? {
    val vswhere = File(System.getenv("ProgramFiles(x86)") ?: return null, "Microsoft Visual Studio/Installer/vswhere.exe")
    if (!vswhere.isFile) return null
    val found = ProcessBuilder(vswhere.absolutePath, "-latest", "-products", "*",
        "-find", "Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja/ninja.exe")
        .redirectError(ProcessBuilder.Redirect.DISCARD).start().inputStream.bufferedReader().readText().trim()
    return found.lineSequence().firstOrNull()?.takeIf { it.isNotBlank() }?.let { File(it.trim()) }?.takeIf { it.isFile }
}

val buildCore by tasks.registering(Exec::class) {
    workingDir = repoRoot
    environment("ANDROID_HOME", android.sdkDirectory.absolutePath)
    // Keep the symbols UniFFI reads the bindings from (the workspace's release profile
    // strips them); packaging strips the library for the APK anyway (`ndkVersion`).
    environment("CARGO_PROFILE_RELEASE_STRIP", "false")
    val args = mutableListOf("cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64", "-o", file("src/main/jniLibs").absolutePath,
        "build", "-p", "tinker-ffi", "--lib")
    if (coreProfile == "release") args += "--release"
    commandLine(args)
    // whisper.cpp (speech recognition, the engine's `speech` feature) is built by cmake through
    // whisper-rs-sys: it needs cmake and ninja (Android SDK Manager > CMake, or on the PATH; on Windows
    // also the ninja that comes with Visual Studio), and the NDK's toolchain for the ABI cargo is
    // building (cmake/android-abi.toolchain.cmake).
    doFirst {
        environment("ANDROID_NDK_HOME", android.ndkDirectory.absolutePath)
        environment("CMAKE_TOOLCHAIN_FILE", file("../cmake/android-abi.toolchain.cmake").absolutePath)
        // Not the build machine's CPU (cross compiling already implies it; stated for the x86_64 emulator build on x86 hosts).
        environment("GGML_NATIVE", "OFF")
        // Windows spells it Path, and a second key spelled PATH would race it.
        val pathKey = environment.keys.firstOrNull { it.equals("PATH", ignoreCase = true) } ?: "PATH"
        var path = environment[pathKey]?.toString() ?: ""
        val cmakes = File(android.sdkDirectory, "cmake").listFiles { f -> File(f, "bin").isDirectory }?.sortedBy { it.name }
        if (cmakes != null && cmakes.isNotEmpty()) path = File(cmakes.last(), "bin").absolutePath + File.pathSeparator + path
        val ninja = if (isWindows) "ninja.exe" else "ninja"
        var hasNinja = path.split(File.pathSeparator).any { File(it, ninja).isFile }
        if (!hasNinja && isWindows) visualStudioNinja()?.let {
            path = it.parent + File.pathSeparator + path
            hasNinja = true
        }
        environment(pathKey, path)
        // Without ninja, cmake on Windows picks the Visual Studio generator, which cannot use the NDK's clang.
        if (hasNinja) environment("CMAKE_GENERATOR", "Ninja")
        else if (isWindows) throw GradleException("Building whisper.cpp needs ninja: install CMake with the SDK Manager (SDK Tools > CMake) or put ninja on the PATH")
    }
}
// whisper-rs-sys links libc++_shared.so; it comes from the NDK and must travel in the APK next to libtinker_ffi.so.
val copyLibcxx by tasks.registering {
    dependsOn(buildCore)
    doLast {
        val prebuilt = File(android.ndkDirectory, "toolchains/llvm/prebuilt").listFiles { f -> f.isDirectory }?.firstOrNull()
            ?: throw GradleException("The NDK has no toolchains/llvm/prebuilt")
        for ((abi, triple) in mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android")) {
            val target = file("src/main/jniLibs/$abi/libc++_shared.so")
            target.parentFile.mkdirs()
            File(prebuilt, "sysroot/usr/lib/$triple/libc++_shared.so").copyTo(target, overwrite = true)
        }
    }
}
val generateBindings by tasks.registering(Exec::class) {
    dependsOn(buildCore)
    workingDir = repoRoot
    // This builds tinker-ffi, and so whisper.cpp, for the build machine (target/debug): cmake
    // settings for Android in the environment would leave a CMakeCache there that breaks desktop builds.
    for (name in listOf("CMAKE_GENERATOR", "CMAKE_TOOLCHAIN_FILE", "GGML_NATIVE", "ANDROID_ABI")) environment.remove(name)
    val lib = File(repoRoot, "target/aarch64-linux-android/$coreProfile/libtinker_ffi.so")
    commandLine("cargo", "run", "-q", "-p", "tinker-ffi", "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", lib.absolutePath, "--language", "kotlin", "--no-format",
        "--out-dir", bindingsDir.get().asFile.absolutePath)
}
android.sourceSets["main"].java.srcDir(bindingsDir)

tasks.named("preBuild") { dependsOn(copyRuntime, copyDataHost, copySamples, copyIntro, copyViewSource, copyStrings, generateBindings, copyLibcxx) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.security:security-crypto:1.1.0-alpha06")
    implementation("androidx.webkit:webkit:1.12.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // UniFFI's Kotlin bindings load the engine through JNA.
    implementation("net.java.dev.jna:jna:5.15.0@aar")
    // Add credit on Google Play (Store.kt). 8.0.0: the newer 8.x builds need Kotlin 2.2 to read their stdlib.
    implementation("com.android.billingclient:billing-ktx:8.0.0")
    testImplementation("junit:junit:4.13.2")
}
