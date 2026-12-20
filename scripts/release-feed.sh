#!/usr/bin/env bash
# Generate the signed beta feed staging tree for one numbered beta (macOS Sparkle
# appcast + shared signed manifest + update archives), ready for
# scripts/beta-upload.sh --feed-dir. Dry-run by default: it prints the plan and
# writes nothing. --go writes only the local staging tree under
# target/release-feed/<version>/; publishing stays beta-upload.sh's separate,
# owner-confirmed --go step. Nothing here deploys, uploads or touches DNS.
#
# Where things end up: the update archives are assets of the version's GitHub Release (the
# appcast enclosures and the manifest point at its download addresses, from
# scripts/lib/beta-host.sh); the appcast, the notes page and beta.json are pointers on the
# owner's install host (DELU_FEED_BASE below).
#
#   scripts/release-feed.sh 0.2.0-beta.2 --macos-zip <dist/...-macos-arm64-...zip>
#                           [--macos-zip <...x86_64 zip>] [--linux-appimage <file>]
#                           [--yank <version>]... [--go]
#
# Inputs are the artifacts scripts/release.sh already produces: the symlink-
# preserving zip of Delupad.app is Sparkle's package, and the same bytes are the
# manifest's macos artifact. One relay edits nothing twice: generate_appcast writes
# the appcast items (sparkle:version = CFBundleVersion build number) and this script
# signs every enclosure, the same archives for the manifest, and the manifest
# payload with sign_update, all with the one key in the macOS login keychain
# (service https://sparkle-project.org; vendor/sparkle/README.md). The private key
# is never printed or exported. Signing from the keychain may prompt once per tool
# (Allow) the first time on a new Mac; that prompt is the keychain doing its job.
#
# The feed host and public key come from the untracked .release-feed-local.sh
# (scripts/release-feed.local.example.sh); no host is hard-coded here. Beta is
# the only hosted channel: alpha and plain versions are refused outright, as
# alpha is never published (release-feed spec section 9.1).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"

VERSION=""
GO=0
MAC_ZIPS=()
LINUX_APPIMAGE=""
YANKS=()

die() { echo "release-feed.sh: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
  case $1 in
    --go) GO=1; shift ;;
    --dry-run) GO=0; shift ;;
    --macos-zip) [ $# -ge 2 ] || die "--macos-zip needs a file"; MAC_ZIPS+=("$2"); shift 2 ;;
    --linux-appimage) [ $# -ge 2 ] || die "--linux-appimage needs a file"; LINUX_APPIMAGE=$2; shift 2 ;;
    --yank) [ $# -ge 2 ] || die "--yank needs a version"; YANKS+=("$2"); shift 2 ;;
    -*) die "unknown flag $1 (see the header)" ;;
    *) [ -z "$VERSION" ] || die "version given twice"; VERSION=$1; shift ;;
  esac
done

[ -n "$VERSION" ] || die "give the beta version, e.g. 0.2.0-beta.2"
case $VERSION in
  *.*.*-beta.[0-9]*) ;;
  *) die "only a numbered beta version (0.2.0-beta.2) may be feed-published; alpha is never published and plain versions have no hosted feed yet" ;;
esac
[ ${#MAC_ZIPS[@]} -gt 0 ] || die "give at least one --macos-zip (the release.sh updater zip for this version)"

. scripts/lib/beta-host.sh
beta_host_load
FEED_BASE="https://$BETA_HOST/beta"
if [ -f .release-feed-local.sh ]; then
  . ./.release-feed-local.sh
  FEED_BASE=${DELU_FEED_BASE:-$FEED_BASE}
fi
case $FEED_BASE in
  *\<*) [ "$GO" = 0 ] || die ".release-feed-local.sh DELU_FEED_BASE still has a placeholder; fill it in (scripts/release-feed.local.example.sh)" ;;
esac
ROOT=${FEED_BASE%/beta}
ARTIFACT_BASE="$BETA_RELEASES_URL/download/v$VERSION"
NOTES_MD="docs/releases/$VERSION.md"
STAGE="target/release-feed/$VERSION"
WORK="target/release-feed/$VERSION.work"

for zip in "${MAC_ZIPS[@]}"; do  # nonempty-array (die above when none given)
  [ -f "$zip" ] || die "no such file: $zip"
  case $(basename "$zip") in
    "delu-pad-$VERSION+"*-macos-arm64*.zip | "delu-pad-$VERSION+"*-macos-x86_64*.zip) ;;
    *) die "$zip is not the $VERSION macOS zip (delu-pad-$VERSION+<stamp>-macos-<arch>....zip)" ;;
  esac
