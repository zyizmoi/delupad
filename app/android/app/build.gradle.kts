// `:app` packages the Rust cdylib into the APK.
//
// The library (libdelu_pad.so) is built by scripts/android-build.sh with cargo-ndk and copied into
// app/src/main/jniLibs/<abi>/ first, together with the demo library (assets/delu.qmdb). Gradle never
// runs cargo: the Rust build stays incremental and independent of Gradle.

plugins {
    id("com.android.application")
}

android {
    namespace = "app.delu.pad"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.delu.pad"
        minSdk = 26
        // 34, not 35 or later: from 35 on Android forces edge-to-edge windows, and this first build
        // lays out inside the system bars (the app has no inset handling yet).
        targetSdk = 34
        versionCode = 1
        versionName = "0.2.1"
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
            useLegacyPackaging = false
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
