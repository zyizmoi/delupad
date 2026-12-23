# shellcheck shell=sh
# Build-machine paths: how they leave a build, and the check that none stayed in what ships.
# Sourced (not run) by every packaging script: release.sh (beta-mac.sh goes through it), mac-app.sh,
# linux-build.sh and its container script, linux-flatpak.sh, android-build.sh and platforms/web/build.sh.
# Written for bash, zsh and dash alike: no arrays, no local.
#
# Why: a release file used to hold the builder's home folder (dependency panic locations such as
# <home>/.cargo/registry/src/..., generated files in the target directory, shader and debug-info
# paths). Remapping them is the established practice, the same one rustc, Debian and Chromium use for
# reproducible builds (rustc --remap-path-prefix, clang/gcc -ffile-prefix-map); a finished file is then
# scanned by cargo xtask guard build-paths, which fails closed.
#
#   delu_remap_paths ROOT       set the remapping for every cargo and C compiler this shell starts
#   delu_build_paths_scan ROOT [--deny TEXT]... PATH...
#                               fail when any file under (or inside) PATH holds a build-machine path
#
# Cargo's own trim-paths profile option is the other way to do the first part, but it is unstable
# (nightly only) on the toolchain in rust-toolchain.toml, and the toolchain stays pinned to stable.
# So the flags are set here, once, for everything.
#
# What is remapped, and to what (rustc takes the LAST prefix that matches, so the prefixes go in by length,
# shortest first, and a folder inside another one wins: usually the home folder first, the target directory last):
#   $HOME                       /build-home   (a catch-all for any other file under the home folder)
#   the workspace (ROOT)        /delupad      (also vendor/)
#   RUSTUP_HOME                 /rustup
#   the Rust sysroot            /sysroot
#   CARGO_HOME                  /cargo        (registry/src/<crate>: where dependency panics point)
#   ANDROID_HOME, ANDROID_NDK_HOME when set: /android-sdk, /android-ndk
#   the target directory        /target       (generated files, build-script output)
#   Cargo's build folder        /build-dir    (OUT_DIR; see delu_bp_build_dir)
# Each is remapped in its symlink-free form too (macOS: /var is /private/var).
#
# Three traps, all handled here:
#  - RUSTFLAGS replaces the rustflags of .cargo/config.toml, and CARGO_ENCODED_RUSTFLAGS replaces
#    RUSTFLAGS. Flags the caller already set are kept, and ours are added after them.
#  - A path with a space breaks RUSTFLAGS' split on spaces, so CARGO_ENCODED_RUSTFLAGS (split on the
#    unit separator, 0x1f) is used; for C, CFLAGS and CXXFLAGS carry quoted words with
#    CC_SHELL_ESCAPED_FLAGS=1 (the cc crate, which the C dependencies' build scripts use).
#  - Setting flags changes every cargo fingerprint: the build rebuilds once, and the helper below builds
#    xtask without them so the everyday debug xtask is not rebuilt.

# delu_bp_one FROM TO: one prefix, kept with its length (see delu_bp_emit).
delu_bp_one() {
  delu_bp_list="${delu_bp_list}${#1}${delu_bp_tab}$1${delu_bp_tab}$2
"
}

# delu_bp_emit: the prefixes, shortest first, as the rustc flags and the C flags. rustc and the C compilers take
# the LAST prefix that matches, and a longer prefix is always the more specific one (a folder inside another),
# so sorting by length puts the home folder first and the target directory last, whatever sits inside what.
delu_bp_emit() {
  delu_bp_rust=''
  delu_bp_c=''
  delu_bp_ccc=''
  _bp_sorted=$(printf '%s' "$delu_bp_list" | sort -s -n -t "$delu_bp_tab" -k1,1)
  while IFS="$delu_bp_tab" read -r _bp_len _bp_from _bp_to; do
    [ -n "$_bp_from" ] || continue
    delu_bp_rust="${delu_bp_rust}${delu_bp_rust:+$delu_bp_us}--remap-path-prefix=$_bp_from=$_bp_to"
    # shellcheck disable=SC2016,SC2089 # the quotes are for the shell that cc parses with, not this one
    _bp_word=$(printf '%s' "-ffile-prefix-map=$_bp_from=$_bp_to" | sed "s/'/'\\\\''/g")
    # shellcheck disable=SC2089
    delu_bp_c="${delu_bp_c}${delu_bp_c:+ }'${_bp_word}'"
    # The same maps for the clang driver (it reads them from its environment, split at spaces).
    case $_bp_from in
      *[[:space:]]*) ;;
      *) delu_bp_ccc="${delu_bp_ccc}${delu_bp_ccc:+ }+-ffile-prefix-map=$_bp_from=$_bp_to" ;;
    esac
  done <<EOF
