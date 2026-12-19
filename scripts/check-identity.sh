#!/bin/sh
# Refuses any git identity but the project's GitHub noreply address.
#
#   scripts/check-identity.sh --config        the author and committer git would use now (pre-commit)
#   scripts/check-identity.sh --message FILE  the Co-Authored-By trailers of a message may only name noreply addresses
#   scripts/check-identity.sh --range REV...  every author, committer and tagger in the given revisions or ranges (pre-push, CI)
#   scripts/check-identity.sh --all           the same over every ref of this clone
#
# The one allowed address is the line below. Change it only together with the repository's own git config
# (git config user.name / user.email, never --global). Exit 0 = clean, 1 = a refused identity (printed), 2 = bad use.
# A commit that only mentions a person in a Co-Authored-By trailer is fine when the address is a noreply one.

ALLOWED_EMAIL='68458835+zyizmoi@users.noreply.github.com'

refuse() {
  echo "check-identity: refused: $1" >&2
  echo "check-identity: only $ALLOWED_EMAIL may author or commit here." >&2
  echo "check-identity: fix it with: git config user.email '$ALLOWED_EMAIL' (in this repository, never --global)" >&2
  exit 1
}

mode=${1:-}
case $mode in
  --config)
    for var in GIT_AUTHOR_IDENT GIT_COMMITTER_IDENT; do
      ident=$(git var "$var") || exit 2
      email=${ident#*<}
      email=${email%%>*}
      [ "$email" = "$ALLOWED_EMAIL" ] || refuse "$var is <$email>"
    done
    ;;
  --message)
    file=${2:-}
    [ -f "$file" ] || { echo "usage: check-identity.sh --message FILE" >&2; exit 2; }
    bad=$(sed -n 's/^[Cc]o-[Aa]uthored-[Bb]y:.*<\([^>]*\)>.*$/\1/p' "$file" | grep -v -i -E '^[^@]*noreply@|@users\.noreply\.github\.com$' || true)
    [ -z "$bad" ] || refuse "a Co-Authored-By trailer names <$bad>"
    ;;
  --range | --all)
    shift
    if [ "$mode" = --all ]; then set -- --all; fi
    [ $# -gt 0 ] || { echo "usage: check-identity.sh --range REV..." >&2; exit 2; }
    # Commits: author and committer emails.
    bad=$(git log --format='%ae%n%ce' "$@" 2> /dev/null | sort -u | grep -v -x -F "$ALLOWED_EMAIL" || true)
    [ -z "$bad" ] || refuse "commits in the range name <$(printf '%s' "$bad" | head -n 1)>"
    # Annotated tags: tagger email (a lightweight tag has none).
    if [ "$mode" = --all ]; then
      bad=$(git for-each-ref --format='%(taggeremail)' refs/tags | sed -e 's/^<//' -e 's/>$//' | grep -v '^$' | sort -u | grep -v -x -F "$ALLOWED_EMAIL" || true)
      [ -z "$bad" ] || refuse "a tag is by <$(printf '%s' "$bad" | head -n 1)>"
    fi
    ;;
  *)
    echo "usage: check-identity.sh --config | --message FILE | --range REV... | --all" >&2
    exit 2
    ;;
esac
exit 0
