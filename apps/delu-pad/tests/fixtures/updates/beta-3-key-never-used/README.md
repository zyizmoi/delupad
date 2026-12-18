# beta-3, a key saved and never in use

What the test Mac had after `0.2.0-beta.3+20261218T0218Z` saved an OpenAI key (a made-up one) whose check never finished
(18 Dec 2026, VM check `beta3-1950Z`): `preferences.json` is the real file from `prefs-N`, copied before
`0.2.0-beta.3+20261218T1950Z` was installed over it. Its reader record is provider `not_connected`, a hint
for `reader.openai`, `consent_once` false and no model. `keychain.json` is the item that key left (made up).

Opened by `render_tests::build_keychains::an_update_over_a_key_saved_and_never_used_puts_it_in_use`, which starts the app
the way a real start does: one `settings::load` as `main` runs it, then the window's own.
