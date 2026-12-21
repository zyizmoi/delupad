#!/usr/bin/env bash
# Flatpak bundle (Linux x86_64 or aarch64), packed from the tarball a Linux build produced: same
# binary, same stamp. With no flag it is the release bundle, with no key in it, like the other
# packaging scripts; a numbered beta carries the `beta` feature (scripts/linux-build.sh).
# A personal bundle (the owner's opencode-go key baked in) is built only with --personal, for the
# owner's Surface Go: the key never touches this script, a file or a log. linux-personal.sh pipes
# it from the delu-pad-personal keychain service into its build container's stdin, and only the
# finished tarball (which carries the key by design, like every personal artefact) reaches the
# packaging container on this host. Never run a personal bundle in a VM guest: the guest would
# hold the key. VM behaviour tests use --test-arm64 (a non-personal aarch64 test bundle, no
# provider connected) instead.
#
#   scripts/linux-flatpak.sh [--release] [--arch x86_64|aarch64]
#                                            release bundle to target/dist/linux (a fresh dist
#                                            build, never a -test or personal tarball)
#   scripts/linux-flatpak.sh --personal      personal x86_64 bundle, with the owner's key
#   scripts/linux-flatpak.sh --test-arm64    non-personal aarch64 test bundle for the Tart VM
#   scripts/linux-flatpak.sh --reuse-binary  skip the binary build, pack the newest tarball of this
#                                            checkout's build (same version and commit, and for a
#                                            numbered beta the beta feature)
#
# Packaging runs in the debian + flatpak-builder image
# (platforms/linux/Dockerfile.flatpak, --privileged for bubblewrap) under
# OrbStack/Docker on this Mac: x86_64 under Rosetta, aarch64 native. The
# manifest is platforms/linux/flatpak/app.delu.pad.yml (committed; it is the
# Flathub base). Runtime and SDK come from Flathub on first run and stay in
# the delu-pad-flatpak-cache volume. The whole run is one pueue task in the
# rust group (docs/development/build-queue.md) through scripts/queue.sh,
# except --reuse-binary packaging, which still queues.
#
# Install on the Surface Go (one-time runtime, then the bundle):
#   flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
#   flatpak install --user -y flathub org.freedesktop.Platform/x86_64/25.08 org.freedesktop.Sdk/x86_64/25.08
#   flatpak install --user -y ./delu-pad-<version>+<stamp>-personal-x86_64.flatpak
#   flatpak run app.delu.pad
set -euo pipefail
set +x

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/linux-flatpak.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
# shellcheck source=lib/channel.sh
. "$root/scripts/lib/channel.sh"
# shellcheck source=lib/build-paths.sh
. "$root/scripts/lib/build-paths.sh"

mode=release
reuse=0
arch=x86_64
platform=linux/amd64
while (( $# )); do
  case $1 in
    --test-arm64) mode="test"; platform="linux/arm64"; arch="aarch64" ;;
    --release) mode="release" ;;
    --personal) mode="personal" ;;
    --arch)
      [ -n "${2:-}" ] || { echo "--arch needs a value (x86_64 or aarch64)" >&2; exit 2; }
      case $2 in
        x86_64 | amd64) arch=x86_64; platform=linux/amd64 ;;
        aarch64 | arm64) arch=aarch64; platform=linux/arm64 ;;
        *) echo "--arch: x86_64 or aarch64, got '$2'" >&2; exit 2 ;;
      esac
      shift
      ;;
    --reuse-binary) reuse=1 ;;
    -h | --help)
      awk 'NR > 1 && /^set -/ { exit } NR > 1 && /^#/ { sub(/^# ?/, ""); print }' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
[ "$mode" != personal ] || [ "$arch" = x86_64 ] \
  || { echo "linux-flatpak: personal bundles are x86_64 only (scripts/linux-personal.sh builds no other arch)" >&2; exit 2; }

die() { echo "linux-flatpak: $*" >&2; exit 1; }
command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$channel" ] || die "no channel in rust-toolchain.toml"
dockerfile=$root/platforms/linux/Dockerfile.flatpak
[ -f "$dockerfile" ] || die "no $dockerfile"
df_hash=$(shasum -a 256 "$dockerfile" | awk '{print $1}' | cut -c1-12)
image="delu-pad-flatpak:$channel-$arch-$df_hash"
cache_volume=delu-pad-flatpak-cache
out=$root/target/dist/linux
stage=$root/target/flatpak-build/$arch
mkdir -p "$out" "$stage"

stamp=$("$root/scripts/version.sh" stamp); export DELU_STAMP="$stamp"
manifest=$root/platforms/linux/flatpak/app.delu.pad.yml
[ -f "$manifest" ] || die "no $manifest"

