import java.util.Properties

plugins {
    id("com.android.application")
}

val localProps = Properties().apply {
    val f = rootProject.file("local.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

val keystoreProps = Properties().apply {
    val f = rootProject.file("keystore.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

// Read secrets from local.properties or environment variables at build time (never hardcoded).
val tgApiId: String = System.getenv("TG_API_ID")?.takeIf { it.isNotBlank() }
    ?: localProps.getProperty("TG_API_ID")?.trim()?.takeIf { it.isNotBlank() }
    ?: "0"
val tgApiHash: String = System.getenv("TG_API_HASH")?.takeIf { it.isNotBlank() }
    ?: localProps.getProperty("TG_API_HASH")?.trim()?.takeIf { it.isNotBlank() }
    ?: ""
val tmdbApiKey: String = System.getenv("TMDB_API_KEY")?.takeIf { it.isNotBlank() }
    ?: localProps.getProperty("TMDB_API_KEY")?.trim()?.takeIf { it.isNotBlank() }
    ?: ""
val openSubtitlesApiKey: String = System.getenv("OPENSUBTITLES_API_KEY")?.takeIf { it.isNotBlank() }
    ?: localProps.getProperty("OPENSUBTITLES_API_KEY")?.trim()?.takeIf { it.isNotBlank() }
    ?: ""
val omdbProxyUrl: String = System.getenv("OMDB_PROXY_URL")?.takeIf { it.isNotBlank() }
    ?: localProps.getProperty("OMDB_PROXY_URL")?.trim()?.takeIf { it.isNotBlank() }
    ?: "https://web.tmplayer.org/tmdb/omdb"

val releaseAbis: List<String> = (findProperty("tmAbis") as String?)
    ?.split(",")
    ?.map { it.trim() }
    ?.filter { it.isNotEmpty() }
    ?: listOf("armeabi-v7a", "arm64-v8a")

android {
    namespace = "com.tmplayer.tv"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.tmplayer"
        minSdk = 23
        targetSdk = 36
        versionCode = 1291299
        versionName = "1.29.12-rust"

        ndk {
            abiFilters += releaseAbis
        }
    }

    buildFeatures {
        buildConfig = false
        compose = false
        viewBinding = false
        resValues = false
    }

    packaging {
        jniLibs {
            // Keep compressed in APK to shrink download size for 8 GB TV sticks;
            // extracted once at install time.
            useLegacyPackaging = true
        }
    }

    signingConfigs {
        if (!keystoreProps.isEmpty) {
            create("release") {
                storeFile = rootProject.file(keystoreProps.getProperty("storeFile"))
                storePassword = keystoreProps.getProperty("storePassword")
                keyAlias = keystoreProps.getProperty("keyAlias")
                keyPassword = keystoreProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            isShrinkResources = false
            signingConfig = signingConfigs.findByName("release")
        }
        debug {
            isDebuggable = true
            isJniDebuggable = true
        }
    }

    splits {
        abi {
            isEnable = gradle.startParameter.taskNames.any { it.contains("Release") }
            reset()
            include(*releaseAbis.toTypedArray())
            isUniversalApk = true
        }
    }
}

// Compile pure Rust library (libtmplayer_tv.so) via cargo-ndk for armeabi-v7a & arm64-v8a.
val buildRustTv = tasks.register<Exec>("buildRustTv") {
    group = "build"
    description = "Builds libtmplayer_tv.so with cargo-ndk for armeabi-v7a and arm64-v8a"
    workingDir = rootProject.projectDir

    val cargoCmd = mutableListOf("cargo", "ndk")
    for (abi in releaseAbis) {
        cargoCmd += listOf("-t", abi)
    }
    cargoCmd += listOf(
        "-p", "23",
        "-o", rootProject.file("app/src/main/jniLibs").absolutePath,
        "build", "--release",
    )

    commandLine(cargoCmd)
    environment("TG_API_ID", tgApiId)
    environment("TG_API_HASH", tgApiHash)
    environment("TMDB_API_KEY", tmdbApiKey)
    environment("OPENSUBTITLES_API_KEY", openSubtitlesApiKey)
    environment("OMDB_PROXY_URL", omdbProxyUrl)
}

tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach {
    dependsOn(buildRustTv)
}

// Intentionally ZERO dependencies: no AndroidX, no kotlin-stdlib, no Compose, no Media3/ExoPlayer.
dependencies {
}
