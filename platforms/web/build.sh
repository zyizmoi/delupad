#!/bin/zsh
# Build the web demo (wasm32) into an output folder: delu_pad.js, the optimized
# wasm and index.html. Libraries go into <out>/libraries/ separately
# (platforms/web/bundle.py).
# usage: [FAST=1] platforms/web/build.sh <out dir>
# Needs: the wasm32 target (rust-toolchain.toml installs it), wasm-bindgen-cli matching
# Cargo.lock's wasm-bindgen (WASM_BINDGEN=<path> to override), wasm-opt (binaryen).
set -e
here=${0:A:h}; repo=${here:h:h}
# The whole web build (cargo, wasm-bindgen, wasm-opt) is one queued task (docs/development/build-queue.md).
# One dev-only proxy port for the page, the CSP and the compiled provider URL. Release builds name no localhost.
proxy_port=${DELU_PROXY_PORT:-8830}
case "$proxy_port" in
  ''|*[!0-9]*) echo "build.sh: DELU_PROXY_PORT must be a decimal port" >&2; exit 2 ;;
esac
if [ "${1:-}" = "--print-dev-connect" ]; then
  if [ -n "${FAST:-}" ]; then print -r -- "http://127.0.0.1:$proxy_port http://localhost:$proxy_port"; fi
  exit 0
