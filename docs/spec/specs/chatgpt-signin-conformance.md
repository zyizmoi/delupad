# ChatGPT sign-in conformance audit (SIWC, open-source flow)

Audit of Delupad's "Sign in with ChatGPT" against OpenAI's SIWC docs for open-source
apps, read live on 14 Dec 2026. Each row: the requirement (brief quote), its source,
what the code does (file:line at audit time), and the verdict. Gaps found in this
audit were fixed in the same change unless marked otherwise.

Sources (all `.md` variants):
overview <https://developers.openai.com/siwc/token-sharing-open-source>,
sign-in <https://developers.openai.com/siwc/token-sharing-open-source/sign-in>,
profiles-and-sessions <https://developers.openai.com/siwc/token-sharing-open-source/profiles-and-sessions>,
token-reference <https://developers.openai.com/siwc/token-sharing-open-source/token-reference>,
errors-and-recovery <https://developers.openai.com/siwc/token-sharing-open-source/errors-and-recovery>,
preview-limitations <https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations>,
models-and-inference <https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference>,
UI/UX guidelines <https://developers.openai.com/siwc/ui-ux-guidelines>,
website (JWKS/issuer endpoints only) <https://developers.openai.com/siwc/website>.

## Sign-in and registration

| Requirement | Source | Delupad | Verdict |
| --- | --- | --- | --- |
| First registration: `client_id=dynamic_agent_client`, `ext_agent_host_id`, `agent_name_hint` = the app's name, consistently | sign-in §1–2 | `begin_sign_in` sends all three for a new registration; name "Delupad" (`crates/delu-native/src/chatgpt_auth.rs:309,316`) | Meets |
| Choose and persist `ext_agent_host_id` before first sign-in; reuse it; never regenerate per sign-in; opaque, not a user identifier | overview; sign-in §1 | A `urn:uuid:` host id is generated once, persisted in reader prefs (`apps/delu-pad/src/delu_settings.rs:753,1794`), and reused (`delu_reader/chatgpt.rs:37`). Before this audit a fresh id was minted on every attempt | Meets (fixed) |
| Reauthorization: saved issued `client_id`, still send `ext_agent_host_id`, omit `agent_name_hint` | sign-in §2; profiles | `chatgpt_auth.rs:309` always sends the host id, sends the name hint only for new registrations. Before: host id was omitted on reauthorization | Meets (fixed) |
| Reauthorization may send retained `id_token_hint` (may be expired) and saved email as `login_hint` | sign-in §2 | `SignInConfig.id_token_hint`/`login_hint` (`chatgpt_auth.rs:201`), filled from the stored account (`chatgpt.rs:50`). Before: no hint was retained or sent | Meets (fixed) |
| Fresh `state`, `nonce`, PKCE verifier per attempt; keep them until the callback completes | sign-in §2 | `start` mints fresh values per attempt; nonce kept on `PendingSignIn` (`chatgpt_auth.rs:254`), read back via `nonce()` | Meets |
| Authorize URL: `response_type=code`, scopes `openid profile email offline_access resource.invoke chatgpt.tokens.use.direct`, `resource=https://api.openai.com/v1`, PKCE S256 | sign-in §2 | `chatgpt_auth.rs:309` (`SCOPES`, `RESOURCE`, `code_challenge_method=S256`) | Meets |
| Loopback redirect on `127.0.0.1`, path exactly `/auth/callback`, port may vary; listener started before the browser; same URI in exchange; never `localhost` | sign-in §2 | `LoopbackRedirect::bind` on 127.0.0.1 with `/auth/callback` (`crates/delu-native/src/loopback.rs`); the same `redirect_uri` string is reused in the exchange (`chatgpt_auth.rs:545`) | Meets |
| Callback: validate `state` first; `error=access_denied` stops the attempt, no code exchange | sign-in §3 | `exchange_request` checks state before `error` (`chatgpt_auth.rs:545`). Before: error was honoured before state | Meets (fixed) |
| New-registration callback returns the issued `client_id` (`client_id` param); never save `dynamic_agent_client`; missing issued id = incomplete registration | sign-in §3 | `exchange_request` requires a non-dynamic issued id on new registrations, else `RegistrationIncomplete` (`chatgpt_auth.rs:557`). The parameter name is documented, no longer marked unverified | Meets (fixed) |
| Reauthorization callback may omit `client_id`; a different one must be rejected, not substituted | sign-in §3 | `ClientMismatch` on a different id; saved id retained when absent (`chatgpt_auth.rs:557`) | Meets (fixed) |
| Token exchange: form POST to `https://auth.openai.com/api/accounts/oauth/token` with issued client id, code, verifier, same redirect_uri and resource; no secret | sign-in §3 | `exchange_request` builds that POST (`chatgpt_auth.rs:545`) | Meets |
| Validate the ID token: signature against OpenAI's JWKS, issuer, audience = issued client id, expiration, nonce; use validated `sub` as identity | sign-in §4; website §6 | `JwkSet::verify_id_token` (`chatgpt_auth.rs:795`): RS256 only, kid lookup in the fetched JWKS, `jku`/`x5u` rejected, iss/aud (string or list)/exp/nbf/iat with 30 s leeway, nonce, non-empty `sub`. Before: claims were decoded unverified | Meets (fixed) |
| Returning account: verified identity must match the selected account before replacing credentials | sign-in §4 | `finish` compares the validated subject with the stored account and refuses (`chatgpt.rs:186,223`). Before: credentials were replaced unchecked. Tokens saved before validation existed carry no subject: they are refused outright (no match is possible), the bearer refuses them, and Settings shows the plain line to sign out and sign in again | Meets (fixed) |
| Check granted scopes for `chatgpt.tokens.use.direct` before inference; a valid ID token alone is not plan authorization | sign-in §4; errors | `OAuthTokens::plan_eligible` gates plan requests; an identity-only (Free) grant attempts none (`apps/delu-pad/src/delu_reader/provider.rs`) | Meets |
| Store per issued client id: validated identity, tokens, scopes, expiry, retained ID token, host id; protected, owner-only; never in prefs/logs/URLs | sign-in §5; profiles (credential security) | One secret in the OS keychain (`chatgpt/tokens`, encrypted-file fallback) holding access/refresh/ID tokens, scopes, expiry, client id, host id, subject, email, `earliest_refresh_at` (`chatgpt_auth.rs:359`). Manual `Debug` impls and `redacted_authorize_url` (`chatgpt_auth.rs:257,279`) keep tokens out of logs; saved credentials are never shown in the UI | Meets (fixed) |

