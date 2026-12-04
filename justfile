# Dev recipes. Hot-patching is dev only: see docs/research/research-hot-reload.md.

# Hot-patch the native macOS app on a scratch library (launches the GUI: owner only).
hot:
    scripts/mac-hot.sh

# Hot-patch the web build on http://127.0.0.1:8827/ (PORT=... to change).
hot-web:
    scripts/web-hot.sh

# Fail if the hotpatch feature can reach a release or CI build.
check-no-hotpatch:
    scripts/check-no-hotpatch.sh
