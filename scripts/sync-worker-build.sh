#!/bin/sh
# The finished Cloudflare sync server (docs/spec/sync-server-button.md): the files a Worker upload is made
# of, in crates/delu-sync-server/build, with the commit in COMMIT and the SHA-256 of each file, printed and kept in SHA256SUMS there
# (scripts/lib/sync-server.sh checks it). Nothing is deployed.
#
# The same commit gives the same files from any folder: the toolchain (rust-toolchain.toml), the crates
# (Cargo.lock) and worker-build's own tools are pinned, build-machine paths are remapped, and the guard
# refuses a file that still holds one.
# Not pinned: worker-build fetches wasm-bindgen, wasm-opt and esbuild by version alone, with no checksum,
# and uses a cached copy as it finds it.
#
# Needs: worker-build of the version below (cargo install worker-build --version <it> --locked). It fetches
# the matching wasm-bindgen, wasm-opt and esbuild itself.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/scripts/local-env.sh"
delu_run_queued "$root/scripts/sync-worker-build.sh" "$@"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"
# shellcheck source=lib/build-paths.sh
. "$root/scripts/lib/build-paths.sh"
# shellcheck source=lib/sync-server.sh
. "$root/scripts/lib/sync-server.sh"

# worker-build and the worker crate are released together, so Cargo.lock names the version.
want=$(grep -A1 '^name = "worker"$' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
have=$(worker-build --version 2>/dev/null | awk '{ print $NF }') || have=
if [ "$have" != "$want" ]; then
  echo "sync-worker-build.sh: needs worker-build $want, found '${have:-none}': cargo install worker-build --version $want --locked" >&2
  exit 1
fi
# Each of these would put another tool into the build, and so other bytes into the files.
unset WASM_BINDGEN_BIN WASM_OPT_BIN ESBUILD_BIN NO_MINIFY
# No compile cache: every object is made here, from this folder, so two builds that agree show the
# files can be repeated.
export RUSTC_WRAPPER=

out=$root/crates/delu-sync-server/build
rm -rf "$out"
delu_remap_paths "$root"
(cd crates/delu-sync-server && worker-build --release --features worker --locked)
delu_build_paths_scan "$root" "$out"
# The commit these files are of: a package takes them only into a build of the same one.
delu_sync_commit "$root" >"$out/COMMIT"

sum='shasum -a 256'
command -v shasum >/dev/null || sum=sha256sum
echo "SHA-256, in $out:"
# Written last, after the guard: a folder with this list is a checked one.
(cd "$out" && find . -type f ! -name 'SHA256SUMS*' | sed 's|^\./||' | LC_ALL=C sort \
  | while read -r made; do $sum "$made"; done) >"$out/SHA256SUMS.part"
mv "$out/SHA256SUMS.part" "$out/SHA256SUMS"
cat "$out/SHA256SUMS"