tarball=''
if (( reuse )); then
  case "$mode" in
    personal) want=$("$root/scripts/version.sh" artifact linux --format tar --personal --arch "$arch") ;;
    release) want=$("$root/scripts/version.sh" artifact linux --format tar --arch "$arch") ;;
    *) want=$("$root/scripts/version.sh" artifact linux --format tar --profile test --arch "$arch") ;;
  esac
  # The newest tarball of this very build: the name this checkout's would have (version, commit,
  # personal or test marker, arch), whatever its build time. So a release bundle never takes a -test
  # or personal artefact. (if, not case: macOS bash 3.2 misparses case inside $())
  untimed() { printf '%s\n' "$1" | sed -E 's/[0-9]{8}T[0-9]{4}Z//'; }
  tarball=$(ls -t "$out"/*-"$arch".tar.gz 2>/dev/null | while read -r f; do
    if [[ "$(untimed "${f##*/}")" == "$(untimed "$want")" ]]; then echo "$f"; fi
  done | head -1 || true)
  [ -n "$tarball" ] && [ -f "$tarball" ] \
    || die "no tarball of this build under $out, like $want (run without --reuse-binary)"
  # A numbered beta ships with sync greyed out; package-linux.sh records the features it built with.
  if [ "$mode" != personal ] && numbered_beta "$root"; then
    name=${tarball##*/}
    tar -xzOf "$tarball" "${name%.tar.gz}/share/applications/app.delu.pad.desktop" 2>/dev/null \
      | grep -qx 'X-Delu-Features=beta' \
      || die "$tarball was built without the beta feature, which a numbered beta ships with (run without --reuse-binary)"
  fi
  echo "linux-flatpak: reusing binary tarball $tarball (expected $want)"
else
  case "$mode" in
    personal)
      "$root/scripts/linux-personal.sh"
      want=$("$root/scripts/version.sh" artifact linux --format tar --personal --arch "$arch")
      ;;
    release)
      "$root/scripts/linux-build.sh" --arch "$arch"
      want=$("$root/scripts/version.sh" artifact linux --format tar --arch "$arch")
      ;;
    *)
      "$root/scripts/linux-build.sh" --arch aarch64 --profile test
      want=$("$root/scripts/version.sh" artifact linux --format tar --profile test --arch "$arch")
      tarball=$(ls -t "$out"/*test*"$arch".tar.gz 2>/dev/null | head -1 || true)
      [ -n "$tarball" ] && [ -f "$tarball" ] || die "test build produced no $arch tarball under $out"
      ;;
  esac
  [ "$mode" = test ] || tarball="$out/$want"
  [ -f "$tarball" ] || die "binary tarball missing: $tarball"
fi

bundle_name="${tarball##*/}"
bundle_name="${bundle_name%.tar.gz}.flatpak"

# The tarball is what the bundle is packed from, and --reuse-binary and --personal take one a build made earlier: it must be
# clean before it goes into a container, a bundle or a log. (The container's own paths are refused too.)
# shellcheck disable=SC2086,SC2154 # the denials are separate words, assigned in lib/build-paths.sh
delu_build_paths_scan "$root" $delu_container_denials "$tarball" \
  || die "$tarball carries build-machine paths; build it again with scripts/linux-build.sh, which remaps them"

echo "linux-flatpak: image $image ($platform, $arch)"
if ! docker image inspect "$image" >/dev/null 2>&1; then
  docker build --platform "$platform" -f "$dockerfile" -t "$image" "$root/platforms/linux" \
    2>&1 | tee "$root/target/flatpak-image-$arch.log"
else
  echo "linux-flatpak: image present"
fi

# Stage the packaging inputs under target/flatpak-build/<arch>: the staged
# tarball carries the key (personal), so it lives only there (git-ignored)
# and in the packaging container on this host.
rm -rf "$stage/build" "$stage/repo" "$stage/appdir"
mkdir -p "$stage/build"
cp "$tarball" "$stage/build/delu-pad-src.tar.gz"
cp "$root/platforms/linux/flatpak/app.delu.pad.metainfo.xml" "$stage/build/"

# Packing uses flatpak build-init/build-finish/build-export/build-bundle
# directly, not flatpak-builder: in this nested OrbStack container the
# builder's bubblewrap seccomp filter fails (prctl PR_SET_SECCOMP EINVAL),
# while the build-* tools need no sandbox. The runtime version and the
# finish-args (the sandbox permissions) are read from
# platforms/linux/flatpak/app.delu.pad.yml, the canonical Flathub source, so
# the two cannot drift; the file layout below mirrors its build-commands.
manifest=$root/platforms/linux/flatpak/app.delu.pad.yml
runtime_version=$(sed -n "s/^runtime-version: *['\"]\{0,1\}\([^'\"]*\)['\"]\{0,1\} *$/\1/p" "$manifest")
finish_args=$(awk '/^finish-args:/ { f = 1; next } f && /^  - / { sub(/^  - /, ""); printf "%s ", $0; next } f { exit }' "$manifest")
[ -n "$runtime_version" ] || die "no runtime-version in $manifest"
case "$finish_args" in
  *--share=*|*--socket=*) ;;
  *) die "no finish-args read from $manifest" ;;
