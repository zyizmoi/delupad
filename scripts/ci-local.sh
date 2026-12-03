#!/bin/zsh
# Runs the local CI DAG (cicd/ci.yaml, a mirror of .github/workflows/ci.yml) with Dagu.
# Exits non-zero when a step fails. Dagu's data and logs go to cicd/.dagu (gitignored). See cicd/README.md.
set -e
root=${0:A:h:h}
command -v dagu > /dev/null || { echo "dagu is not installed (see cicd/README.md)" >&2; exit 127; }
cd "$root"
DAGU_HOME="$root/cicd/.dagu" exec dagu start cicd/ci.yaml