$_bp_sorted
EOF
  return 0
}

# delu_bp_add FROM TO: FROM (an absolute path, if it is set) and its symlink-free form, to TO.
delu_bp_add() {
  _bp_from=${1:-}
  case $_bp_from in /?*) ;; *) return 0 ;; esac
  _bp_from=${_bp_from%/}
  [ -n "$_bp_from" ] || return 0
  delu_bp_one "$_bp_from" "$2"
  _bp_real=$(cd "$_bp_from" 2>/dev/null && pwd -P) || _bp_real=
  if [ -n "$_bp_real" ] && [ "$_bp_real" != "$_bp_from" ]; then
    delu_bp_one "$_bp_real" "$2"
  fi
  return 0
}

# delu_bp_build_dir TARGET: a name for Cargo's build folder (build.build-dir: every OUT_DIR is in it) that says
# nothing about the builder. Some strings no remap reaches: OpenSSL, built from source (openssl-src), configures
# --prefix=OUT_DIR/openssl-build/install and compiles its engines and modules folders in as C string literals, and
# openssl-sys can move only --openssldir (OPENSSL_CONFIG_DIR), not the prefix. A fat-LTO link (--profile dist) may
# drop those strings; a --release link keeps them. The name is a link in /tmp to TARGET/build-dir: Cargo passes
# the link's name on, while the files stay in the target directory (removed with it, and a personal build's
# generated key stays there).
delu_bp_build_dir() {
  _bp_links=/tmp/delupad-$(id -u)
  mkdir -m 700 "$_bp_links" 2>/dev/null || true
  # /tmp is shared: only a real folder of this user's is used, so nobody else can point a build elsewhere.
  if [ -L "$_bp_links" ] || [ ! -d "$_bp_links" ] || [ -z "$(find "$_bp_links" -prune -user "$(id -u)")" ]; then
    echo "build-paths.sh: $_bp_links is not a folder of this user; remove it and run again" >&2
    return 1
  fi
  _bp_link=$_bp_links/$(printf '%s' "$1" | cksum | cut -d' ' -f1)
  mkdir -p "$1/build-dir" || return 1
  [ "$(readlink "$_bp_link")" = "$1/build-dir" ] || ln -sfn "$1/build-dir" "$_bp_link" || return 1
  CARGO_BUILD_BUILD_DIR=$_bp_link
  export CARGO_BUILD_BUILD_DIR
}

