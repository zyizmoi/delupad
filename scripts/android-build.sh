#!/bin/zsh
# Build the Android APK: the Rust cdylib (cargo-ndk), the demo library, then Gradle.
# Every output is named from the build stamp (scripts/version.sh stamp, e.g.
# 0.1.0+20261207T0412Z.befd573): the version, the UTC build time, the commit and -dirty when the tree
# has changes; a release at a tag drops the commit, never the time.
# usage: scripts/android-build.sh                    -> target/android/delu-pad-<stamp>-arm64-debug.apk
#                                                       (with the Perf HUD; the release variant never has it)
#                                                       (plus the stable link target/android/delu-pad-latest.apk)
#        VARIANT=release scripts/android-build.sh    -> target/android/delu-pad-<stamp>-arm64-release.apk,
#                                                       signed with the release key from the macOS keychain
#        VARIANT=release FORMAT=aab scripts/android-build.sh  -> target/android/delu-pad-<stamp>-arm64-release.aab
#        VARIANT=release ALLOW_UNSIGNED=1 scripts/android-build.sh -> target/android/delu-pad-<stamp>-arm64-release-unsigned.apk
#                                                       (CI size checks only: no key, never installable, never published)
#        DELU_APP_FEATURES=beta scripts/android-build.sh    -> the closed-beta build (sync greyed out, as in
#                                                       the Mac and Linux beta packages); a numbered beta's
#                                                       release build has it by default
#        ABI=x86_64 scripts/android-build.sh         (an x86_64 emulator; the default is arm64-v8a)
#        scripts/android-build.sh --personal --symbols -> the same with the symbol table kept (a
#                                                       profiling build for the phone's stack
#                                                       samples and backtraces: CARGO_PROFILE_ANDROID_STRIP=none),
#                                                       named ...-debug-symbols.apk; debug only
#        scripts/android-build.sh --trace            -> the same debug APK with the `trace-slices` feature:
#                                                       a frame's phases as ATrace slices for a Perfetto
#                                                       recording (docs/development/phone-trace.md). The
#                                                       sections cost nothing unless the device traces.
#        scripts/android-build.sh --personal         -> target/android/delu-pad-<stamp>-personal-arm64-debug.apk:
#                                                       Perf HUD and the opencode-go key baked in from
#                                                       the personal keychain service, debug-signed (a
#                                                       dev build; never a release file). Add --preflight
#                                                       to compile-check without building the APK.
#        scripts/android-build.sh --clean            remove the personal key artifacts: the package's
#                                                       OUT_DIR for android, the jniLibs .so, the personal
#                                                       APKs and the Gradle build outputs. No key needed.
# The personal key comes from the keychain service `delu-pad-personal` (scripts/keys.sh --service
# delu-pad-personal); the dev service `delu-pad-dev` is never a fallback.
# The release variant is the size build: profile android-release (opt-level s, fat LTO, one codegen
# unit, symbols stripped, panic=abort) and the library deflated inside the APK (COMPRESS_LIBS=0 keeps it
# stored). The release key is kept in the keychain (scripts/android-keystore.sh setup); the build
# writes it to a private temp dir for Gradle and deletes it on exit. A release build is never signed with
# the debug key: with no release key it stops, and a finished APK or AAB whose certificate is a debug
# certificate is refused (privacy audit F10). Check the size against the budget with
# `scripts/size-gate.py apk target/android/delu-pad-release-latest.apk`.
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
. "$here/lib/channel.sh"
# Build-machine paths are remapped for the build, and the finished APK or AAB is scanned (scripts/lib/build-paths.sh).
. "$here/lib/build-paths.sh"
export ANDROID_HOME=${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}
export JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}
personal=0
symbols=0
trace=0
preflight=0
clean=0
while (( $# )); do
  case $1 in
    --personal) personal=1 ;;
    --symbols) symbols=1 ;;
    --trace) trace=1 ;;
    --preflight) preflight=1 ;;
    --clean) clean=1 ;;
    -h|--help) sed -n '2,31p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
abi=${ABI:-arm64-v8a}
case $abi in
  arm64-v8a) target=aarch64-linux-android ;;
  x86_64) target=x86_64-linux-android ;;
  *) echo "ABI is arm64-v8a or x86_64, not $abi" >&2; exit 2 ;;
