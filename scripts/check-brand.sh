#!/usr/bin/env bash
# Fails when an old brand asset or the old "d" tile comes back (CI step "brand"; see design/logo/INVENTORY.md).
#  1. No tracked file under the asset folders has the hash of a retired icon: the upstream fork's and placeholder
#     icons, the upstream hamster installer image, and the pre-dog-ear Delu icons.
#  2. The retired brand art paths do not exist.
#  3. The "d" letter tile is not drawn in the app shell, the mockups or docs/brief.html.
#  4. The files every platform needs are present.
#  5. The old name does not come back: no tracked file outside the exempt ones contains "quiet" in any
#     case (code, scripts, config, assets, plists, manifest, index.html, strings.xml, shared-mock guides).
#     Exempt: our own docs (*.md, docs/, design/), which explain what changed from the fork, the upstream
#     licence notice, THIRD_PARTY.md, and this script, and unmodified upstream Zed source (a local variable in gpui profiler/journal.rs) One allowlisted code line: LEGACY_STORE_DIR in
#     app/crates/core/src/store.rs, the old store folder name that an old library is moved out of once.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
fail=0
bad() { echo "brand check: $*" >&2; fail=1; }

# sha256  path-it-had (retired assets)
denied="$(cat <<'HASHES'
3f32dbe31f9763727cbc38d47f54be6fd270d31214427872aa554e4baf83554e  app/assets/branding/app-icon.png
7e36a518289912ae6ff81ff80d0071961e246b6be882b48f2b3734bfe63ed24d  app/assets/branding/app-icon.ico
be8954b92a2a2af00f7cbc90e8136c4b4a3ed9b050c3d91cbe441c97433c3138  app/web/icons/icon-512.png
7e2f665c11cbb33ba8389847d6ba4d7340ccc45268a812fdb72071bf4f002229  app/web/icons/icon-192.png
d9dc59309ba704c5195885b73967582f1fa6f486ddbb14e37321381679eabe31  app/web/icons/apple-touch-icon.png
452880d3f92a13e6fde73f344efc40024d6310a5ec4e3899bf4ce89c415e78ae  app/web/icons/icon-maskable-512.png
7e2f665c11cbb33ba8389847d6ba4d7340ccc45268a812fdb72071bf4f002229  app/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher.png
64dd67d9f4b92f8e7fffa22316fea51013a338c262466cbb5c26bf57c09d9eee  app/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png
6e630173ec84f1a6a5a15a110a554cbc0c85db1e2bfcaca5a44005240c5bc359  app/packaging/windows/wizard-logo.bmp
HASHES
)"
files=$(git ls-files --cached --others --exclude-standard app/assets app/web app/android/app/src/main/res app/packaging design/*.png design/mobile design/ideas | grep -E '\.(png|ico|bmp|icns|tiff|webp)$' || true)
if [ -n "$files" ]; then
  sums=$(printf '%s\n' "$files" | tr '\n' '\0' | xargs -0 shasum -a 256)
  while read -r sum name; do
    [ -n "$sum" ] || continue
    if grep -q "^$sum  " <<<"$sums"; then
      bad "a retired brand asset is back: $(grep "^$sum  " <<<"$sums" | cut -d' ' -f3-) (was $name)"
    fi
  done <<<"$denied"
fi

for p in app/assets/branding/hamster-source.png app/assets/branding/quiet-q app/web/icon.png; do
  [ ! -e "$p" ] || bad "retired brand art exists: $p"
done

if grep -nF '.child("d")' app/src/delu_shell.rs > /dev/null; then bad 'app/src/delu_shell.rs draws the "d" tile again'; fi
if grep -nE '<span class="logo">d</span>' design/mockup.html design/mockup-mobile.html design/mockup-ideas.build.mjs design/mockup-ideas.html docs/brief.html > /dev/null; then
  bad 'a mockup draws the "d" tile again'
fi
# the sidebar tile is the live mark: the small symbol's layers, drawn by app/src/delu_face.rs
if ! grep -q 'delu_face::face' app/src/delu_shell.rs; then bad "the sidebar tile no longer uses the logo symbol"; fi
for f in pad ear eyes-shut eyes-open; do
  [ -s "app/assets/branding/delu/$f.svg" ] || bad "the live mark's layer app/assets/branding/delu/$f.svg is missing"
done

for f in app/assets/branding/app-icon.png app/assets/branding/app-icon.ico app/assets/branding/app-icon-dev.png \
  app/assets/branding/delu-pad-symbol-small.svg app/packaging/windows/wizard-logo.bmp \
  app/web/icons/favicon.svg app/web/icons/favicon.ico app/web/icons/favicon-16.png app/web/icons/favicon-32.png \
  app/web/icons/apple-touch-icon.png app/web/icons/icon-192.png app/web/icons/icon-512.png app/web/icons/icon-maskable-512.png \
  app/web/icons/mask-icon.svg app/web/icons/og-image.png app/android/app/src/main/res/drawable/ic_launcher_monochrome.xml \
  app/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png; do
  [ -f "$f" ] || bad "missing $f (run scripts/brand-assets.sh)"
done
grep -q 'favicon.svg' app/web/index.html || bad "app/web/index.html does not link the SVG favicon"
grep -q 'monochrome' app/android/app/src/main/res/mipmap-anydpi-v26/ic_launcher.xml || bad "the Android adaptive icon has no monochrome layer"

# 5. The old name. -I skips binary files.
hits=$(git grep -nIi 'quiet' -- . ':!*.md' ':!docs' ':!design' ':!app/LICENSE-UPSTREAM' ':!scripts/check-brand.sh' ':!app/vendor/zed/crates/gpui/src/profiler/journal.rs' \
  | grep -vF 'const LEGACY_STORE_DIR: &str = ".quiet";' || true)
if [ -n "$hits" ]; then bad "the old name is back (outside the allowlist):"; printf '%s\n' "$hits" | head -20 >&2; fi
# The dev bundle says Delu Pad Dev.
grep -q '<string>Delu Pad Dev</string>' scripts/dev-bundle.sh || bad "scripts/dev-bundle.sh no longer names the dev app Delu Pad Dev"

[ $fail = 0 ] && echo "brand check passed"
exit $fail