done
if [ -n "$LINUX_APPIMAGE" ]; then
  [ -f "$LINUX_APPIMAGE" ] || die "no such file: $LINUX_APPIMAGE"
fi

TOOLS="vendor/sparkle/bin"
for tool in generate_appcast sign_update; do
  [ -x "$TOOLS/$tool" ] || die "$TOOLS/$tool is missing (vendored Sparkle; vendor/sparkle/README.md)"
done

artifact_key() { # macos zip basename -> manifest key
  case $1 in
    *-macos-arm64*) echo "macos-arm64" ;;
    *-macos-x86_64*) echo "macos-x86_64" ;;
    *) echo "" ;;
  esac
}

printf 'Delupad release feed plan\n'
printf '  version:  %s\n' "$VERSION"
printf '  feed:     %s/appcast.xml (Sparkle) and %s/beta.json (shared manifest)\n' "$FEED_BASE" "$FEED_BASE"
printf '  notes:    %s/notes/%s.html\n' "$ROOT" "$VERSION"
printf '  mode:     %s\n' "$([ "$GO" = 1 ] && echo 'WRITE STAGING (local only; publishing stays beta-upload.sh --go)' || echo 'DRY RUN (nothing is written or signed; pass --go to write the staging tree)')"
SEEN_KEYS=""
for zip in "${MAC_ZIPS[@]}"; do  # nonempty-array
  key=$(artifact_key "$(basename "$zip")")
  [ -n "$key" ] || die "cannot read the arch from $zip"
  case " $SEEN_KEYS " in *" $key "*) die "two zips for $key" ;; esac
  SEEN_KEYS="$SEEN_KEYS $key"
  printf '  macos:    %s -> %s/%s (sha256 %s)\n' "$zip" "$ARTIFACT_BASE" "$(basename "$zip")" "$(shasum -a 256 "$zip" | cut -d' ' -f1)"
done
if [ -n "$LINUX_APPIMAGE" ]; then
  printf '  linux:    %s -> %s/%s (sha256 %s)\n' "$LINUX_APPIMAGE" "$ARTIFACT_BASE" "$(basename "$LINUX_APPIMAGE")" "$(shasum -a 256 "$LINUX_APPIMAGE" | cut -d' ' -f1)"
fi
for y in ${YANKS[@]+"${YANKS[@]}"}; do
  printf '  yanked:   %s\n' "$y"
done
printf '  signing:  Ed25519 from the macOS login keychain (generate_appcast + sign_update) %s\n' \
  "$([ "$GO" = 1 ] && echo 'at --go' || echo 'only at --go (dry-run touches no key)')"
printf '  order:    artifacts first, then appcast.xml, then beta.json last (the atomic pointer)\n'

if [ "$GO" = 0 ]; then
  printf 'Dry run: nothing was written, signed or uploaded.\n'
  exit 0
fi

# --- write the staging tree ---------------------------------------------------
rm -rf "$WORK" "$STAGE"
mkdir -p "$WORK" "$STAGE/releases/$VERSION" "$STAGE/notes"