esac
host=$root/platforms/android/app/src/main
if (( clean )); then
  echo "android-build.sh: removing the personal build artifacts for $abi (they carry the key)"
  if ! cargo clean -p delu-pad --target "$target"; then
    echo "android-build.sh: cargo clean failed; the OUT_DIR personal_key.rs may remain" >&2
    exit 1
  fi
  # cargo clean -p leaves the build script's OUT_DIR behind (the generated personal_key.rs), so
  # remove the package's build-script directories for this target as well.
  for d in "${CARGO_BUILD_BUILD_DIR:-$root/target}/$target"/*/build/delu-pad*(N); do
    rm -rf "$d" && echo "removed $d"
  done
  lib=$host/jniLibs/$abi/libdelu_pad.so
  if [ -e "$lib" ]; then rm -f "$lib" && echo "removed $lib"; else echo "no $lib"; fi
  # Every personal APK, whatever stamp it carries, and the stable link beside them.
  personal_apks=("$root/target/android"/*-personal-*.apk(N))
  if (( ${#personal_apks} )); then
    rm -f -- "${personal_apks[@]}" && printf 'removed %s\n' "${personal_apks[@]}"
  else
    echo "no personal APK in target/android"
  fi
  # The Gradle output holds the same signed APK as target/android.
  build_dir=$root/platforms/android/app/build
  if [ -e "$build_dir" ]; then rm -rf "$build_dir" && echo "removed $build_dir"; else echo "no $build_dir"; fi
  exit 0
fi
# One stamp for the whole build: the file names, the manifest's versionName and About agree even if the
# tree changes during the cargo build (scripts/version.sh reads these three back when set). A nightly
# gets its code space from nightly-env; a later nightly must carry the larger versionCode.
if [ -n "${DELU_PRERELEASE:-}" ] && [ -z "${DELU_BUILD_NUMBER:-}" ]; then
  echo "android-build.sh: a nightly needs DELU_BUILD_NUMBER (eval scripts/version.sh nightly-env)" >&2
  exit 2
fi
stamp=$("$here/version.sh" stamp)
DELU_BUILD_NUMBER=$("$here/version.sh" build-number)
export DELU_STAMP="$stamp" DELU_BUILD_NUMBER
export DELU_BUILD_ID=$("$here/version.sh" build-id)
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d $ANDROID_HOME/ndk/* | sort -V | tail -1)}
variant=${VARIANT:-debug}
if (( symbols )) && [ "$variant" != debug ]; then
  echo "android-build.sh: --symbols is a profiling build and is debug only; a release never keeps the symbol table" >&2
  exit 2
fi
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

# The personal build bakes in the key from build.rs (app Cargo.toml `personal`); every debug
# build, personal or not, has the Perf HUD. It is the debug variant, so Gradle signs with the debug
# key; a release file never is.
features=()
feature_list=()
# Every debug APK is a dev build and carries the Perf HUD (Ctrl+Shift+P); the release variant
# never does, and the feature is not a default of the app either.
if [ "$variant" = debug ]; then
  feature_list+=(perf-hud) # debug only: a release variant adds no dev features
fi
# A profiling build keeps the symbol table so a phone trace or a backtrace names our functions;
# it costs APK size (about 45 MB) and nothing in memory, since symbols are outside every load
# segment.
if (( symbols )); then
  export CARGO_PROFILE_ANDROID_STRIP=none
fi
if (( personal )); then
  feature_list+=(personal)
  # The repo's CPU budget (docs/development/build-budget.md) for a heavy build on the owner's Mac.
  # Unconditional: scripts/cargo-cache.sh fills an unset CARGO_BUILD_JOBS with the single-build default.
  export CARGO_BUILD_JOBS=3
fi
# `--trace` for a build that can record a phone trace; the personal build has it through perf-hud.
if (( trace )); then
  feature_list+=(trace-slices)
fi
# The closed-beta feature. A numbered beta's release APK is the one testers get, so it has it
# unasked (scripts/lib/channel.sh); debug and personal builds keep live sync for development.
app_features=${DELU_APP_FEATURES:-}
if [ -z "$app_features" ] && [ "$variant" = release ] && numbered_beta "$root"; then app_features=beta; fi
case $app_features in
  '') ;;
  beta) feature_list+=(beta) ;;
  *) echo "DELU_APP_FEATURES is beta or unset for an APK, not $app_features" >&2; exit 2 ;;
esac
if (( ${#feature_list} )); then
  features=(--features "${(j:,:)feature_list}")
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
# After ANDROID_HOME and ANDROID_NDK_HOME are set, so the toolchain's own folders are remapped too. cargo-ndk keeps
# the rustflags it finds (it adds its linker flags to CARGO_ENCODED_RUSTFLAGS).
# OpenSSL, built from source for the NDK, writes its install folder (inside the build script's OUT_DIR) into the
# library as a string macro that no path remap reaches. A neutral, fixed build folder keeps it free of the
# builder's names. Not for a personal build: its OUT_DIR holds the provider key, which stays under target/.
(( personal )) || export CARGO_BUILD_BUILD_DIR=/tmp/delupad-android-build
delu_remap_paths "$root" --clang
if (( preflight )); then
  echo "android-build.sh: cargo ndk -t $abi check --profile $profile -p delu-pad --lib ${features[*]+"${features[*]}"} (no APK)"
  cargo ndk -t $abi check --profile $profile -p delu-pad --lib --locked ${features[@]+"${features[@]}"}
  exit 0
fi
cargo ndk -t $abi -o "$host/jniLibs" build --profile $profile -p delu-pad --lib --locked ${features[@]+"${features[@]}"}

# The demo library every first launch starts from: the bundle the desktop build embeds too
# (apps/delu-pad/demo/demo.qmdb, regenerated by platforms/web/demo_bundle.py; CI checks it
# against the seed). The app unpacks it into files/Demo on the first launch.
mkdir -p "$host/assets"
cp apps/delu-pad/demo/demo.qmdb "$host/assets/demo.qmdb"
rm -f "$host/assets/delu.qmdb"
# The project licence and the upstream MIT notice travel inside the APK, as in every other package.
mkdir -p "$host/assets/legal"
cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$root/THIRD_PARTY.md" "$host/assets/legal/"

cd platforms/android
[ -x ./gradlew ] || { echo "platforms/android/gradlew is missing (gradle wrapper --gradle-version 8.11.1)" >&2; exit 1; }
# The version comes from the one stamp above: versionName <version>+<UTC time>[.<sha7>[-dirty]] and
# versionCode the build number (strictly increasing; docs/development/versioning.md). A nightly
# (DELU_PRERELEASE set by scripts/version.sh nightly-env) is the separate app app.delu.pad.nightly
# with its own code space.
if [ -n "${DELU_PRERELEASE:-}" ]; then
  version_args=(-PdeluVersionName="$stamp" -PdeluVersionCode="$DELU_BUILD_NUMBER" -PdeluNightly=1)
else
  version_args=($("$here/version.sh" gradle-args))
fi
if [ "$compress" = 1 ]; then libs=-PcompressLibs=true; else libs=-PcompressLibs=false; fi
# Gradle packages over the previous APK: zipflinger keeps the slot of a changed entry as virtual
# local headers and appends the new copy instead of compacting (ZipArchive.fillFreeLocation), so a
# rebuilt stored .so doubled the personal APK (66,980,582 -> 130,179,422 bytes, 6 Dec 2026). Removing
# the output makes packageDebug/packageRelease start a clean archive.
rm -f "$apk"
./gradlew --no-daemon ${version_args[@]+"${version_args[@]}"} ${sign_args[@]+"${sign_args[@]}"} $libs $task
mkdir -p "$root/target/android"
# The stamped name, and the stable …-latest link beside it (docs/development/versioning.md).
name=$(
  args=("$format" --abi "$abi" --variant "$variant")
  (( personal )) && args+=(--personal)
  (( symbols )) && args+=(--symbols)
  [ "$allow_unsigned" = 1 ] && args+=(--unsigned)
  "$here/version.sh" artifact "${args[@]}"
)
alias_name=$(
  args=("alias" --format "$format" --variant "$variant")
  (( personal )) && args+=(--personal)
  (( symbols )) && args+=(--symbols)
  [ "$allow_unsigned" = 1 ] && args+=(--unsigned)
  "$here/version.sh" artifact "${args[@]}"
)
out="$root/target/android/$name"
cp $apk "$out"
ln -sfn "$name" "$root/target/android/$alias_name"
# A failed check below must not leave a link that names a broken build.
drop() { rm -f "$out" "$root/target/android/$alias_name"; }

# A compact APK is its payload plus a small central directory and signing block. Over 1.3 times its
# payload means it kept a padded slot (see above) or duplicated content: fail instead of shipping it.
if [ "$format" = apk ] && ! python3 "$root/scripts/size-gate.py" apk-payload "$out"; then
  drop
  echo "android-build.sh: removed $out; the APK kept dead space from packaging" >&2
  exit 1
fi

# The manifest must carry the version the file name claims: read it back from the APK, whatever Gradle
# did. The file name and the manifest both come from the stamp above, so a mismatch is a bug.
if [ "$format" = apk ]; then
  aapt2=$(ls -d "$ANDROID_HOME"/build-tools/*/aapt2 2>/dev/null | sort -V | tail -1)
  [ -n "$aapt2" ] || { drop; echo "android-build.sh: aapt2 not found under $ANDROID_HOME/build-tools; cannot verify the APK's version" >&2; exit 1; }
  badging=$("$aapt2" dump badging "$out" 2>&1) || { drop; echo "android-build.sh: cannot read the APK's manifest: $badging" >&2; exit 1; }
  manifest_version=$(printf '%s\n' "$badging" | sed -n "s/^package: name='[^']*' versionCode='\([0-9]*\)' versionName='\([^']*\)'.*/\1 \2/p" | head -1)
  if [ "$manifest_version" != "$DELU_BUILD_NUMBER $stamp" ]; then
    drop
    echo "android-build.sh: the APK manifest says versionCode/versionName '$manifest_version', not '$DELU_BUILD_NUMBER $stamp'" >&2
    exit 1
  fi
