# Release notes

One file per release, `X.Y.Z.md`, written for the people who use Delu Pad: plain English, past tense, no crate names.
It is the body of the GitHub release when the owner makes one by hand (docs/spec/VERSIONING.md, section 9.2) and, from then on, the text of the app's "What's new" card. It is never published by a
machine without a person reading it. `TEMPLATE.md` is the shape; `scripts/draft-release-notes.sh X.Y.Z` fills it in.
The proposal behind all this is [docs/spec/VERSIONING.md](../spec/VERSIONING.md).

`CHANGELOG.md` at the repository root is the other document: generated from Conventional Commits for developers.

## Commit footers

A commit with a user-visible effect ends with footers (a block of `Token: value` lines after a blank line):

```text
feat(delu-reader): margin notes fade in over 160 ms

Release-Note: Margin notes now fade in softly instead of appearing at once.
```

| Footer | Effect |
|---|---|
| `Release-Note: <sentence>` | A line under "What's new", or under "Fixed" on a `fix` commit. A commit without one stays out of the user notes. |
| `Data-Format: epoch N` | A line under "Your files", and the minor-bump check: a new epoch is a breaking change in 0.x. |
| `Budget-Waiver: <link>` | A written justification and the owner's sign-off for a budget that got worse (below). |

## Sections of a release file

*What's new*, *Fixed*, *Your files* (always has a `Data format:` line, for example `Data format: epoch 1 (unchanged)` or
`Data format: epoch 2 (new; older versions open this vault read-only; minimum app 0.4.0)`), *Budgets*, *Known issues*.

## Budgets and the waiver rule

The Budgets table is the CONSTITUTION's, one row per metric: budget, status (stated, measured or proposed), this release,
last release, verdict. `scripts/release-budgets.sh X.Y.Z` fills what a script can measure (web size, APK size, installer
size) and keeps what a person recorded with `--set` (idle memory, CPU, latency, cold start and reader cost are manual
measurements: `tools/perf`, `docs/architecture/PERFORMANCE.md`, `delu-evals`). The numbers also go to
`budgets/X.Y.Z.json`, so the next release compares data and not prose.

- Every cell holds a number or the words "not measured". A blank cell fails `scripts/check-release-notes.sh`.
- A row is **worse** when it moved the wrong way by more than 2 % (the tolerance the evals comparison uses) against the
  last release. **Over budget** means the number is past the budget, worse or not: the notes say so plainly, under Known issues.
- A worse row needs a `Budget-Waiver: <link>` footer on a commit in the release. The link points to the written
  justification (what it buys, what it costs, what was tried instead) and the owner's sign-off, as the CONSTITUTION
  preamble requires. A reviewer cannot waive it, and the release check does not pass without it.
