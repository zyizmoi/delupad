# Android build

A native Android app: the same GPUI program (`apps/delu-pad/src/main.rs`, built as the `delu_pad` cdylib from `src/android_lib.rs`) on the `gpui_android` backend (vendor patch 0061), loaded by a GameActivity host (platforms/android/, package `app.delu.pad`). The library is app-private storage (`files/Demo`), seeded on first launch from the demo bundle in the APK's assets (`assets/demo.qmdb`, packed from `platforms/web/delu-demo` by `platforms/web/demo_bundle.py`; src/bundle.rs, src/welcome.rs, src/android.rs). The desktop build embeds the same bundle for its first launch.

One-time tools: `cargo install cargo-ndk`, `rustup target add aarch64-linux-android`, the Android SDK with an NDK (tested with 30.0.16248370), platform 36 and build-tools, a JDK 17+ (`JAVA_HOME`), and network access for Gradle's first run.

```sh
scripts/android-build.sh                      # -> target/android/delu-pad-<stamp>-arm64-debug.apk (arm64-v8a)
adb install -r target/android/delu-pad-latest.apk   # the stable link to that file
adb shell am start -n app.delu.pad/.MainActivity
```

The Rust side builds with `--profile android` (opt-level 2, no LTO, about a minute) and Gradle only packages it. Logs: `adb logcat -s delu:V RustStdoutStderr:V AndroidRuntime:E`. The debug APK is 74.9 MB (the stored `libdelu_pad.so` is 71.2 MB). `VARIANT=release scripts/android-build.sh` builds the size variant (profile `android-release`: opt-level s, fat LTO, one codegen unit, symbols stripped, panic=abort; the library deflated in the APK): 23.5 MB (`.so` 45.7 MB), measured 4 Dec 2026. It takes about 20 minutes with the machine free. A release build needs a signing properties file (`DELU_SIGNING_PROPS=<file>`; Gradle reads the key from it), and the script refuses a release file signed with the debug key. `ALLOW_UNSIGNED=1 VARIANT=release scripts/android-build.sh` builds an unsigned release file for the size gate only, and that file must not be installed or published. `scripts/size-gate.py apk` checks it against the 60 MB budget.

Choices: targetSdk 34 and `WindowCompat.setDecorFitsSystemWindows(true)` keep the surface inside the system bars; `src/delu_mobile/` handles the keyboard height and safe-area insets, so the bars sit above the on-screen keyboard and clear the notch and gesture zone; `adjustResize` shrinks the surface when the keyboard opens; the activity handles configuration changes itself, so rotation resizes the window without recreating it.

Folders, git, power: "Open folder…" opens the Storage Access Framework tree picker (`MainActivity.java`, `Saf.java`, `src/android/saf.rs`). A picked folder is mirrored into `files/shared/<name>` and rescanned when the app opens, returns to the foreground and leaves it (a SAF tree cannot be watched); the three-way plan (shared folder, mirror, last-sync manifest; a conflict keeps both files) is `delu_sync::shared`. Git sync is the same `delu-git` over libgit2 with OpenSSL built for the NDK; its CA certificates are loaded from the system store from memory (that OpenSSL has no file I/O), and the token is kept by the Keystore secret store. Battery and Battery Saver feed the reader's power gates over JNI (`src/android/power.rs`). A developer can check git on a device by creating `files/probe-git` (first line may be an https URL to clone); the result is logged.

Gaps: a very short `adb input tap` does not click buttons (a 120 ms press does; real fingers not tested); no `x86_64` or `armv7` build was tried. Phone and tablet layouts come from `src/delu_mobile/` size classes.
