#!/bin/zsh
# Build the Android APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# usage: scripts/android-build.sh                    -> target/android/delu-pad-debug.apk (arm64-v8a)
#        VARIANT=release scripts/android-build.sh    -> target/android/delu-pad-release.apk, signed with the
#                                                       release key from the macOS keychain
#        VARIANT=release FORMAT=aab scripts/android-build.sh  -> target/android/delu-pad-release.aab (same key)
#        VARIANT=release ALLOW_UNSIGNED=1 scripts/android-build.sh -> target/android/delu-pad-release-unsigned.apk
#                                                       (CI size checks only: no key, never installable, never published)
#        ABI=x86_64 scripts/android-build.sh         (an x86_64 emulator; the default is arm64-v8a)
#        scripts/android-build.sh --personal         -> target/android/delu-pad-personal-debug.apk:
#                                                       Perf HUD and the opencode-go key baked in from
#                                                       the personal keychain service, debug-signed (a
#                                                       dev build; never a release file). Add --preflight
#                                                       to compile-check without building the APK.
#        scripts/android-build.sh --clean            remove the personal key artifacts: the package's
#                                                       OUT_DIR for android, the jniLibs .so, the personal
#                                                       APK and the Gradle build outputs. No key needed.
# The personal key comes from the keychain service `delu-pad-personal` (scripts/keys.sh --service
# delu-pad-personal); the dev service `delu-pad-dev` is never a fallback.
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
export JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}
personal=0
preflight=0
clean=0
while (( $# )); do
  case $1 in
    --personal) personal=1 ;;
    --preflight) preflight=1 ;;
    --clean) clean=1 ;;
    -h|--help) sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
