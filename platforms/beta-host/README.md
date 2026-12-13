# Beta hosting files

- `install.sh` — the one-line tester installer served at
  `https://beta.example.com/install.sh` (tested by
  `scripts/test-beta-host.sh`).
- Uploads go through the signed-in `cf` CLI (`cf r2 objects put`) via
  `scripts/beta-upload.sh`. No Wrangler config or login lives here.

Layout, owner setup and safety notes: `docs/beta/hosting.md`. Nothing
in this folder is uploaded or created by reading it; uploads happen
only through `scripts/beta-upload.sh --go` after the owner's go.
