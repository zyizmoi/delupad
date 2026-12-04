#!/bin/zsh
# Build the Android APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# usage: scripts/android-build.sh                    -> target/android/delu-pad-debug.apk (arm64-v8a)
#        VARIANT=release scripts/android-build.sh    -> target/android/delu-pad-release.apk
#        ABI=x86_64 scripts/android-build.sh         (an x86_64 emulator; the default is arm64-v8a)
# The release variant is the size build: profile android-release (opt-level s, fat LTO, one codegen
# unit, symbols stripped, panic=abort) and the library deflated inside the APK (COMPRESS_LIBS=0 keeps it
# stored). It is signed with the debug key: not a store build. Check its size against the budget with
# `scripts/size-gate.py apk target/android/delu-pad-release.apk`.
# Needs: cargo-ndk, the Android SDK with an NDK and a platform, a JDK 17+, and (first run) network
# access for Gradle and its dependencies. The pinned toolchain (rust-toolchain.toml) installs
# the aarch64-linux-android target; ABI=x86_64 also needs `rustup target add x86_64-linux-android`.
set -e
here=${0:A:h}; root=${here:h}
export PATH="$HOME/.cargo/bin:$PATH"
export ANDROID_HOME=${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d $ANDROID_HOME/ndk/* | sort -V | tail -1)}
export JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}
abi=${ABI:-arm64-v8a}
variant=${VARIANT:-debug}
host=$root/platforms/android/app/src/main
case $variant in
  debug) profile=android; task=:app:assembleDebug; compress=${COMPRESS_LIBS:-0}; apk=app/build/outputs/apk/debug/app-debug.apk ;;
  release) profile=android-release; task=:app:assembleRelease; compress=${COMPRESS_LIBS:-1}; apk=app/build/outputs/apk/release/app-release.apk ;;
  *) echo "VARIANT is debug or release, not $variant" >&2; exit 2 ;;
esac

cd "$root"
cargo ndk -t $abi -o "$host/jniLibs" build --profile $profile -p delu-pad --lib

# The demo library every first launch starts from (the same bundle as the web build).
mkdir -p "$host/assets"
python3 platforms/web/bundle.py platforms/web/delu-library "$host/assets/delu.qmdb"

cd platforms/android
[ -x ./gradlew ] || { echo "platforms/android/gradlew is missing (gradle wrapper --gradle-version 8.11.1)" >&2; exit 1; }
# The version comes from scripts/version.sh. A nightly build (DELU_PRERELEASE=nightly.YYYYMMDD, set by
# scripts/version.sh nightly-env) is the separate app app.delu.pad.nightly with its own code space.
if [ -n "${DELU_PRERELEASE:-}" ]; then
  : "${DELU_ANDROID_CODE:?DELU_ANDROID_CODE is missing (eval scripts/version.sh nightly-env)}"
  version_args=(-PdeluVersionName="$("$root/scripts/version.sh" core)-$DELU_PRERELEASE+${DELU_BUILD_ID:-dev}" -PdeluVersionCode="$DELU_ANDROID_CODE" -PdeluNightly=1)
else
  version_args=($("$root/scripts/version.sh" gradle-args))
fi
if [ "$compress" = 1 ]; then libs=-PcompressLibs=true; else libs=-PcompressLibs=false; fi
./gradlew --no-daemon ${version_args[@]+"${version_args[@]}"} $libs $task
mkdir -p "$root/target/android"
cp $apk "$root/target/android/delu-pad-$variant.apk"
ls -la "$root/target/android/delu-pad-$variant.apk"
