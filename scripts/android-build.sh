#!/bin/zsh
# Build the Android debug APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# usage: scripts/android-build.sh            -> app/target/android/delu-pad-debug.apk
#        RELEASE=1 scripts/android-build.sh   -> delu-pad-release.apk (fat LTO, one codegen unit, stripped;
#                                                debug-signed, not a store build; slower to build)
#        COMPRESS_LIBS=1 scripts/android-build.sh  -> any variant with the library deflated in the APK (smaller download)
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
if [ -n "$RELEASE" ]; then profile=android-release; task=:app:assembleRelease; apk=release; else profile=android; task=:app:assembleDebug; apk=debug; fi
host=$app/android/app/src/main

cd "$app"
cargo ndk -t $abi -o "$host/jniLibs" build --profile $profile -p quiet_md --lib

# The demo library every first launch starts from (the same bundle as the web build).
mkdir -p "$host/assets"
python3 web/bundle.py web/delu-library "$host/assets/delu.qmdb"

cd android
[ -x ./gradlew ] || { echo "app/android/gradlew is missing (gradle wrapper --gradle-version 8.11.1)" >&2; exit 1; }
[ -n "$RELEASE$COMPRESS_LIBS" ] && extra=-PcompressLibs=true
./gradlew --no-daemon $task $extra
mkdir -p "$app/target/android"
cp app/build/outputs/apk/$apk/app-$apk.apk "$app/target/android/delu-pad-$apk.apk"
ls -la "$app/target/android/delu-pad-$apk.apk"
