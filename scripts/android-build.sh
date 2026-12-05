#!/bin/zsh
# Build the Android APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# usage: scripts/android-build.sh                    -> target/android/delu-pad-debug.apk (arm64-v8a)
#        VARIANT=release scripts/android-build.sh    -> target/android/delu-pad-release.apk, signed with the
#                                                       release key from the macOS keychain
#        VARIANT=release FORMAT=aab scripts/android-build.sh  -> target/android/delu-pad-release.aab (same key)
#        VARIANT=release ALLOW_UNSIGNED=1 scripts/android-build.sh -> target/android/delu-pad-release-unsigned.apk
#                                                       (CI size checks only: no key, never installable, never published)
#        ABI=x86_64 scripts/android-build.sh         (an x86_64 emulator; the default is arm64-v8a)
# The release variant is the size build: profile android-release (opt-level s, fat LTO, one codegen
# unit, symbols stripped, panic=abort) and the library deflated inside the APK (COMPRESS_LIBS=0 keeps it
# stored). The release key is kept in the keychain (scripts/android-keystore.sh setup); the build
# writes it to a private temp dir for Gradle and deletes it on exit. A release build is never signed with
# the debug key: with no release key it stops, and a finished APK or AAB whose certificate is a debug
# certificate is refused (privacy audit F10). Check the size against the budget with
# `scripts/size-gate.py apk target/android/delu-pad-release.apk`.
# Needs: cargo-ndk, the Android SDK with an NDK and a platform, a JDK 17+, and (first run) network
# access for Gradle and its dependencies. The pinned toolchain (rust-toolchain.toml) installs
# the aarch64-linux-android target; ABI=x86_64 also needs `rustup target add x86_64-linux-android`.
set -e
here=${0:A:h}; root=${here:h}
# The whole APK (cargo-ndk and Gradle) is one queued task (docs/development/build-queue.md).
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/android-build.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "${0:A:h}/cargo-cache.sh"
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
format=${FORMAT:-apk}
case $format in
  apk) ;;
  aab)
    [ "$variant" = release ] || { echo "FORMAT=aab is for VARIANT=release" >&2; exit 2 ;}
    task=:app:bundleRelease; apk=app/build/outputs/bundle/release/app-release.aab ;;
  *) echo "FORMAT is apk or aab, not $format" >&2; exit 2 ;;
esac
allow_unsigned=${ALLOW_UNSIGNED:-0}
if [ "$allow_unsigned" = 1 ] && [ "$variant" != release ]; then echo "ALLOW_UNSIGNED is for VARIANT=release" >&2; exit 2; fi
if [ "$allow_unsigned" = 1 ] && [ "$format" = apk ]; then apk=app/build/outputs/apk/release/app-release-unsigned.apk; fi

# A release build needs the release key from the keychain (or ALLOW_UNSIGNED=1, an unsigned file for size
# checks). It never falls back to the debug key. Check before the long cargo build.
secrets=
cleanup() { [ -z "$secrets" ] || rm -rf "$secrets"; }
trap cleanup EXIT
sign_args=()
if [ "$variant" = release ]; then
  if [ "$allow_unsigned" = 1 ]; then
    echo "ALLOW_UNSIGNED=1: building an unsigned release file for size checks. Do not install or publish it." >&2
    sign_args=(-PdeluAllowUnsigned=true)
  else
    "$here/android-keystore.sh" check || { echo "android-build.sh: no usable release key; a release build is never signed with the debug key. Run scripts/android-keystore.sh setup" >&2; exit 1; }
    secrets=$(umask 077; mktemp -d "${TMPDIR:-/tmp}/delu-android-sign.XXXXXX")
    "$here/android-keystore.sh" materialize "$secrets"
    sign_args=(-PdeluSigningProps="$secrets/signing.properties")
  fi
fi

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
./gradlew --no-daemon ${version_args[@]+"${version_args[@]}"} ${sign_args[@]+"${sign_args[@]}"} $libs $task
mkdir -p "$root/target/android"
name=delu-pad-$variant
[ "$allow_unsigned" = 1 ] && name=$name-unsigned
out="$root/target/android/$name.$format"
cp $apk "$out"

# A release file must carry a real, non-debug signature. Read it back from the file, whatever Gradle did.
if [ "$variant" = release ] && [ "$allow_unsigned" != 1 ]; then
  if [ "$format" = apk ]; then
    apksigner=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)
    [ -n "$apksigner" ] || { rm -f "$out"; echo "android-build.sh: apksigner not found under $ANDROID_HOME/build-tools; cannot verify the signature" >&2; exit 1; }
    certs=$("$apksigner" verify --print-certs "$out" 2>&1) || { rm -f "$out"; echo "android-build.sh: the release APK does not verify: $certs" >&2; exit 1; }
  else
    certs=$("$JAVA_HOME/bin/keytool" -printcert -jarfile "$out" 2>&1) || { rm -f "$out"; echo "android-build.sh: the release AAB is not signed: $certs" >&2; exit 1; }
  fi
  case $certs in
    *"Android Debug"*) rm -f "$out"; echo "android-build.sh: the release file is signed with the Android debug key; refusing" >&2; exit 1 ;;
  esac
  printf '%s\n' "$certs" | grep -iE 'SHA-256 digest|SHA256:' | head -1
fi
ls -la "$out"
