# The build queue

Heavy Rust builds share one queue, so several worktrees (or several agents) do not fight for the CPU, the linker and the
memory bandwidth at once. The queue is [pueue](https://github.com/Nukesor/pueue); it is optional, and every command
below runs directly when the daemon is not up.

## Lanes

- **heavy**: at most two tasks at a time, six build jobs and six test threads each. Release, web, Android and Linux builds,
  and anything the queue does not recognise.
- **light**: three tasks at a time (six while no heavy task is running or queued), three jobs each. `cargo check`,
  `clippy`, `test` and `nextest`, so a quick check never waits behind a ten-minute build.
- **gate**: one slot for a pre-merge gate or CI checkout (see `queue_group` in `scripts/queue.sh`).

## How a command reaches the queue

`scripts/cargo-cache.sh` puts the `cargo` shim (`scripts/queue-bin/cargo`) first on `PATH`. Every repo script and every
`just` recipe sources it, so a plain `cargo build`, `check`, `clippy`, `test`, `nextest run` or `xtask core-wasm`
becomes one pueue task, and its output and exit code come back to your terminal. In your own shell:

```sh
. scripts/cargo-cache.sh
cargo clippy -p delu-md --all-targets -- -D warnings
```

The web build, `just apk`, the packaging scripts and a CI run (`scripts/ci-local.sh`) queue themselves whole, as one task.
Not queued: `cargo fmt`, `doc`, `deny` and `run`, the `xtask` guards, `git` and the other cheap gates.

## Using it

```sh
brew install pueue && pueued -d       # once; Linux: your package manager, then pueued -d
pueue status --group heavy            # or --group light
pueue follow <id>                     # watch one task
```

- `DELU_NO_QUEUE=1` bypasses the queue for one command.
- `DELU_QUEUE_LANE=heavy|light` and `DELU_QUEUE_PRIORITY=<n>` pick the lane and the order inside it. A file of
  `<checkout name> <priority>` lines, named by `DELU_QUEUE_PRIORITY_FILE`, sets a priority per checkout.
- If the daemon cannot be reached the command runs directly and prints one notice line.

Do not start a second build around the queue: that is what it exists to prevent.

## Build budget

CI (`cicd/ci.yaml`) runs at most three steps at once with three cargo jobs each, which is about half the cores of the
reference machine, so a CI run and day-to-day work can share it. `scripts/cargo-cache.sh` also lowers the priority of
every build it starts (`DELU_NICE`, default 10; 0 turns it off), and caches compiled dependencies with sccache when it
is installed.