fi
# A watcher (just web WATCH=1) stays a plain process; each rebuild it starts queues here.
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$repo/scripts/queue.sh" zsh "$here/build.sh" "$@"
fi
# Build-machine paths are remapped for the build, and a release page is scanned at the end (scripts/lib/build-paths.sh).
. "$repo/scripts/lib/build-paths.sh"
delu_remap_paths "$repo"
out=${1:?usage: platforms/web/build.sh <out dir>}
mkdir -p "$out"; out=${out:A}
# Drop generated output from earlier builds (renamed bundles would otherwise pile up and inflate the folder).
rm -rf "$out"/snippets "$out"/*.wasm(N) "$out"/*.js(N) "$out"/libraries
ver=$(grep -A1 '^name = "wasm-bindgen"$' "$repo/Cargo.lock" | sed -n 's/version = "\(.*\)"/\1/p')
wb=${WASM_BINDGEN:-$HOME/.local/wasm-bindgen-$ver/bin/wasm-bindgen}
[ -x "$wb" ] || { echo "need wasm-bindgen $ver: cargo install wasm-bindgen-cli --version $ver --root ~/.local/wasm-bindgen-$ver" >&2; exit 1; }
cd "$repo"
. "$repo/scripts/cargo-cache.sh"
# FAST=1: the everyday release profile and no wasm-opt, for quick rebuilds.
profile=${FAST:+release}; profile=${profile:-web}
# FAST builds also get the "via dev proxy" providers (feature dev-proxy); the release build never does.
features=(); # window.__delu (src/delu_reader/debug.rs, feature debug-api) is dev only too: it reads note text for any script on the page.
if [ -n "$FAST" ]; then features=(--features dev-proxy,dev-seed,debug-api); fi
# The Perf HUD is a dev overlay: only a quick build that asks for it passes the feature
# (`PERF_HUD=1`, set by scripts/web-dev.sh). The release build and CI's FAST build ask for nothing.
# Voice capture stays off in dev web builds too: no recipe passes the `voice` feature.
if [ -n "$FAST" ] && [ -n "${PERF_HUD:-}" ]; then features+=(--features perf-hud); fi
# The updater row is dev-only too: scripts/web-dev.sh sets UPDATER=1 for the quick build
# it serves; the release build and CI's FAST build never pass the feature (the shipped
# web build has no update row and makes no update request).
if [ -n "${UPDATER:-}" ]; then features+=(--features updater); fi
if [ -n "$FAST" ]; then
  DELU_PROXY_PORT=$proxy_port cargo build --profile $profile --target wasm32-unknown-unknown -p delu-pad --bin delu-pad "${features[@]}"
else
  cargo build --profile $profile --target wasm32-unknown-unknown -p delu-pad --bin delu-pad "${features[@]}"
fi
"$wb" --target web --no-typescript --out-name delu_pad --out-dir "$out" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/$profile/delu-pad.wasm"
if [ -z "$FAST" ] && command -v wasm-opt > /dev/null; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types \
    "$out/delu_pad_bg.wasm" -o "$out/delu_pad_bg.wasm.opt" && mv "$out/delu_pad_bg.wasm.opt" "$out/delu_pad_bg.wasm"
fi
# The build stamp (docs/development/versioning.md): version.json and a <meta name="delu-version"> so a
# bug report from a browser can say which build it is, and which UTC time it was built. About 150 bytes.
# The stamp is the watcher's own time: each rebuild takes a new one (scripts/web-dev.sh). It is written
# after cargo and never passed to it, so a rebuild with nothing new to compile compiles nothing; the web
# app reads the meta at startup (apps/delu-pad/src/buildinfo.rs). SOURCE_DATE_EPOCH makes it reproducible.
root=$repo
stamp=$("$root/scripts/version.sh" stamp)
pre=${stamp%%+*}
case "$pre" in *-nightly.*) channel=nightly ;; *-*) channel=beta ;; *) channel=stable ;; esac
commit=${DELU_BUILD_ID:-$(git -C "$root" rev-parse --short=7 HEAD 2>/dev/null || echo dev)}
commit_date=$(git -C "$root" log -1 --format=%cs 2>/dev/null || echo unknown)
printf '{"version":"%s","channel":"%s","commit":"%s","commit_date":"%s"}\n' "$stamp" "$channel" "$commit" "$commit_date" > "$out/version.json"
mkdir -p "$out/libraries"
mkdir -p "$out/icons"
cp "$here"/icons/* "$out/icons/"
cp "$here/index.html" "$here/manifest.webmanifest" "$out/"
# The licence files ship with the download; the page never fetches them.
cp "$repo/LICENSE" "$repo/THIRD_PARTY_NOTICES.md" "$repo/THIRD_PARTY.md" "$out/"
sed "s|name=\"delu-version\" content=\"[^\"]*\"|name=\"delu-version\" content=\"$stamp\"|" "$out/index.html" > "$out/index.html.tmp" && mv "$out/index.html.tmp" "$out/index.html"
cp "$here/icons/favicon.ico" "$out/favicon.ico"
# CSP: hash every inline script of the page (they change with the file, so the hashes are computed here), and
# let quick builds, never the release, reach the dev proxy and loopback (Delu Sync against a local server).
# DELU_WEB_CONNECT_ORIGINS (space-separated http(s) origins) adds build-time connect-src entries, e.g. a
# self-hosted Delu Sync server origin: the browser build can only reach origins this list names.
dev_connect=""; if [ -n "$FAST" ]; then dev_connect="http://127.0.0.1:$proxy_port http://localhost:$proxy_port http://localhost:* http://127.0.0.1:*"; else cp "$here/_headers" "$out/_headers"; fi
build_connect=${DELU_WEB_CONNECT_ORIGINS:-}
python3 - "$out/index.html" "$dev_connect" "$build_connect" <<'PY'
import base64, hashlib, re, sys
path, dev, extra = sys.argv[1], sys.argv[2], sys.argv[3]
for token in extra.split():
    if not re.fullmatch(r"https?://[A-Za-z0-9.-]+(:[0-9]+)?", token):
        sys.exit(f"build.sh: DELU_WEB_CONNECT_ORIGINS token is not a plain origin: {token!r}")
html = open(path, encoding="utf-8").read()
hashes = [
    "'sha256-" + base64.b64encode(hashlib.sha256(m.group(1).encode("utf-8")).digest()).decode() + "'"
    for m in re.finditer(r"<script(?![^>]*\ssrc=)[^>]*>(.*?)</script>", html, re.S)
]
html = html.replace("__SCRIPT_HASHES__", " ".join(hashes)).replace(" __DEV_CONNECT__", (" " + dev) if dev else "").replace(" __BUILD_CONNECT__", (" " + extra) if extra else "")
open(path, "w", encoding="utf-8").write(html)
PY
# A content hash in the wasm URL (QA 56 E1): the dev server marks the page and the JS no-cache,
# and a newer wasm can never share a browser cache entry with an older one. The query is part of
# the URL a host caches by; the static hosts ignore it for the file itself. Hash after wasm-opt,
# so the name changes with the bytes actually shipped.
wasm_hash=$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest()[:12])' "$out/delu_pad_bg.wasm")
python3 - "$out" "$wasm_hash" <<'PYHASH'
import sys
out, ver = sys.argv[1], sys.argv[2]
js = out + "/delu_pad.js"
text = open(js, encoding="utf-8").read()
# wasm-bindgen's own default: new URL('delu_pad_bg.wasm', import.meta.url).
text = text.replace("delu_pad_bg.wasm", f"delu_pad_bg.wasm?v={ver}")
open(js, "w", encoding="utf-8").write(text)
html = out + "/index.html"
text = open(html, encoding="utf-8").read()
text = text.replace('content="./delu_pad_bg.wasm"', f'content="./delu_pad_bg.wasm?v={ver}"')
open(html, "w", encoding="utf-8").write(text)
PYHASH
# The page's default library is the show-off demo (the same seed the desktop and Android first launches
# unpack); the mockup's 412-file parity library stays reachable as ?lib=delu in FAST builds only.
# Shipped (non-FAST) builds pack the seed with --no-delu: notes, pins and times only, no made-up
# Delu reads. FAST builds keep the annotated staging for the dev-served demo libraries (just web-demo).
demo=$(mktemp -d)
if [ -n "$FAST" ]; then
  python3 "$here/demo_library.py" "$demo/lib"
else
  python3 "$here/demo_library.py" "$demo/lib" --no-delu
fi
python3 "$here/bundle.py" "$demo/lib" "$out/libraries/delu-demo.qmdb"; rm -rf "$demo"
# The mockup parity library (delu-library plus filler notes, counts as in design/mockup.html;
# demo_filler.py writes Delu annotation sidecars into it) and its phone, tablet and graph
# variants exist for design checks in dev builds only. They are packed only under FAST: a
# shipped (non-FAST) build's bundles carry no made-up Delu reads in any library, which the
# check at the end of this script enforces.
if [ -n "$FAST" ]; then
  stage=$(mktemp -d); cp -R "$here/delu-library/." "$stage"; python3 "$here/demo_filler.py" "$stage"
  python3 "$here/bundle.py" "$stage" "$out/libraries/delu.qmdb"
  python3 "$here/parity_variant.py" "$stage" "$out/libraries/delu-phone.qmdb" phone
  python3 "$here/parity_variant.py" "$stage" "$out/libraries/delu-tablet.qmdb" tablet
  python3 "$here/graph_variant.py" "$stage" "$out/libraries/delu-graph.qmdb"
  rm -rf "$stage"
else
  python3 "$here/bundle.py" --check-no-delu "$out"/libraries/*.qmdb
fi
ls -la "$out/delu_pad_bg.wasm"
# The release page is the folder that gets uploaded: scan every file in it. A quick (FAST) dev build is never
# published and carries the dev proxy; it is not scanned.
if [ -z "$FAST" ]; then
  delu_build_paths_scan "$repo" "$out" || { echo "build.sh: the web build carries build-machine paths" >&2; exit 1; }
fi