# Release-notes page (the appcast links here and the manifest names it). Rendered
# from the release file when there is one; the text is reading material only.
python3 - "$VERSION" "$NOTES_MD" "$STAGE/notes/$VERSION.html" <<'PY'
import html, pathlib, sys
version, md_path, out = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
body = md_path.read_text(encoding="utf-8") if md_path.exists() else f"Delupad {version} is available."
page = (
    "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">"
    f"<title>Delupad {html.escape(version)}</title></head><body><pre>"
    + html.escape(body)
    + "</pre></body></html>\n"
)
out.write_text(page, encoding="utf-8")
PY

# Sparkle appcast from the same archives: generate_appcast builds the items (build
# number, minimum system version, hardware requirements, deltas when a previous
# archive is present, which a fresh workdir does not have). Enclosures are signed
# explicitly with sign_update in the pass below: in the 14 Dec 2026 rehearsal the
# pinned 2.11.0-beta.2 generate_appcast left enclosures unsigned from a key file,
# while sign_update signed and verified cleanly, and Sparkle's publishing guide
# documents manual signing as a supported path.
for zip in "${MAC_ZIPS[@]}"; do  # nonempty-array
  cp "$zip" "$WORK/"
  cp "$STAGE/notes/$VERSION.html" "$WORK/$(basename "$zip" .zip).html"
done
"$TOOLS/generate_appcast" "$WORK" \
  --download-url-prefix "$ARTIFACT_BASE/" \
  --release-notes-url-prefix "$ROOT/notes/"
[ -f "$WORK/appcast.xml" ] || die "generate_appcast wrote no appcast.xml in $WORK"

# One edit pass over the generated XML. Enclosure signatures cover the archives, not
# this file, so these edits do not invalidate them: the notes link is the versioned
# page, the human version is the full beta version (the bundle core strips it), the
# item title names the full version, and every enclosure gains its Ed25519 signature.
python3 - "$WORK/appcast.xml" "$VERSION" "$ROOT" "$WORK" "$TOOLS/sign_update" <<'PY'
import pathlib, re, subprocess, sys
path, version, root = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
work, sign_update = pathlib.Path(sys.argv[4]), sys.argv[5]
xml = path.read_text(encoding="utf-8")
notes = f"{root}/notes/{version}.html"
xml = re.sub(r"<sparkle:releaseNotesLink>.*?</sparkle:releaseNotesLink>",
             f"<sparkle:releaseNotesLink>{notes}</sparkle:releaseNotesLink>", xml)
xml = re.sub(r"<sparkle:shortVersionString>.*?</sparkle:shortVersionString>",
             f"<sparkle:shortVersionString>{version}</sparkle:shortVersionString>", xml)
xml = re.sub(r"(<item>\s*)<title>[^<]*</title>", rf"\1<title>Version {version}</title>", xml)

def signature_of(path: pathlib.Path) -> str:
    out = subprocess.run([sign_update, "-p", str(path)], capture_output=True, text=True, check=True).stdout
    m = re.search(r'sparkle:edSignature="([^"]+)"', out)
    if m:
        return m.group(1)
    bare = out.strip()
    if re.fullmatch(r"[A-Za-z0-9+/=]+", bare):
        return bare
    raise SystemExit(f"sign_update gave no signature for {path}")

def add_signature(match: re.Match) -> str:
    tag, url = match.group(0), match.group(1)
    if "edSignature" in tag:
        return tag
    name = url.rsplit("/", 1)[-1]
    local = work / name
    if not local.exists():
        raise SystemExit(f"enclosure {name} is not in {work}; refusing an unsigned appcast")
    return tag[:-2] + f' sparkle:edSignature="{signature_of(local)}" />'

xml = re.sub(r'<enclosure[^>]*url="([^"]+)"[^>]*/>', add_signature, xml)
if "edSignature" not in xml:
    raise SystemExit("no enclosure signature was added; refusing an unsigned appcast")
path.write_text(xml, encoding="utf-8")
print("appcast: notes link, full version and enclosure signatures applied")
PY
cp "$WORK/appcast.xml" "$STAGE/appcast.xml"
for zip in "${MAC_ZIPS[@]}"; do  # nonempty-array
  cp "$zip" "$STAGE/releases/$VERSION/"