esac
if printf '%s' "$finish_args" | grep -q '[^-a-zA-Z0-9=.,_/:~ ]'; then die "unexpected characters in the finish-args of $manifest: $finish_args"; fi
echo "linux-flatpak: packing $bundle_name (runtime $runtime_version from Flathub on first run; finish-args: $finish_args)"
docker run --rm --platform "$platform" --privileged \
  -v "$stage:/stage" \
  -v "$cache_volume:/var/lib/flatpak" \
  -e DELU_BUNDLE_NAME="$bundle_name" \
  -e DELU_ARCH="$arch" \
  -e DELU_RUNTIME="$runtime_version" \
  -e DELU_FINISH_ARGS="$finish_args" \
  "$image" bash -euc '
    flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --system -y flathub "org.freedesktop.Platform/$DELU_ARCH/$DELU_RUNTIME" "org.freedesktop.Sdk/$DELU_ARCH/$DELU_RUNTIME"
    rm -rf /stage/appdir /stage/repo /tmp/src
    flatpak build-init /stage/appdir app.delu.pad org.freedesktop.Sdk org.freedesktop.Platform
    mkdir -p /tmp/src
    tar -xzf /stage/build/delu-pad-src.tar.gz -C /tmp/src --strip-components=1
    # build-init layout: payload lives under files/ (the /app of the manifest)
    install -Dm755 /tmp/src/bin/delu-pad /stage/appdir/files/bin/delu-pad
    install -Dm755 /tmp/src/bin/delu /stage/appdir/files/bin/delu
    install -Dm644 /tmp/src/share/applications/app.delu.pad.desktop /stage/appdir/files/share/applications/app.delu.pad.desktop
    mkdir -p /stage/appdir/files/share/icons /stage/appdir/files/share/doc/delu-pad
    cp -a /tmp/src/share/icons/hicolor /stage/appdir/files/share/icons/
    install -Dm644 /tmp/src/LICENSE /tmp/src/THIRD_PARTY_NOTICES.md /tmp/src/THIRD_PARTY.md /stage/appdir/files/share/doc/delu-pad/
    install -Dm644 /stage/build/app.delu.pad.metainfo.xml /stage/appdir/files/share/metainfo/app.delu.pad.metainfo.xml
    # shellcheck disable=SC2086 # the finish-args are separate words, checked on the host
    flatpak build-finish --command=delu-pad $DELU_FINISH_ARGS /stage/appdir
    flatpak build-export /stage/repo /stage/appdir
    flatpak build-bundle /stage/repo "/stage/$DELU_BUNDLE_NAME" app.delu.pad
    # The finished bundle, unpacked the way a user gets it: install it and copy out what was installed, so the
    # host can scan the bundle'"'"'s real contents (an OSTree bundle cannot be read as it is).
    rm -rf /stage/verify
    flatpak install --system -y --bundle "/stage/$DELU_BUNDLE_NAME"
    cp -a "$(flatpak info --system --show-location app.delu.pad)" /stage/verify
    ls -la /stage/*.flatpak
  ' 2>&1 | tee "$root/target/flatpak-pack-$arch.log"

[ -f "$stage/$bundle_name" ] || die "packaging produced no $stage/$bundle_name (see $root/target/flatpak-pack-$arch.log)"
# The unpacked bundle, before it is copied to where bundles are collected.
# shellcheck disable=SC2086,SC2154 # the denials are separate words, assigned in lib/build-paths.sh
delu_build_paths_scan "$root" $delu_container_denials "$stage/verify" \
  || { rm -f "$stage/$bundle_name"; die "the Flatpak bundle carries build-machine paths; removed it"; }
cp "$stage/$bundle_name" "$out/$bundle_name"
(cd "$out" && shasum -a 256 "$bundle_name" > "$bundle_name.sha256")
echo "linux-flatpak: bundle $out/$bundle_name"
ls -la "$out/$bundle_name" "$out/$bundle_name.sha256"
case "$mode" in
  personal)
    cat <<EOF
linux-flatpak: install on the Surface Go:
  flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
  flatpak install --user -y flathub org.freedesktop.Platform/x86_64/$runtime_version org.freedesktop.Sdk/x86_64/$runtime_version
  flatpak install --user -y ./$bundle_name
  flatpak run app.delu.pad
EOF
    ;;
  test)
    echo "linux-flatpak: test bundle for the Tart VM (scripts/vm-flatpak-test.sh); never handed over"
    ;;
  release)
    echo "linux-flatpak: release bundle $bundle_name (non-personal; install with flatpak install --user ./$bundle_name)"
    ;;
esac
