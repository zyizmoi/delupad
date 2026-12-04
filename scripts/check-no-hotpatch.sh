#!/usr/bin/env bash
# Fails if the dev-only `hotpatch` feature (subsecond, dx serve --hot-patch) can reach a release or CI build.
# It is allowed in scripts/mac-hot.sh, scripts/web-hot.sh, the justfile's hot recipes and docs only.
# Run by scripts/ci-local.sh (cicd/ci.yaml) and .github/workflows/ci.yml. See docs/research/research-hot-reload.md.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"
fail=0
bad() { echo "check-no-hotpatch: $1" >&2; fail=1; }

# 1. The feature is never a default feature of the app, and gpui's hot-reload only comes through it.
if awk '/^\[features\]/{f=1;next} /^\[/{f=0} f && /^default[ ]*=/ && /hotpatch|hot-reload/' app/Cargo.toml | grep -q .; then
  bad "app/Cargo.toml turns hotpatch or hot-reload on by default"
fi
if grep -n 'hot-reload' app/Cargo.toml | grep -v '^[0-9]*:hotpatch = ' | grep -v '^[0-9]*:#' | grep -q .; then
  bad "app/Cargo.toml enables gpui/hot-reload outside the hotpatch feature"
fi

# 2. No CI, release, packaging or build script names it (this script and the dev scripts may).
while IFS= read -r f; do
  case "$f" in scripts/mac-hot.sh|scripts/web-hot.sh|scripts/check-no-hotpatch.sh) continue ;; esac
  # CI files name this check script itself; that is not a use of the feature.
  if grep -n -e 'hotpatch' -e 'hot-patch' -e 'hot-reload' -e 'subsecond' "$f" | grep -v 'check-no-hotpatch' | grep -q .; then
    bad "$f mentions the hotpatch feature"
  fi
done < <(find .github cicd app/scripts app/packaging app/web/build.sh scripts -type f \
  \( -name '*.yml' -o -name '*.yaml' -o -name '*.sh' -o -name '*.ps1' -o -name '*.py' \) -not -path 'cicd/.dagu/*' 2>/dev/null)

# 3. The default dependency graph has no subsecond; the feature graph does (so the check is not vacuous).
tree() { (cd app && cargo tree -p quiet_md -e normal,build --prefix none "$@" 2>/dev/null); }
if tree | grep -q '^subsecond '; then bad "subsecond is in app's default dependency graph"; fi
if ! tree --features hotpatch | grep -q '^subsecond '; then bad "sanity: --features hotpatch has no subsecond (this check is stale)"; fi

if [ "$fail" = 0 ]; then echo "check-no-hotpatch: ok"; fi
exit "$fail"