fi

# The personal APK is a dev build: it must carry the Android debug certificate, read back from the
# file whatever Gradle did. A non-debug certificate here is refused.
if (( personal )); then
  apksigner=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)
  [ -n "$apksigner" ] || { drop; echo "android-build.sh: apksigner not found under $ANDROID_HOME/build-tools; cannot verify the personal APK" >&2; exit 1; }
  certs=$("$apksigner" verify --print-certs "$out" 2>&1) || { drop; echo "android-build.sh: the personal APK does not verify: $certs" >&2; exit 1; }
  case $certs in
    *"Android Debug"*) ;;
    *) drop; echo "android-build.sh: the personal APK is not signed with the Android debug key; refusing" >&2; exit 1 ;;
  esac
  printf '%s\n' "$certs" | grep -iE 'SHA-256 digest|SHA256:' | head -1
fi

# A release file must carry a real, non-debug signature. Read it back from the file, whatever Gradle did.
if [ "$variant" = release ] && [ "$allow_unsigned" != 1 ]; then
  if [ "$format" = apk ]; then
    apksigner=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)
    [ -n "$apksigner" ] || { drop; echo "android-build.sh: apksigner not found under $ANDROID_HOME/build-tools; cannot verify the signature" >&2; exit 1; }
    certs=$("$apksigner" verify --print-certs "$out" 2>&1) || { drop; echo "android-build.sh: the release APK does not verify: $certs" >&2; exit 1; }
  else
    certs=$("$JAVA_HOME/bin/keytool" -printcert -jarfile "$out" 2>&1) || { drop; echo "android-build.sh: the release AAB is not signed: $certs" >&2; exit 1; }
  fi
  case $certs in
    *"Android Debug"*) drop; echo "android-build.sh: the release file is signed with the Android debug key; refusing" >&2; exit 1 ;;
  esac
  printf '%s\n' "$certs" | grep -iE 'SHA-256 digest|SHA256:' | head -1
