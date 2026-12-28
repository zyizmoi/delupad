# shellcheck shell=sh
# The finished Cloudflare sync server in a desktop package (docs/spec/sync-server-button.md), for the
# scripts that build one. Sourced by sh, bash and zsh.
#
#   delu_sync_server ROOT FEATURES   before the app's cargo build. FEATURES is what the app is built
#     with. A `beta` build (sync is locked there) gets no server and DELU_SYNC_SERVER_DIR is unset.
#     Any other build gets DELU_SYNC_SERVER_DIR, which apps/delu-pad/build.rs reads: the folder the
#     caller named (a finished server, the same bytes on every system, so it may be built once and
#     handed to a container or another machine), or else one built here by
#     scripts/sync-worker-build.sh. It fails, and the caller must stop, when there is none.
#
# Either folder must match its SHA256SUMS. sync-worker-build.sh writes that list only after the
# build-path guard passed, so a match says these are the files it checked, whole. It matters here
# because the app holds them compressed, where no later scan can read them.
delu_sync_server() {
  case ",$2," in
    *,beta,*)
      unset DELU_SYNC_SERVER_DIR
      return 0
      ;;
  esac
  if [ -z "${DELU_SYNC_SERVER_DIR:-}" ]; then
    "$1/scripts/sync-worker-build.sh" || {
      echo "sync-server.sh: this package carries the sync server for Set up with Cloudflare, and it could not be built (see above). Fix that, or name a finished one in DELU_SYNC_SERVER_DIR." >&2
      return 1
    }
    DELU_SYNC_SERVER_DIR=$1/crates/delu-sync-server/build
  fi
  # Absolute: build.rs runs in the app's folder.
  DELU_SYNC_SERVER_DIR=$(cd "$DELU_SYNC_SERVER_DIR" && pwd) || {
    echo "sync-server.sh: DELU_SYNC_SERVER_DIR names no folder" >&2
    return 1
  }
  (
    cd "$DELU_SYNC_SERVER_DIR" || exit 1
    grep -q ' index\.js$' SHA256SUMS && grep -q ' index_bg\.wasm$' SHA256SUMS || exit 1
    if command -v shasum >/dev/null; then shasum -a 256 -c SHA256SUMS; else sha256sum -c SHA256SUMS; fi
  ) >&2 || {
    echo "sync-server.sh: $DELU_SYNC_SERVER_DIR is not a finished server: its files do not match its SHA256SUMS (scripts/sync-worker-build.sh writes both)" >&2
    return 1
  }
  export DELU_SYNC_SERVER_DIR
}