# --clang (a build whose C compiler is always clang, such as the NDK's): the C maps go through the driver's own
# environment (CCC_OVERRIDE_OPTIONS) and not through CFLAGS. A C library that records its compiler command line
# (OpenSSL's "compiler:" line) would otherwise carry the maps, and so the paths they remove.
delu_remap_paths() {
  _bp_root=${1:-}
  _bp_clang=${2:-}
  case $_bp_root in
    /?*) ;;
    *) echo "build-paths.sh: delu_remap_paths needs the absolute workspace root" >&2; return 1 ;;
  esac
  # Already done for this root (a script that runs another one): do not add the flags twice.
  if [ "${DELU_REMAP_PATHS:-}" = "$_bp_root" ]; then
    return 0
  fi
  delu_bp_us=$(printf '\037')
  delu_bp_tab=$(printf '\t')
  delu_bp_list=''
  _bp_home=${HOME:-}
  _bp_cargo=${CARGO_HOME:-$_bp_home/.cargo}
  _bp_rustup=${RUSTUP_HOME:-$_bp_home/.rustup}
  _bp_target=${CARGO_TARGET_DIR:-$_bp_root/target}
  case $_bp_target in /*) ;; *) _bp_target=$_bp_root/$_bp_target ;; esac
  _bp_sysroot=$(cd "$_bp_root" && "${RUSTC:-rustc}" --print sysroot 2>/dev/null) || _bp_sysroot=
  delu_bp_add "$_bp_home" /build-home
  delu_bp_add "$_bp_root" /delupad
  delu_bp_add "$_bp_rustup" /rustup
  delu_bp_add "$_bp_sysroot" /sysroot
  delu_bp_add "$_bp_cargo" /cargo
  delu_bp_add "${ANDROID_HOME:-}" /android-sdk
  delu_bp_add "${ANDROID_NDK_HOME:-}" /android-ndk
  delu_bp_add "$_bp_target" /target
  # A build folder the caller chose is kept; the guard still scans what comes out.
  [ -n "${CARGO_BUILD_BUILD_DIR:-}" ] || delu_bp_build_dir "$_bp_target" || return 1
  delu_bp_add "${CARGO_BUILD_BUILD_DIR:-}" /build-dir
  delu_bp_emit
  # The flags the caller already set come first and stay.
  _bp_base=${CARGO_ENCODED_RUSTFLAGS:-}
  if [ -z "$_bp_base" ] && [ -n "${RUSTFLAGS:-}" ]; then
    _bp_base=$(printf '%s' "$RUSTFLAGS" | tr -s ' ' "$delu_bp_us")
  fi
  CARGO_ENCODED_RUSTFLAGS="${_bp_base}${_bp_base:+$delu_bp_us}${delu_bp_rust}"
  DELU_REMAP_PATHS=$_bp_root
  if [ "$_bp_clang" = --clang ]; then
    CCC_OVERRIDE_OPTIONS="${CCC_OVERRIDE_OPTIONS:-}${CCC_OVERRIDE_OPTIONS:+ }${delu_bp_ccc}"
    export CARGO_ENCODED_RUSTFLAGS CCC_OVERRIDE_OPTIONS DELU_REMAP_PATHS
  else
    CFLAGS="${CFLAGS:-}${CFLAGS:+ }${delu_bp_c}"
    CXXFLAGS="${CXXFLAGS:-}${CXXFLAGS:+ }${delu_bp_c}"
    CC_SHELL_ESCAPED_FLAGS=1
    # shellcheck disable=SC2090 # CFLAGS holds quoted words on purpose (CC_SHELL_ESCAPED_FLAGS=1)
    export CARGO_ENCODED_RUSTFLAGS CFLAGS CXXFLAGS CC_SHELL_ESCAPED_FLAGS DELU_REMAP_PATHS
  fi
  echo "build-paths: the workspace, CARGO_HOME, the Rust sysroot, the target directory and the home folder are remapped to neutral names" >&2
  return 0
}

# delu_build_paths_scan ROOT [--deny TEXT]... PATH...: the guard (xtask/src/guard/build_paths.rs). No
# artefact is handed out before it passes; with no PATH it fails.
delu_build_paths_scan() {
  _bp_root=${1:-}
  shift
  _bp_xtask=${CARGO_TARGET_DIR:-$_bp_root/target}/debug/xtask
  # Always built (a no-op when current), so an old binary without the guard cannot answer. Without the
  # remapping flags: they are for the shipped build, and would rebuild everyday xtask.
  (cd "$_bp_root" && env -u CARGO_ENCODED_RUSTFLAGS -u RUSTFLAGS -u CFLAGS -u CXXFLAGS -u CC_SHELL_ESCAPED_FLAGS -u CCC_OVERRIDE_OPTIONS -u CARGO_BUILD_BUILD_DIR \
    cargo build -q -p xtask --locked) || return 1
  [ -x "$_bp_xtask" ] || { echo "build-paths.sh: $_bp_xtask was not built" >&2; return 1; }
  "$_bp_root/scripts/xtask.sh" guard build-paths "$@"
}

# The container's own paths, which a Linux build maps away: the host scan of a Linux file also refuses them.
# shellcheck disable=SC2034 # read by the scripts that source this file
delu_container_denials="--deny /work --deny /cargo-target --deny /usr/local/cargo --deny /usr/local/rustup"
