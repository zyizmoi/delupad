// `:app` packages the Rust cdylib into the APK.
//
// The library (libdelu_pad.so) is built by scripts/android-build.sh with cargo-ndk and copied into
// apps/delu-pad/src/main/jniLibs/<abi>/ first, together with the demo library (assets/demo.qmdb). Gradle never
// runs cargo: the Rust build stays incremental and independent of Gradle.

import java.util.Properties

plugins {
    id("com.android.application")
}

fun requiredProperty(name: String): String =
    providers.gradleProperty(name).orNull
        ?: throw GradleException("Missing -P$name. Build through scripts/android-build.sh: it takes the version from scripts/version.sh.")

// The release key comes from the macOS keychain through scripts/android-build.sh, which writes a
// signing.properties file to a private temp dir and passes its path as -PdeluSigningProps. Nothing about
// the key is in the repo. A release task with neither that nor -PdeluAllowUnsigned (an unsigned file for
// size checks) fails: a release build is never signed with the debug key (privacy audit F10).
val signingPropsPath: String? = providers.gradleProperty("deluSigningProps").orNull
val allowUnsigned: Boolean = providers.gradleProperty("deluAllowUnsigned").isPresent

gradle.taskGraph.whenReady {
    val releaseTask = allTasks.any { task ->
        task.project == project && task.name.contains("Release") &&
            (task.name.startsWith("assemble") || task.name.startsWith("bundle") || task.name.startsWith("package") || task.name.startsWith("sign"))
    }
    if (releaseTask && signingPropsPath == null && !allowUnsigned) {
        throw GradleException(
            "A release build needs the release key. Build through scripts/android-build.sh (VARIANT=release), " +
                "which reads it from the macOS keychain (scripts/android-keystore.sh setup). It is never signed with the debug key."
        )
    }
}

android {
    namespace = "app.delu.pad"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.delu.pad"
        minSdk = 26
        // Edge to edge is forced from 35; the app reads the insets from gpui_platform_android (WindowInsets).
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

    signingConfigs {
        if (signingPropsPath != null) {
            create("deluRelease") {
                val props = Properties()
                file(signingPropsPath).inputStream().use { props.load(it) }
                storeFile = file(requireNotNull(props.getProperty("storeFile")) { "signing.properties has no storeFile" })
                storeType = "pkcs12"
                storePassword = props.getProperty("storePassword")
                keyAlias = props.getProperty("keyAlias")
                keyPassword = props.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // The keychain release key, or no signature at all (-PdeluAllowUnsigned). Never the debug key.
            signingConfig = if (signingPropsPath != null) signingConfigs.getByName("deluRelease") else null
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
    // Predictive Back progress APIs (handleOnBackStarted/Progressed) need Activity 1.8.0+;
    // games-activity otherwise resolves 1.7.0 (delu 0154).
    implementation("androidx.activity:activity:1.9.3")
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
