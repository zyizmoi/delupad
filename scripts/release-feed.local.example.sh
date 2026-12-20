# shellcheck shell=sh
# shellcheck disable=SC2034 # sourced config: both variables are read by the scripts that source this file
# Template for the untracked release-feed config. Copy it to the repo root as
# `.release-feed-local.sh` (git-ignored; never commit the copy):
#
#   cp scripts/release-feed.local.example.sh .release-feed-local.sh
#
# then replace the public key placeholder (the feed base is already the install host's). `scripts/release.sh` (WITH_UPDATER=1 dev builds),
# `scripts/mac-dev.sh` source it; the maintainer's release-feed script reads the same file. The real feed
# URL lives in that untracked copy; this template shows the install host's feed directory.
#
# DELU_FEED_BASE: the beta host's feed directory (no trailing slash), e.g.
#   https://delupad.app/beta
# The appcast is $DELU_FEED_BASE/appcast.xml, the signed manifest is
# $DELU_FEED_BASE/beta.json, and the notes page is $DELU_FEED_BASE/../notes/<version>.html.
# The signed update archives are not on this host: they are assets of the version's GitHub
# Release (the release-feed script points the appcast and the manifest at them).
DELU_FEED_BASE="https://delupad.app/beta"

# DELU_RELEASE_PUBKEY_B64: the Ed25519 public key of the Sparkle signing keypair
# (44 base64 chars). The private key never leaves the macOS keychain: run
# `vendor/sparkle/bin/generate_keys` once on the release Mac (it stores the
# private key in the login keychain and prints this public key; running it
# again prints the same key). The public key is not secret, but it is pinned
# from this untracked config, not from tracked sources, for the same reason
# as the feed URL above.
DELU_RELEASE_PUBKEY_B64="<44-char-base64-public-key>"
