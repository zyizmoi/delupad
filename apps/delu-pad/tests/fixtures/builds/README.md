# Build fixtures: what each shipped build left on a computer

One directory per closed-beta build. A test opens each with this build, the way an upgrade does
(test audit 18 Dec 2026, proposal 7: "the 18 Dec miss: no test met a key saved by another build").

| Build | Tag (commit) | `PREFS_SCHEMA` | `store::FORMAT` | AI keys service | Sync and git service |
| --- | --- | --- | --- | --- | --- |
| `beta-1` | `v0.2.0-beta.1` (b3dbe2c01) | 1 | 6 | `pad.delu.reader` | `app.delu.pad` |
| `beta-2` | `v0.2.0-beta.2` (ccdb488dc) | 1 | 6 | `pad.delu.reader` | `app.delu.pad` |
| `beta-3` | `v0.2.0-beta.3` (d441d0aeb) | 1 | 6 | `Delupad AI keys` | `Delupad sync and git` |
| `beta-4` | main at d4b515d9b (the keychain fix); the number is a guess until it ships | 1 | 6 | `Delupad AI keys` | `Delupad sync and git` |

`beta-3` also keeps one AI key under the legacy service (`reader.openai`): what a tester who saved a second key
under beta.2 and then installed beta.3 has, until beta.3 reads it and moves it.

`beta-4` is the shape of the build with "Delupad opens the keychain only when it needs a key" (`key_state.rs`): the
keychain items are beta.3's (current services only; the leftover legacy item is gone, ChatGPT's `chatgpt/tokens` is there), and
the preferences gain the record of who is signed in with ChatGPT (`reader.chatgpt_signin`, next to `key_hints`; both are only a
record, the tokens and keys stay in the keychain). A refused prompt is held for the session only and never saved, so it adds no
key to the file. Its library is beta.3's (no format change).

`../updates/<name>/` holds a file copied from a real test Mac (preferences and a made-up keychain item) for an update that went wrong:
`beta-3-key-never-used`, the 18 Dec 2026 update over a key an old beta.3 build saved and never put in use. `render_tests::build_keychains`
opens it with the whole start (one `settings::load` as `main` runs it, then the window's own).

## Files

| File | What it is | Opened by |
| --- | --- | --- |
| `<build>/preferences.json` | The preferences file of the build, `Store::settings_dir()/preferences.json`. | `build_compat::every_builds_preferences_open_and_keep_their_choices` |
| `<build>/keychain.json` | The OS keychain items the build wrote: `service`, `account` (the keyring "username"), `attributes` (the two Delupad sets), `secret` (made up, always says "fixture"), `secret_kind`. | `build_compat` and `render_tests::build_keychains` (a fake keychain that counts reads) |
| `<build>/library/` | A small library as the build wrote it: notes, `.delu/library/format.json`, `.delu/annotations/<id>.jsonl`. | `render_tests::build_libraries` (a real window) |

The notes of beta.1 and beta.2 carry the legacy `id:` line and name their log by it; beta.3 writes `delu-id:`
only where a comment or card needs one (CONSTITUTION Article 7, `IdMoment`): `Defence.md` (the comment) and `Why I quit.md` (the card's
source). Its `Third.md` has none.

## Where each shape came from

Reconstructed from the code that wrote it at the tag, not copied from a person's computer:

- preferences: the field lists of `Preferences` and `ReaderPrefs` at each tag (`git show <tag>:apps/delu-pad/src/settings.rs`,
  `delu_settings.rs`): beta.2 added `key_hints`, `chatgpt_host_id` and `consent_declined`; beta.3 dropped `cjk_spacing`, added
  `getting_started_step`, `getting_started_passed`, `consent_version`, `local_kind`, `local_address`, `stops`, `model_picks`
  and more. Unknown keys are kept in the fixture on purpose (a file written by an older build has them).
- keychain: the service names and accounts at each tag (`Provider::secret_key` gives `reader.<provider>`;
  `chatgpt/tokens`; `delu-sync/v1/identity`; `git-token:<host>`), and what `KeyringSecretStore` sets: `Entry::new_in_store(store, service, account)`
  and `set_secret`, no other attribute.
- library: `bridge.rs` at each tag and its beta.2 library test (`a_beta2_library_keeps_everything_and_changes_no_file`).

## TODO (owner)

1. Replace the reconstructed files with ones saved by the real builds. On the Tart macOS VM
   (docs/development/vm-testing.md): install the build, run the Getting started AI step with a made-up key, quit, and copy
   `preferences.json`, the library and the item list (`security dump-keychain` shows service, account and attributes: never
   keep the value). Do this per build, per platform that stores differently (Android Keystore items have no attributes;
   Windows and Linux stores differ). `beta-4` is reconstructed from the code on main, and so is its number.
2. Keychain item attributes beyond service and account (label, access group, ACL, creation date) are not recorded: the
   macOS prompt after an ad-hoc rebuild comes from the ACL, which no in-memory fake models. The prompt count is the VM recipe in
   docs/development/qa-keychain-prompts.md (written, not yet run); record the ACL from that run and add what it shows.
3. Every new build: add its directory, its row in `BUILDS` in `src/build_compat.rs` and in the list in
   `render_tests/build_libraries.rs` (`render_tests/build_keychains.rs` and the other tests walk `BUILDS`). A bump of
   `PREFS_SCHEMA` or `store::FORMAT` fails `build_compat::a_schema_or_format_bump_needs_a_new_build_fixture` until you do.
4. A first-run table by channel is `welcome::tests::the_first_run_by_channel` (alpha, beta, nightly, release, debug builds). The
   web build always ships the Demo; no native test can run it, so the web QA row stays by hand.