done
# Delta files, when generate_appcast made any, ship beside their archives.
for delta in "$WORK"/*.delta; do
  [ -e "$delta" ] || continue
  cp "$delta" "$STAGE/releases/$VERSION/"
done
if [ -n "$LINUX_APPIMAGE" ]; then
  cp "$LINUX_APPIMAGE" "$STAGE/releases/$VERSION/"
fi
# Signed manifest: sign each artifact and the payload bytes with the keychain key
# (sign_update -p prints only the signature; the private key never leaves the keychain).
# The envelope is {payload, signature} over the exact payload bytes, the shape
# update::feed::evaluate verifies.
python3 - "$VERSION" "$ROOT" "$STAGE" "$WORK/manifest-payload.json" "$TOOLS/sign_update" "$ARTIFACT_BASE" ${YANKS[@]+"${YANKS[@]}"} <<'PY'
import base64, hashlib, json, pathlib, re, subprocess, sys, time
version, root, stage = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
payload_path, sign_update, artifact_base, yanked = pathlib.Path(sys.argv[4]), sys.argv[5], sys.argv[6], sys.argv[7:]

def signature_of(path: pathlib.Path) -> str:
    out = subprocess.run([sign_update, "-p", str(path)], capture_output=True, text=True, check=True).stdout
    # -p prints the bare base64 signature; without -p it is an XML fragment. Accept both.
    m = re.search(r'sparkle:edSignature="([^"]+)"', out)
    if m:
        return m.group(1)
    bare = out.strip()
    if re.fullmatch(r"[A-Za-z0-9+/=]+", bare):
        return bare
    raise SystemExit(f"sign_update gave no signature for {path}")

artifacts = {}
for path in sorted((stage / "releases" / version).iterdir()):
    if path.name.endswith(".delta"):
        continue
    if "-macos-arm64" in path.name:
        key = "macos-arm64"
    elif "-macos-x86_64" in path.name:
        key = "macos-x86_64"
    elif path.name.endswith(".AppImage"):
        arch = "aarch64" if "aarch64" in path.name else "x86_64"
        key = f"linux-{arch}-appimage"
    else:
        continue
    data = path.read_bytes()
    artifacts[key] = {
        "url": f"{artifact_base}/{path.name}",
        "sha256": hashlib.sha256(data).hexdigest(),
        "size": len(data),
        "signature": signature_of(path),
    }

# The short notes line: the first paragraph under "What's new" in the release
# file, else a plain sentence. Signed into the manifest (spec section 10.3).
notes = f"Delupad {version} is available."
md = pathlib.Path(f"docs/releases/{version}.md")
if md.exists():
    grab = False
    for line in md.read_text(encoding="utf-8").splitlines():
        if line.strip().lower().startswith("## what's new"):
            grab = True
            continue
        if grab and line.strip():
            notes = line.strip()[:280]
            break
        if grab and line.startswith("## "):
            break

inner = {
    "channel": "beta",
    "version": version,
    "pub_date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    "expires_unix": int(time.time()) + 14 * 86400,
    "notes": notes,
    "notes_url": f"{root}/notes/{version}.html",
    "artifacts": artifacts,
    "yanked": yanked,
}
payload = json.dumps(inner, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
payload_path.write_bytes(payload)
envelope = {"payload": base64.b64encode(payload).decode(), "signature": signature_of(payload_path)}
(stage / "beta.json").write_text(
    json.dumps(envelope, sort_keys=True, separators=(",", ":")) + "\n", encoding="utf-8")
print(f"manifest: {len(artifacts)} artifact(s) signed, expires in 14 days")
PY

printf 'Staging tree: %s\n' "$STAGE"
find "$STAGE" -type f | sort | sed 's/^/  /'
printf 'Publish with: scripts/beta-upload.sh --feed-dir %s <unsigned .dmg> [...] (review its dry run first; add --go --host after the owner says go)\n' "$STAGE"