abi=${ABI:-arm64-v8a}
host=$root/platforms/android/app/src/main
if (( clean )); then
  case $abi in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) echo "ABI is arm64-v8a or x86_64, not $abi" >&2; exit 2 ;;
  esac
  echo "android-build.sh: removing the personal build artifacts for $abi (they carry the key)"
  if ! cargo clean -p delu-pad --target "$target"; then
    echo "android-build.sh: cargo clean failed; the OUT_DIR personal_key.rs may remain" >&2
    exit 1
  fi
  # cargo clean -p leaves the build script's OUT_DIR behind (the generated personal_key.rs), so
  # remove the package's build-script directories for this target as well.
  for d in "$root/target/$target"/*/build/delu-pad*(N); do
    rm -rf "$d" && echo "removed $d"
  done
  lib=$host/jniLibs/$abi/libdelu_pad.so
  if [ -e "$lib" ]; then rm -f "$lib" && echo "removed $lib"; else echo "no $lib"; fi
  apk_file=$root/target/android/delu-pad-personal-debug.apk
  if [ -e "$apk_file" ]; then rm -f "$apk_file" && echo "removed $apk_file"; else echo "no $apk_file"; fi
  # The Gradle output holds the same signed APK as target/android.
  build_dir=$root/platforms/android/app/build
  if [ -e "$build_dir" ]; then rm -rf "$build_dir" && echo "removed $build_dir"; else echo "no $build_dir"; fi
  exit 0
fi
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d $ANDROID_HOME/ndk/* | sort -V | tail -1)}
variant=${VARIANT:-debug}
if (( personal )) && [ "$variant" != debug ]; then
  echo "android-build.sh: --personal is a debug-signed dev build; never sign a release with the debug key" >&2
  exit 2
fi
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
if (( personal )) && [ "$format" != apk ]; then echo "android-build.sh: --personal builds an APK, not $format" >&2; exit 2; fi

# The personal build's features: the Perf HUD, and the key baked in by build.rs (app Cargo.toml
# `personal`). It is the debug variant, so Gradle signs with the debug key; a release file never is.
features=()
if (( personal )); then
  features=(--features personal,perf-hud)
  # The repo's CPU budget (docs/development/build-budget.md) for a heavy build on the owner's Mac.
  export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}
fi

# A release build needs the release key from the keychain (or ALLOW_UNSIGNED=1, an unsigned file for size
# checks). It never falls back to the debug key. Check before the long cargo build.
secrets=
cleanup() { [ -z "$secrets" ] || rm -rf "$secrets"; }
trap cleanup EXIT
# A Ctrl-C or a `pueue kill` must not leave the key file behind. zsh runs an EXIT trap only on a
# normal exit, so each signal cleans up and exits with the shell's conventional status.
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
trap 'cleanup; exit 129' HUP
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

# The personal build's key comes from the separate `delu-pad-personal` keychain service (never the
# dev service), into a private temp dir that the traps remove. build.rs reads the file; the key is
# not an argument or an environment value.
personal_service=delu-pad-personal
if (( personal )); then
  "$here/keys.sh" --service "$personal_service" has opencode-go \
    || { echo "no personal opencode-go key; add it with: scripts/keys.sh --service delu-pad-personal set opencode-go" >&2; exit 1; }
  secrets=$(umask 077; mktemp -d "${TMPDIR:-/tmp}/delu-android-personal.XXXXXX")
  ( umask 077; "$here/keys.sh" --service "$personal_service" get opencode-go > "$secrets/personal.key" )
  chmod 600 "$secrets/personal.key"
  export DELU_PERSONAL_KEY_FILE="$secrets/personal.key"
  export DELU_PERSONAL_PROVIDER=opencode-go
fi

cd "$root"
if (( preflight )); then
  echo "android-build.sh: cargo ndk -t $abi check --profile $profile -p delu-pad --lib ${features[*]+"${features[*]}"} (no APK)"
  cargo ndk -t $abi check --profile $profile -p delu-pad --lib --locked ${features[@]+"${features[@]}"}
  exit 0
fi
cargo ndk -t $abi -o "$host/jniLibs" build --profile $profile -p delu-pad --lib ${features[@]+"${features[@]}"}

# The demo library every first launch starts from: the bundle the desktop build embeds too
# (apps/delu-pad/demo/demo.qmdb, regenerated by platforms/web/demo_bundle.py; CI checks it
# against the seed). The app unpacks it into files/Demo on the first launch.
mkdir -p "$host/assets"
cp apps/delu-pad/demo/demo.qmdb "$host/assets/demo.qmdb"
rm -f "$host/assets/delu.qmdb"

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
# Gradle packages over the previous APK: zipflinger keeps the slot of a changed entry as virtual
# local headers and appends the new copy instead of compacting (ZipArchive.fillFreeLocation), so a
# rebuilt stored .so doubled the personal APK (66,980,582 -> 130,179,422 bytes, 6 Dec 2026). Removing
# the output makes packageDebug/packageRelease start a clean archive.
rm -f "$apk"
./gradlew --no-daemon ${version_args[@]+"${version_args[@]}"} ${sign_args[@]+"${sign_args[@]}"} $libs $task
mkdir -p "$root/target/android"
name=delu-pad-$variant
(( personal )) && name=delu-pad-personal-$variant
[ "$allow_unsigned" = 1 ] && name=$name-unsigned
out="$root/target/android/$name.$format"
cp $apk "$out"

# A compact APK is its payload plus a small central directory and signing block. Over 1.3 times its
# payload means it kept a padded slot (see above) or duplicated content: fail instead of shipping it.
if [ "$format" = apk ] && ! python3 "$root/scripts/size-gate.py" apk-payload "$out"; then
  rm -f "$out"
  echo "android-build.sh: removed $out; the APK kept dead space from packaging" >&2
  exit 1
fi

# The personal APK is a dev build: it must carry the Android debug certificate, read back from the
# file whatever Gradle did. A non-debug certificate here is refused.
if (( personal )); then
  apksigner=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)
  [ -n "$apksigner" ] || { rm -f "$out"; echo "android-build.sh: apksigner not found under $ANDROID_HOME/build-tools; cannot verify the personal APK" >&2; exit 1; }
  certs=$("$apksigner" verify --print-certs "$out" 2>&1) || { rm -f "$out"; echo "android-build.sh: the personal APK does not verify: $certs" >&2; exit 1; }
  case $certs in
    *"Android Debug"*) ;;
    *) rm -f "$out"; echo "android-build.sh: the personal APK is not signed with the Android debug key; refusing" >&2; exit 1 ;;
  esac
  printf '%s\n' "$certs" | grep -iE 'SHA-256 digest|SHA256:' | head -1
fi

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