fi
# No build-machine path in what is handed out: every file inside the APK or AAB, native library and dex included.
# A failing file is removed with its link, so it cannot be installed or uploaded by mistake.
# A personal build is not scanned: it holds the builder's own key, never leaves this machine, and is built under
# target/ (above), so OpenSSL's strings name that folder.
(( personal )) || delu_build_paths_scan "$root" "$out" || {
  drop
  echo "android-build.sh: removed $out; it carried build-machine paths" >&2
  exit 1
}
ls -la "$out" "$root/target/android/$alias_name"

# Keep only the newest personal APK and the newest symbols APK: each stamped debug build is about 64 MB and
# nothing reads an old one (the -latest links name the newest). Runs after every check above, so a failed
# build never prunes a good APK.
newest() { [ "$#" -gt 0 ] || return 0; ls -t "$@" 2> /dev/null | head -1; }
keep_personal=$(newest "$root"/target/android/*-personal-arm64-debug.apk(N))
keep_symbols=$(newest "$root"/target/android/*-personal-arm64-debug-symbols.apk(N))
for f in "$root"/target/android/*-personal-arm64-*.apk(N); do
  [ -f "$f" ] && [ ! -L "$f" ] || continue
  case "$f" in "$keep_personal" | "$keep_symbols") continue ;; esac
  rm -f -- "$f" && echo "android-build.sh: pruned old APK $f"
done
