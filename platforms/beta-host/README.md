# Beta hosting files

- `install.sh` — the one-line tester installer served at
  `https://beta.example.com/install.sh` (tested by
  `scripts/test-beta-host.sh`).
- `wrangler.jsonc` — names the `delupad-beta` R2 bucket for uploads.
  Never deployed as a Worker, holds no secret.
- `package.json` — pins the repo-local Wrangler used by
  `scripts/beta-upload.sh`. Install once with `npm install` here;
  never install Wrangler globally for this.

Layout, owner setup and safety notes: `docs/beta/hosting.md`. Nothing
in this folder is uploaded or created by reading it; uploads happen
only through `scripts/beta-upload.sh --go` after the owner's go.
