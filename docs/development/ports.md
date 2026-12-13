# Dev-server ports

Many agents run web builds and servers in parallel worktrees. Every script that serves on a port runs `scripts/port-check.sh` first. It never shares or steals a port.

| Port | Owner | Started by |
| --- | --- | --- |
| 8791 | main watch build, for the owner and QA | `just web` on main |
| 8792 | demo: the show-off library (`platforms/web/delu-demo`) as the default library | `just web-demo` on main |
| 8830 | dev proxy (only the app's endpoints, and only pages on the web dev page's port: 8791 unless `PAGE_PORT` says otherwise). `PROXY_PORT` moves it and the page's build-time URL/CSP together | `just proxy`, `just web-ai` |
| 8099 | Dagu UI | `just ci-ui` |
| 8819 | fake LLM server (test fixture only: the dev-key setup check) | `python3 scripts/fake-llm-server.py` from `scripts/test-dev-keys.sh` |
| 8840 and up | agents, assigned by the coordinator | `just web PORT=8840` |

## What happens when a port is taken

The script fails before it builds or binds. The message names the PID, its cwd and its command, and suggests a free port:

```
port-check: web-dev: port 8840 is already in use by PID 4242 (cwd /path/to/worktree): python3 -m http.server 8840 ...
port-check: pick a free port, for example PORT=8841 (or AUTO_PORT=1 to take the next free one). Ports: docs/development/ports.md
```

With `AUTO_PORT=1` the script takes the next free port above the requested one (never a reserved port) and prints it. `just web-ai` prints the page URL with the port it picked.

```
just web PORT=8840              # fails if 8840 is taken
just web PORT=8840 AUTO_PORT=1  # moves to 8841 if 8840 is taken
just proxy --port 8845          # same guard for the proxy
python3 scripts/fake-llm-server.py --port 8846  # the test fixture, never an app run
```

Watch mode is unaffected: the check runs once at start, not on each rebuild. Scripts that bind port 0 (`tools/harness`) cannot clash and are not guarded.

## QA: serve the CI web build

Main CI's `app-web` step leaves a quick web build for QA in the main-ci worktree (the main checkout's
`internal-worktrees/main-ci`) at `target/ci-web/<short sha>/`, with `qa-stamp.txt` naming the commit, the
flags and the build time. It is the build `scripts/web-dev.sh` makes: FAST (release profile, no wasm-opt,
`dev-proxy,dev-seed,debug-api`), the demo library by default and the FAST-only `?lib=delu-phone`,
`?lib=delu-tablet` and `?lib=delu-graph`. CI must not carry the Perf HUD (`guard no-perf-hud`), so the
overlay is the one difference from `just web`. The directory is a copy-on-write clone (`cp -c`) of
`target/web-ci`, so it costs no extra disk, and the three newest commits are kept.

```sh
cd /path/to/main-checkout/internal-worktrees/main-ci
python3 scripts/web-serve.py --directory target/ci-web/<short sha> --port <agent port>
```

Read `qa-stamp.txt` and `version.json` in that directory and name the commit in the QA entry. Use a port
from the agent range (8840 and up), never 8791 (the owner's watch build). If the commit's directory is not
there yet, the post-gate run has not reached `app-web`; do not build a second copy on main.
