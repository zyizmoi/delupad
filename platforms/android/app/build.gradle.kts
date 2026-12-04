// `:app` packages the Rust cdylib into the APK.
//
// The library (libdelu_pad.so) is built by scripts/android-build.sh with cargo-ndk and copied into
// apps/delu-pad/src/main/jniLibs/<abi>/ first, together with the demo library (assets/delu.qmdb). Gradle never
// runs cargo: the Rust build stays incremental and independent of Gradle.

plugins {
    id("com.android.application")
}

fun requiredProperty(name: String): String =
    providers.gradleProperty(name).orNull
        ?: throw GradleException("Missing -P$name. Build through scripts/android-build.sh: it takes the version from scripts/version.sh.")

android {
    namespace = "app.delu.pad"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.delu.pad"
        minSdk = 26
        // Edge to edge is forced from 35; the app reads the insets from gpui_android (WindowInsets).
        targetSdk = 36
        // The version comes from scripts/version.sh (root Cargo.toml is the source), through -P
        // properties that scripts/android-build.sh passes. Nothing is typed here, so nothing drifts.
        versionCode = requiredProperty("deluVersionCode").toInt()
        versionName = requiredProperty("deluVersionName")
        // Nightly builds are another app, installed beside stable (docs/spec/VERSIONING.md, section 7).
        if (providers.gradleProperty("deluNightly").isPresent) applicationIdSuffix = ".nightly"
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Debug signing only: this is not a store build.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    packaging {
        jniLibs {
            // -PcompressLibs=true (VARIANT=release in scripts/android-build.sh) deflates the .so in the
            // APK: a smaller download, but the system unpacks it on install. The default keeps it
            // stored and page-aligned so it maps straight from the APK.
            useLegacyPackaging = project.findProperty("compressLibs") == "true"
        }
    }
}

dependencies {
    // android-activity 0.6 supports GameActivity 4.4.0 (and 4.0.0). Do not enable prefab: the Rust
    // crate brings its own C glue.
    implementation("androidx.games:games-activity:4.4.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.core:core:1.13.1")

    // games-activity pulls kotlin-stdlib-jdk7/jdk8 1.6.21, whose classes newer kotlin-stdlib
    // already contains: pin them to the unified version to avoid duplicate classes.
    constraints {
        implementation("org.jetbrains.kotlin:kotlin-stdlib-jdk7:1.8.22") {
            because("kotlin-stdlib bundles its jdk7+ classes from 1.8.0")
        }
        implementation("org.jetbrains.kotlin:kotlin-stdlib-jdk8:1.8.22") {
            because("kotlin-stdlib bundles its jdk7+ classes from 1.8.0")
        }
    }
}
