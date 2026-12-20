# shellcheck shell=sh
# Sourced by the repo's scripts and by every just recipe (scripts/just-shell.sh): the hook for an optional local
# setup that lives outside the repo, in ${DELUPAD_OVERLAY:-$HOME/.config/delupad}/env.sh. It is picked up when the
# file exists and ignored when it does not; a fresh clone needs nothing, and plain cargo runs plain cargo.
# delu_run_queued is the one hook the long build scripts call first: <command...> runs the command itself unless the
# local setup redefines it (for example to run it through its own job queue).
delu_run_queued() { return 0; }
delu_local_env=${DELUPAD_OVERLAY:-$HOME/.config/delupad}/env.sh
if [ -r "$delu_local_env" ]; then
  # shellcheck source=/dev/null
  . "$delu_local_env"
fi
unset delu_local_env
