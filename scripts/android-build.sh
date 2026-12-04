#!/bin/zsh
# Build the Android debug APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# usage: scripts/android-build.sh            -> app/target/android/delu-pad-debug.apk
#        ABI=x86_64 scripts/android-build.sh  (an x86_64 emulator; the default is arm64-v8a)
# Needs: cargo-ndk, the Android SDK with an NDK and a platform, a JDK 17+, and (first run) network
# access for Gradle and its dependencies. The pinned app toolchain (app/rust-toolchain.toml) installs
# the aarch64-linux-android target; ABI=x86_64 also needs `rustup target add x86_64-linux-android` in app/.
set -e
here=${0:A:h}; root=${here:h}; app=$root/app
export PATH="$HOME/.cargo/bin:$PATH"
export ANDROID_HOME=${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d $ANDROID_HOME/ndk/* | sort -V | tail -1)}
export JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}
abi=${ABI:-arm64-v8a}
host=$app/android/app/src/main

cd "$app"
cargo ndk -t $abi -o "$host/jniLibs" build --profile android -p quiet_md --lib

# The demo library every first launch starts from (the same bundle as the web build).
mkdir -p "$host/assets"
python3 web/bundle.py web/delu-library "$host/assets/delu.qmdb"

cd android
[ -x ./gradlew ] || { echo "app/android/gradlew is missing (gradle wrapper --gradle-version 8.11.1)" >&2; exit 1; }
# The version comes from scripts/version.sh. A nightly build (DELU_PRERELEASE=nightly.YYYYMMDD, set by
# scripts/version.sh nightly-env) is the separate app app.delu.pad.nightly with its own code space.
if [ -n "${DELU_PRERELEASE:-}" ]; then
  : "${DELU_ANDROID_CODE:?DELU_ANDROID_CODE is missing (eval scripts/version.sh nightly-env)}"
  version_args=(-PdeluVersionName="$("$root/scripts/version.sh" core)-$DELU_PRERELEASE+${DELU_BUILD_ID:-dev}" -PdeluVersionCode="$DELU_ANDROID_CODE" -PdeluNightly=1)
else
  version_args=($("$root/scripts/version.sh" gradle-args))
fi
./gradlew --no-daemon "${version_args[@]}" :app:assembleDebug
mkdir -p "$app/target/android"
cp app/build/outputs/apk/debug/app-debug.apk "$app/target/android/delu-pad-debug.apk"
ls -la "$app/target/android/delu-pad-debug.apk"
