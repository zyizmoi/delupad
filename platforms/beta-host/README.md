# Beta hosting files

Where a beta lives: every release file (disk images, Linux tarballs, AppImages, update archives and
the generated `SHA256SUMS`) is an asset of one GitHub Release of zyizmoi/delupad, tagged
`v<version>`. The owner's install host serves two things only: `install.sh` and the update feed
(`/beta/appcast.xml`, `/beta/beta.json`, `/notes/<version>.html`). The host is a placeholder
that the owner has not named yet; it is written once, in `INSTALL_HOST` (no newline), and
`scripts/lib/beta-host.sh` and the app's install command (`apps/delu-pad/src/install_source.rs`)
read it from there.

- `INSTALL_HOST`: the install host, the one place it is named in code.
- `install.sh`: the one-line tester installer. It fetches `SHA256SUMS` and the file for this
  computer from `https://github.com/zyizmoi/delupad/releases`, the latest release or the tag in
  `DELU_BETA_TAG`, and checks the file against the sums (tested by `scripts/test-beta-host.sh`
  against a local folder that has GitHub's layout; nothing reaches the network).
- `worker/`: the `cf` Worker project that serves the install host from an R2 bucket. It was built
  to serve the release files too; those routes (`/releases/*`, `/SHA256SUMS`, the disk image
  paths) are unused now that the files are on GitHub. Tests run locally with `npm test` there;
  nothing deploys by reading it.

Publishing, run by the owner after "go" (`gh` and `cf` keep their own sign-in sessions; nothing
here runs by reading it):

```sh
scripts/beta-upload.sh <files>                     # dry run: checks everything, prints the plan
scripts/beta-upload.sh --go <files>                # draft release, asset-name check, publish as latest
scripts/beta-upload.sh --go --host [--feed-dir D] <files>   # and install.sh and the feed pointers to the install host
```

The tag must already exist on GitHub (`cicd/release-publish.yaml` tags and pushes it). A beta is
published as a normal release, not a prerelease, because `releases/latest/download` serves only
the newest normal release. Download counts are GitHub's own (`gh api repos/zyizmoi/delupad/releases`,
the `download_count` of each asset).
