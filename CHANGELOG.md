# Changelog

All notable changes to Delupad are documented in this file, newest first.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Owner pre-releases (`0.2.0-beta.1` and so on) get a section each, cut by
`just owner-release` (docs/development/versioning.md).

## [0.1.0] - 2026-12-04

*Foundation: the first tagged build of Delupad. Internal; not published.*

### Added

- Desktop and web app for opening a folder of Markdown notes, with byte-faithful saves.
- Wikilinks and backlinks.
- Highlights and margin notes stored in sidecar logs that survive edits and re-anchor.
- Folder sync with three-way merge and conflict callouts, and built-in git sync on desktop.
- The Delu reader on the mock model, with its gates, budgets and caps; no live AI calls.
- The evals harness and baseline checks in CI, and the baseline budget numbers recorded
  for this release.