## Sessions, refresh, revocation

| Requirement | Source | Delupad | Verdict |
| --- | --- | --- | --- |
| Keep each registration separate; account picker; show the active account | profiles | One saved account at a time; the active account is shown ("Signed in as …", `delu_settings.rs` ChatGPT card). Multiple concurrent registrations are not supported | Gap (accepted for now: single-account model; the stored record is keyed by issued client id so multi-account storage can land without breaking the flow) |
| Sign-out: revoke at the discovery `revocation_endpoint` (form POST `token`, `token_type_hint=refresh_token`, issued `client_id`); empty 200 = success; retry with backoff on network/5xx; if unconfirmed, clear locally and tell the user | profiles (end the renewable session) | `revoke_and_clear_blocking` (`chatgpt.rs:409`): deletes locally, fetches discovery (3 attempts with the same 200 ms/400 ms backoff as the revocation POST), revokes with 3 attempts and backoff; Settings tells the user when unconfirmed (`delu_settings.rs:1855`). Before: sign-out only deleted the local secret | Meets (fixed) |
| Sign-out retains the account/client mapping and host id for a later sign-in | profiles (switching accounts) | Host id retained in prefs; the client mapping is deleted with the tokens, so the next sign-in is a fresh registration | Gap (partial) |
| Refresh: form POST `grant_type=refresh_token`, saved issued `client_id`, refresh token, `resource`; omit `scope`; replace all tokens together | profiles (refreshing); token-reference | `refresh_request` + `parse_token_response(... previous)` (`chatgpt_auth.rs:609,640`) | Meets |
| Serialize refreshes for the same session across processes (rotating token) | profiles (refreshing) | In-process mutex plus an OS file lock in the app data folder, with a re-read inside the lock (`chatgpt.rs:264,304`). Before: in-process only. The cross-process wait is bounded (60 s, longer than the holder's bounded network steps): a timeout or a filesystem that cannot lock answers `Unavailable` with the credentials kept, never a hang | Meets (fixed) |
| Refresh replies carrying an ID token are validated; identity must still match before storing | sign-in §4 (by extension) | `Bearer::current` validates a new ID token and refuses a different subject (`chatgpt.rs:304`) | Meets (fixed) |
| Refresh errors by code: unusable (`invalid_grant`, `invalid_refresh_token`, `token_expired`, `refresh_token_expired`, `refresh_token_invalidated`, `refresh_token_reused`) → clear and repeat OAuth; `invalid_client` → fix config | errors (refresh errors) | `oauth_error_code` + `is_unusable_refresh_code` (`chatgpt_auth.rs:944,958`); Bearer clears the store on unusable codes, keeps it (and reports unavailable) on 5xx (`chatgpt.rs:304`) | Meets (fixed) |
| Never put access/refresh tokens in URLs; redact authorize URLs carrying `id_token_hint` | profiles (credential security) | Tokens ride only in POST bodies/headers; `PendingSignIn`/`SignInConfig` Debug redacts the hint (`chatgpt_auth.rs:257,279`) | Meets |

## Inference and errors

| Requirement | Source | Delupad | Verdict |
| --- | --- | --- | --- |
| `POST https://api.openai.com/v1/responses` with the bearer token; `store: false` and `stream: true` on every request; consume the stream to `response.completed` | models-and-inference §2–3; preview-limitations | ChatGPT requests always stream (`crates/delu-llm/src/plan.rs:227`) and set `store(false)` (`plan.rs:445`); a streamed reply is read to completion in `delu-llm` | Meets (already true before this audit; now covered by `the_plan_provider_wants_a_bearer_not_an_api_key`) |
| `input` as an array; `instructions`/developer messages; omit unsupported fields (`temperature`, `top_p`, `max_output_tokens`, `metadata`, `user`, `prompt`, `truncation`, `previous_response_id`, …) | preview-limitations | The rig Responses route builds `input` arrays from history; for plan requests `max_tokens`/`temperature` are never set (`plan.rs:392`) and no other listed field is emitted | Meets |
| Model picker from `GET /v1/models` with the account's token (`visibility == "list"`, show `display_name`, pass `slug`); refresh on account switch | models-and-inference §1 | Bundled static model list; ChatGPT shows one static model line, no picker. No live catalog fetch | Gap (owner decision: a live catalog is a UI feature beyond the shared auth path) |
| Direct-admission failures: 401 check account/scopes, 403 surface the restriction, 503 preserve credentials with bounded backoff; bodies may be `{"detail":…}`, not a stable code | errors (before a stream opens) | Status mapping in `crates/delu-llm/src/errors.rs` (401/403 → Auth, 5xx → Unavailable); credentials are never cleared on these | Meets (the raw body/request id is not preserved in the typed error — minor) |
| `subscription_sharing_usage_limit_exceeded` (429): pause plan requests, link ChatGPT usage settings; do not infer a reset | errors (structured) | Mapped to `QuotaExceeded` (`errors.rs:66`); no retry (classify treats quota as fatal); UI below | Meets |
| `subscription_sharing_usage_unavailable` / `subscription_sharing_user_unavailable` (503): preserve credentials, bounded backoff | errors | Mapped to `Unavailable` (`errors.rs:69`) | Meets |
| `subscription_sharing_user_not_eligible` (403): explain, do not repeat the request or loop through OAuth | errors | Mapped to the new `LlmError::PlanRefused` (`crates/delu-ai/src/client.rs:359`, `errors.rs:80`); reader copy explains and offers an API key, never a sign-in loop (`crates/delu-reader/src/error.rs`) | Meets (fixed) |
| `subscription_sharing_unsupported_capability` (400) / `subscription_sharing_route_not_supported` (403): fix body/route, do not retry as-is | errors | Mapped to `Unsupported` (`errors.rs:83`) | Meets (fixed) |
| `subscription_sharing_invalid_user` (401): preserve request id, diagnose, re-sign-in after confirmed revocation/terminal refresh error | errors | Mapped to `Auth` (sign in again). The request id is not carried through today | Partial |
| `chatpass_v2_scope_not_authorized` / `chatpass_v2_invalid_authorization_context` (403): fix the grant, do not retry or change billing | errors | Mapped to `PlanRefused` (`errors.rs:80`) | Meets (fixed) |
| Declined/absent plan permission: retain sign-in as identity-only; offer enabling plan usage or another billing path; re-enable with the complete scope set (`force_reconsent` only once OpenAI confirms deployment) | errors (plan use isn't enabled) | Identity-only grants store and show the Free state with an API-key offer; reauthorization always requests the complete scope set. `force_reconsent` is not sent (deployment not confirmed) | Meets |

## UI and branding

| Requirement | Source | Delupad | Verdict |
| --- | --- | --- | --- |
| First sign-in with plan usage: welcome modal once only, title "You're using your ChatGPT plan", "Got it" dismisses and continues; explain plan use and where to manage it | ui-ux-guidelines | Confirmation card once per account: exact title, explanatory line, **Got it** (dismisses, stays signed in) plus a Manage usage link (`delu_settings.rs` ChatGPT card). Before: title carried "in Delupad" and "Not now" signed the user out | Meets (fixed) |
| Settings: "Continue with ChatGPT" starts sign-in; explain plan use; distinguish plan usage from the app's own charges | ui-ux-guidelines | "Continue with ChatGPT" button; "Uses your ChatGPT plan… Tokens stay in this device's keychain" and the privacy note "ChatGPT and API billing are separate" (`delu_settings.rs:2021`) | Meets |
| "Manage usage" link near the usage summary → `https://chatgpt.com/settings/usage` | ui-ux-guidelines; profiles | Beside the daily line and in the connected detail (`MANAGE_USAGE_URL`, `delu_settings.rs:2018`) | Meets |
| "Using ChatGPT plan" near the composer/model selector, with a Manage usage link | ui-ux-guidelines | The model line reads "… · Using ChatGPT plan" while plan-connected (`chatgpt_model_line`, `delu_settings.rs:2061`) with a Manage usage link immediately beside the model line (static line and picker alike, `reader-model-manage-usage`), the consent sheet carries the same fact (`delu_consent.rs:574`), and Manage usage also sits beside the daily line and in the connected detail | Meets |
| Usage-limit state: modal or compact message, ChatGPT identity visible, **Manage usage primary**, app credits only secondary | ui-ux-guidelines | Compact limit line under the signed-in account (identity visible above it): copy "ChatGPT plan limit reached." with a primary **Manage usage** button (`delu_settings.rs:3532`). Delupad sells no credits, so there is no secondary action. Before: Manage usage was a plain text link | Meets (fixed) |
| Banner inviting users signed in another way to "Continue with ChatGPT" | ui-ux-guidelines | Delupad has no other sign-in method (no Google/account sign-in exists to banner over) | Not applicable |
| Pricing/plan page lists which app plans support ChatGPT plan usage ("Use your ChatGPT plan") | ui-ux-guidelines | Delupad ships no in-app pricing or plan-comparison page | Not applicable |
| Web build: owner rule is no web-specific changes (web inference goes through a proxy; ChatGPT sign-in is desktop/Android only) | task; `docs/spec/specs/delu-ai-settings.md` §4.1 | Untouched: no web code changed; `chatgpt_auth` lives in the native-only `delu-native` | Meets |

## Not applicable

| Requirement | Source | Reason |
| --- | --- | --- |
| Codex app-server configuration | codex-app-server | Delupad does not use Codex app-server; it calls the Responses API directly |
| Self-hosted VM host-id transfer | self-hosted-vms | Desktop/Android installs are the hosts; each persists its own host id locally |
| Partner website sign-in flow (redirect URIs on your domain, server-side sessions) | website | Delupad is a native app using the OSS loopback flow; only the issuer/JWKS endpoints were taken from this guide |

## Dependency note

ID-token signature verification uses `ring` 0.17 (`RsaPublicKeyComponents` +
`RSA_PKCS1_2048_8192_SHA256`), added as a direct dependency of `delu-native`.
Justification: `ring` is already in `Cargo.lock` (via rustls in `delu-llm`), is
ISC-licensed (allowed by `deny.toml`), needs no new crates, and its component
verifier avoids hand-rolled bignum RSA. A higher-level JWT crate
(`jsonwebtoken`/`biscuit`) would add a new dependency tree for one verify call;
the small amount of JWT plumbing here (base64url parts, claim checks) is tested
directly. JWKS documents are cached in memory for ten minutes (`chatgpt.rs:124`):
a token naming a key the cached set lacks (a rotation inside those ten minutes)
refetches the JWKS once and retries once, rate-limited to one forced fetch a
minute after the last network fetch so bad tokens cannot hammer the endpoint.

## Manual check still owed (owner)

Mocked tests cover the flow end to end, but no live sign-in has run against this
code. Owner checklist: sign in fresh (registration, issued `client_id` in the
callback, first-use card, Got it keeps you signed in); restart and reauthorize
(no account selector, no consent screen); make one ChatGPT-plan read; sign out
(session revoked; signing back in works); disconnect Delupad in ChatGPT Settings
and confirm the app reports a sign-in failure instead of looping.
