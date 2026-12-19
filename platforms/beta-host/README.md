# Beta hosting files

- `install.sh` — the one-line tester installer served at
  `https://beta.example.com/downloads/install.sh` (tested by
  `scripts/test-beta-host.sh`).
- `worker/` — the `cf` Worker project that serves the beta files from
  the R2 bucket at `beta.example.com` and counts downloads in
  Workers Analytics Engine. Tests run locally with `npm test` there;
  nothing deploys by reading it.
- Uploads go through the signed-in `cf` CLI (`cf r2 objects put`) via
  `scripts/beta-upload.sh`. Download counts are read back with
  `scripts/beta-downloads.sh`.

Layout, owner setup and safety notes: `docs/beta/hosting.md`. Nothing
in this folder is uploaded, deployed or created by reading it; uploads
happen only through `scripts/beta-upload.sh --go` and the Worker only
through `cf deploy` in `worker/`, both after the owner's go.
