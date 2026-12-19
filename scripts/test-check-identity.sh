#!/bin/sh
# Proves scripts/check-identity.sh accepts the noreply identity and refuses every other one.
# Runs in a throwaway repository under TMPDIR; touches no config of this repository or the global one.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
check="$here/check-identity.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/check-identity.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
good='68458835+zyizmoi@users.noreply.github.com'
fail() { echo "test-check-identity: $*" >&2; exit 1; }

cd "$tmp"
git init -q .
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
git config user.name 'Delupad contributors'
git config user.email "$good"
git config commit.gpgsign false

sh "$check" --config || fail "the noreply identity was refused"
echo a > a && git add a && git commit -q -m 'one'
sh "$check" --range HEAD || fail "a clean history was refused"

# A configured address that is not the noreply one is refused.
git config user.email 'someone@example.org'
if sh "$check" --config 2> /dev/null; then fail "a foreign configured address was accepted"; fi
# So is a foreign committer or author through the environment.
git config user.email "$good"
if GIT_COMMITTER_EMAIL=x@example.org sh "$check" --config 2> /dev/null; then fail "a foreign committer was accepted"; fi
if GIT_AUTHOR_EMAIL=x@example.org sh "$check" --config 2> /dev/null; then fail "a foreign author was accepted"; fi

# A commit made with another address is found by --range and --all.
echo b > b && git add b
GIT_AUTHOR_EMAIL=x@example.org GIT_COMMITTER_EMAIL=x@example.org git commit -q -m 'two'
if sh "$check" --range HEAD 2> /dev/null; then fail "a foreign commit was accepted in --range"; fi
if sh "$check" --all 2> /dev/null; then fail "a foreign commit was accepted in --all"; fi
sh "$check" --range HEAD~1 || fail "the clean part of the history was refused"

# A foreign tagger is found by --all.
git reset -q --hard HEAD~1
GIT_COMMITTER_EMAIL=x@example.org git tag -a -m t v-foreign
if sh "$check" --all 2> /dev/null; then fail "a foreign tagger was accepted"; fi
git tag -d v-foreign > /dev/null
sh "$check" --all || fail "a clean clone was refused"

# Co-Authored-By trailers: noreply addresses pass, a personal address does not.
printf 'x\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n' > m1
sh "$check" --message m1 || fail "a noreply trailer was refused"
printf 'x\n\nCo-Authored-By: A Person <a.person@example.org>\n' > m2
if sh "$check" --message m2 2> /dev/null; then fail "a personal trailer was accepted"; fi
echo "test-check-identity: ok"
