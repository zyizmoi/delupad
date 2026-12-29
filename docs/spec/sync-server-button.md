# Your own sync server on Cloudflare

Status: design, 24 December 2026, with what tries on real accounts showed from 26 to 28 December: the server works there, and so does the sign-in the button stands on. The app's button is built (slices 6 to 9), with the public sign-in client's id and the server files in the desktop packaging scripts. Beta builds offer it on computers, marked Beta. Cloudflare's side is from its documentation and those tries, ours from the code and local runs.

**In short.** Cloudflare's own Deploy button is the wrong one for most people: it also needs a GitHub or GitLab account, and it leaves a copy that does not update. Since June 2026 an app can do the same after [one Cloudflare sign-in](https://developers.cloudflare.com/fundamentals/oauth/create-an-oauth-client/). So the button belongs in Delupad: **Set up with Cloudflare**. The server still runs in the person's own account.

## Cloudflare's button

- It [copies a public repository](https://developers.cloudflare.com/workers/platform/deploy-buttons/) into the person's GitHub or GitLab account, builds it and deploys it. A subfolder must be complete by itself; ours needs its sibling crates, so the button would need its own small repository.
- It creates Durable Objects and R2 buckets, and asks for names and secrets. Rate limits are not on its list (not tried).
- The [build image](https://developers.cloudflare.com/workers/ci-cd/builds/build-image/) lists no Rust, so every build would install it first, within [20 minutes on 2 processors](https://developers.cloudflare.com/workers/ci-cd/builds/limits-and-pricing/). Not tried there; on an M-series Mac our build took 26 seconds.

**So ship a finished server, whichever button we choose.** It is 1.1 MB, far below the 64 MB limit. Each release builds it from this repository and packs it in the app, so the two match. The release lists its SHA-256, and anyone can build the same tag and compare.

## What a person sees

**In Delupad:** press Set up with Cloudflare. In the browser, sign in, or sign up with [an email and a password](https://developers.cloudflare.com/fundamentals/account/create-account/), or with [Google, Apple or GitHub](https://developers.cloudflare.com/fundamentals/user-profiles/login/). Cloudflare then [sends a mail with a link](https://developers.cloudflare.com/fundamentals/user-profiles/verify-email-address/); a new account may not run a server (error 10034) until that link is pressed. After a sign-up with an email and a password Cloudflare does not go back to the approval page, so the person opens it again from Delupad ([below](#after-a-sign-up)). Tick the account (no box is ticked for you, and we found no way to do it from the link), press Review permissions, then Authorize. Back in Delupad, address and setup password are filled in. Delupad says "tick your account" before the browser opens.

**With Cloudflare's button:** the same sign-in; sign in to GitHub or GitLab and let Cloudflare in; choose names; paste a password; deploy; wait; copy the address; type both in Delupad.

| Way | Git account | Tools | Updates |
|---|---|---|---|
| In Delupad | no | none | one button |
| Cloudflare's button | **yes** | none | [by hand, in the copy](https://github.com/MHibriziF/zimail/issues/125) |
| `npx wrangler deploy` | no | Node, a terminal | the command again |
| Terraform | no | Terraform, an API token | apply again |
| Dashboard | - | - | its [guide](https://developers.cloudflare.com/workers/get-started/dashboard/) shows no upload of a finished server |
| Download for your own computer | no | none | download again |

The download asks for no account at all, but the app needs https from other devices: a computer that stays awake, a public name and a certificate. It stays as the way for people who run servers.

## Card, limits, cost

**No card for a new account.** An account made on 28 December 2026 with an email and a password was not asked for one.

**R2 brings in the card question.** It needs a [checkout](https://developers.cloudflare.com/r2/get-started/) even for free use; Cloudflare's [product page](https://www.cloudflare.com/developer-platform/products/r2/) says no card, so this is open. If a payment fails, [data may be deleted after 30 days](https://developers.cloudflare.com/billing/understand/billing-policy/). Keep the encrypted files in the Durable Object's database instead: no R2, no checkout.

1,000 small notes on three devices. Rows are counted from the code, in Cloudflare's runtime; the rest is estimated:

| | Free plan | First day | Normal day |
|---|---|---|---|
| [Requests](https://developers.cloudflare.com/workers/platform/limits/) | 100,000 a day | 3,000 | under 1,000 |
| [Rows written](https://developers.cloudflare.com/durable-objects/platform/pricing/) | 100,000 a day | about 6,500 | a few hundred |
| [Storage](https://developers.cloudflare.com/durable-objects/platform/limits/) | 1 GB a library, 5 GB in all | 16 MB | 1 to 2 MB more |

Each file sent writes 6 rows. The app's own files are sent too, so a first upload of 1,000 notes is about 1,065 files and lists; the other devices add rows only for files of their own. It takes about 8 minutes (our limit: 120 files a minute). Old versions are never cleared, so 1 GB is roughly two years of text, less with pictures. (Cloudflare's page names both 1 GB and 10 GB for one object; this plans for 1.)

**At a limit** nothing is charged and notes stay on the devices. Past the daily limit Cloudflare refuses requests until midnight UTC. A library stops taking files at 900 MB, so that it can still be deleted and a device removed (`sync-protocol.md` §7.5). The way out is a new synced copy or Workers Paid, from $5 a month.

## The setup password

Delupad makes it (128 random bits, written as 32 characters of 0-9 and a-f, the only form the server takes), sends it to Cloudflare as a secret and keeps it in the keychain. Nobody types it. [Cloudflare never shows a secret again](https://developers.cloudflare.com/workers/configuration/secrets/); **New setup password** replaces a lost one. It is only needed to start another library, not to add a device. The Worker's second secret, `DELU_SYNC_CHALLENGE_SECRET`, is derived from it.

## Updates

When the server is older than the one in the app, Settings › Sync shows **Update server**: sign in, Allow, done. Notes and password stay. Nothing updates by itself, and Delupad gives the sign-in back after each use. Today neither side knows the other's version, so every answer gets a version number. A server supports the app release before it; an app that needs more says so and keeps the notes on the device.

## What has run for real

A first test server was put up on 12 December. On 26 December one was tried on the free plan and removed again. It worked: the deploy, the setup password, the conformance checks that fit the try's budget, a first upload of about 100 files and a second device.

- **Processor time was over 10 ms for files above a few hundred KB** (a 16 MB list: more than 250 ms). Every request was still accepted. That is one short run, not a promise.
- There are three rate limits. One answered 429 with a wait of 60 seconds.
- A request to a rested server took about 0.3 s, a warm one about 30 ms. A timer set by a pairing fired.
- [Invocation logs keep the request address](https://developers.cloudflare.com/workers/observability/logs/workers-logs/), and ours carries the library ID. **So logging stays off.**

On 27 December a Mac and an Android phone synced for an hour and a half against the same Worker in Cloudflare's own runtime on a Mac, with no account. New notes, edits, renames, moves and deletes went both ways, a clash and a stopped server lost nothing, 60 notes left on the phone arrived at the Mac's first look, and Recover filled an empty folder. After every step the two folders were the same, byte for byte. Not tried there: closing and opening the Mac app with sync on, and accents typed in two forms.

**The sign-in was tried on 27 December, with a private client**, by a script and Delupad's sync engine, without the app. From the press to a working server took 11 seconds. Two clients and a third by the recovery key held the same files after every step, an update kept the notes and the password, and removing the server and giving the permission back both worked. What the button must be built for:

- **The scope is `workers-scripts.admin`**, "Workers: Admin" in the dashboard. It is enough for every step. It covers every Worker in the ticked account; Cloudflare has nothing narrower that may make one.
- Code flow with PKCE, no secret. The permission lasts an hour, no refresh token comes, and giving it back works at once.
- **For about half a minute a new address can answer 404 again after it has answered well**, on and off, with the body `error code: 1042`. A 404 without our own error code means "not ready yet": ask again for about a minute. A removed address answers the same, so sync asks few times, after growing pauses (2, 3, 5, 10, 20 and 20 s), and one good answer is enough: a deleted or mistyped `workers.dev` address shows its error after about a minute. The set-up does so before "Done", and sync does so after it, for every request, because a later 404 reached no server (`delu_egress::waits_for_the_address`, in the app's one sync transport). Waiting longer before "Done" would not be enough. The web build cannot read that page, which has no CORS header.
- **The list of Workers** (`GET workers/workers?page=&per_page=`) says `result_info: {count, page, per_page, total_count}` and no `total_pages`. A second claim of a name is a 409 with code 10040.
- The upload overwrites a Worker of the same name. List first, and never touch one we did not make.
- A person can tick several accounts. One goes on, several ask which one.
- An update sends the server without the password and keeps it (`keep_bindings`).
- Until the client's domain is verified, Cloudflare's page shows a warning.

**An account that never had a Worker was tried on 28 December**, the same way. The server worked, but the first `workers.dev` name showed two things:

- **Cloudflare can fail to make the name.** The first request was answered 500 with code 10013, "An unknown error has occurred", and no name was there. The same request 14 minutes later worked. Why is not known.
- **A new name's address cannot be reached for about two minutes.** 118 requests in a row failed, each within about 20 ms, for 121 seconds; then every one worked. Accounts that had a name took 17 and 42 seconds in all. The cause is the certificate, as far as we can see: the name was found and the connection opened, and then it broke off; and a server made two minutes after its name answered at once. Each account name is a DNS zone of its own with [its own certificate](https://developers.cloudflare.com/ssl/edge-certificates/universal-ssl/enable-universal-ssl/) (`*.<name>.workers.dev`), and Cloudflare refuses the connection until that is issued. A kept "no such name" answer does not fit: macOS gives a kept one in about 1 ms, and `workers.dev` lets it be kept for 30 minutes, not two.

**Two more new accounts followed the same day, through a public sign-in client.** Neither had anything to do with the client's own account, so a public client works for strangers.

- **The email comes first.** One account signed up with an email and a password. Before its mail was confirmed, Cloudflare made the `workers.dev` name but refused the Worker: 403 with code 10034. After the mail was confirmed, a second approval made the server. The other signed up with Google and met no 10034.
- **No return after the sign-up** with an email and a password: the person had to open the approval link again by hand.
- **1042 on a new address is documented now**: "[typically a few seconds, up to two minutes](https://developers.cloudflare.com/workers/observability/errors/)". It came back twice a few seconds after "Done", and one pause of 2 seconds was enough each time.
- **One of the three servers made in these two accounts refused its first library**, see [below](#a-new-server-can-refuse-its-first-library).

Still open:

- whether Cloudflare goes back to our page after a sign-up with Google, Apple or GitHub;
- why a new server refused its first library once, and whether asking again is enough ([below](#a-new-server-can-refuse-its-first-library));
- how long the certificate of a new `workers.dev` name takes at worst (two were seen, about two minutes each);
- the daily limit and a full database;
- the timer that deletes a library after 7 days;
- whether old files really go after a removal or a library delete;
- what stored logs would hold (logging was never turned on).

A further try makes a Worker with its storage, its secrets and three rate limits, uses made-up notes only, and is removed afterwards.

## Build slices

1. **One strong secret.** A missing or weak one is refused on every route; recovery still works after a change.
2. **Files in the database, R2 removed.** A 16 MB list comes back whole; a failed upload, a removal and a delete leave no piece. "Full" and "daily limit" each have a sentence in the app.
3. **The finished file**, by one script. Two builds in different folders are identical; the build-paths guard passes (today's file holds 47 paths of the build machine).
4. **Version number.** Tests for an older, equal and newer server.
5. **First real try** (question 3). Run on 26 December; the open points above are left.
6. **Sign in and set up**, no screen, against a fake Cloudflare. Built, see [below](#slice-6-as-built); never run against Cloudflare.
7. **The screen**, drawn first: [mockup-sync-cloudflare.html](../../design/mockup-sync-cloudflare.html), which waits for the owner. The page keeps three steps (Cloudflare, recovery key, phone) until a second device is in, so a server without a library is a state of its own: go on, or remove it. An account whose email is not confirmed gets its own sentence. Closing the browser leaves it usable. Desktop first; phones join by invite. No sentence names the kind of computer: it is "this device" on every system. What the screen must do beyond the drawing is [below](#slice-7-what-the-screen-must-do).
8. **Update server, New setup password, Remove server.** An update keeps every file; Remove needs the typed word.
9. **The guide.** [sync-server.md](../sync-server.md) starts with this way: limits, cost, removal. "How to run your own server" opens it in the browser, as today; its steps take the new button names.

### Slice 7: what the screen must do

- **The recovery key stays the same until sync is on** (decided 27 December 2026). Someone can save the key, press Not now and come back a week later; the file they saved has to work. So the prepared copy, with its key, is kept in this device's keychain from the moment the key is shown until "Turn on sync" has succeeded, and through a restart. Continue opens the sheet they left. The key is deleted when sync is on, when the server is removed, when another server is used, when the device joins or restores a synced copy instead, and on "Start again"; a delete the keychain refuses is tried again the next time the page opens. When a key saved before is gone, the sheet says so: "The recovery key you saved before won't work. Save this one." This adds no way in: the same keychain already holds the library's own key from the same moment (`Client::prepare_vault`). Until then the page says "You've saved your key. It works once sync is on." The other way, a new key each time and a line that the old file is void, was turned down: whoever misses that line finds out when every device is lost. Today Not now discards the key (`dsync_recovery_cancel`), and so does a restart (`Client::finish_pending`); both change for this.
- **The server is saved the moment it is ready**: the setup password first, then the address, before the next sheet is drawn. Closing the app then leads to the page with step 1 ticked. If the keychain refuses the password, nothing else is saved, the sheet stays and says so, and "Try again" only saves again. Quitting there loses the password, which is accepted.
- **One record holds a half-way set-up**: its server, whether Delupad made it at Cloudflare, its library and its key. The sheet, the saved file, the print, "Turn on sync" and the binding read that and nothing else, so an address typed or tried later does not change where the copy goes. It is cleared in the same save that ties the device to a synced copy.
- **The server the person just connected is the one used**, also when another folder on this device syncs elsewhere; the sheet with "Turn on sync" says first that the other folder stops syncing.
- **"Start again"**, under the steps of a half-way set-up ("Changed your mind?"), forgets the set-up on this device and shows step 1. A notice says "Setup was reset.", for a Cloudflare server "The server is still in your Cloudflare account.", and, if a key was saved, "The recovery key you saved won't work." Slice 8 replaces the link by "Remove the server...".
- **Closing the window ends nothing.** The set-up and "Turn on sync" run on the app, and another window shows them as they are.
- **Every ending gives the permission back**, so the way on is always "Continue to Cloudflare", which starts a new set-up. No button says "Try again" once the browser has been open.
- **Two sentences when something is left.** With `left_behind`, the ending's own sentence is followed by the Worker's name and a button to the Workers page.
- **A press outside the sheet does nothing** while the browser is open and while the server is made. Coming back from the browser often starts with a press somewhere in the window, and it would cancel the set-up. Cancel and Esc still do.
- **The second half of a double press is dropped** when the first one changed the sheet: Cancel stands where Next stood.
- **Cancel can take up to a minute**, so it turns grey and the line says "Cancelling…". When the server was finished first, the set-up is done and the page says so.
- **The keyboard and a screen reader** go to the new sheet each time it changes, and back to the button that opened it. A step that is done is read as "Done". Only the one line that changes is announced while the server is made.
- **A sheet too tall for the window** scrolls above its buttons, parted from them by a hairline.

### Slice 6 as built

`crates/delu-cloudflare` (desktop only) holds it; `apps/delu-pad/src/delu_sync/cloudflare.rs` is what the screen calls. One function starts a set-up and hands back what to show (waiting for the browser, choose an account, there is a server already, setting up, taking longer than usual, done, ended and why), the answers and cancel. The sign-in client's id is one constant, `CLIENT_ID`; it is not a secret. A build offers the button only when it also carries the server files, so a plain `cargo build` shows no Cloudflare step.

- **The browser comes back** to `http://localhost:47613/callback`, or 47614 or 47615 if that is taken: **register all three** with the client, exactly so. They are unassigned by IANA and are not wrangler's 8976. That Cloudflare takes each of these three is not tried: the tries used one other address.
- **A server that is there** is asked about before anything is made: the screen gets the account, the names found and the name another would take, and answers "make another" or cancels. "Use it, with a new setup password" is [slice 8](#slice-8-as-built). All nine names taken ends the set-up.
- **The Worker** is `delupad-sync`, or `-2` to `-9`. Its name is taken first, as an empty Worker with a random tag, by Cloudflare's [create call](https://developers.cloudflare.com/api/resources/workers/subresources/beta/subresources/workers/methods/create/), which refuses a name that is taken (409): the upload would overwrite one. After a refusal the next name is tried. Cleaning up deletes only that Worker, by Cloudflare's id of it; when the answer to the claim is lost, it is looked up and deleted only if it carries the tag. Tried on 27 December 2026: a name that is taken is a 409, the tag comes back, and the upload with its storage works on a Worker made this way.
- **An account without a `workers.dev` name** is the normal case for a new account, so Delupad makes one: `notes-` and 8 random letters and digits, never from a name, an e-mail or a library. A refused name is followed by another, five requests in all; if the permission does not allow it, the set-up ends with a link to the Workers page. A name that exists is never changed. The person can change it later: Cloudflare's [workers.dev page](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/) says "To change your `workers.dev` subdomain: In the Cloudflare dashboard, go to the Workers & Pages page. Select Change next to Your subdomain." The server's address changes with it, so every device would need the new one. Cloudflare's [API page](https://developers.cloudflare.com/api/workers/subdomains/methods/update/) lists our permission as enough for it, and on 28 December 2026 it was.
- **When Cloudflare fails to make the name** (decided 28 December 2026): after a 5xx or a lost answer the name may have been made all the same. So Delupad waits (2, 4, 8, 16 and 32 seconds), reads the name again and uses it if it is there. Only an answer that says there is none leads to another request, and from then on every request asks for the same name, so a name that was made late is never changed. After five requests the set-up ends as "One more step at Cloudflare" with the button to the Workers page, because Cloudflare makes the name itself when that page is first opened; if the last answer was lost, it ends as "couldn't reach Cloudflare".
- **The new address** must answer three times in a row. It has 15 minutes, for every set-up, because a second try can meet a name that was made minutes before; after 20 seconds the screen says "Cloudflare is still preparing your server’s address. This can take a few minutes.", and Cancel stays. It names no limit, because the 15 minutes are ours and not Cloudflare's. Then the Worker is removed: it is empty, and the name keeps its certificate for the next try.
- **An e-mail that is not confirmed** (error 10034 on any call up to the upload) has its own end, with nothing left behind. Seen on 28 December 2026, on the call that makes the Worker. The `workers.dev` name can be made before that, and the next set-up finds and uses it.
- **A full account** (error [10037](https://developers.cloudflare.com/workers/observability/errors/): it holds all the Workers its plan allows) has its own end too, with the button to the Workers page, where one can be deleted. Its status and the call that answers it are not seen on a real account.
- **Every other way without a server** removes what was made (or names what it could not remove) and gives the permission back. Quitting the app in the middle does neither: the permission ends within the hour, and a Worker may stay. The same holds for a quit during an update, a new setup password or a removal. Delupad asks for no `offline_access`, so there is no refresh token, and the access token is held in memory only. Taking it back at the next start would mean writing it to the keychain, which is more to lose than the hour it lasts.
- **The server's files** go into the app when the build is given their folder (`DELU_SYNC_SERVER_DIR`, read at build time only), compressed: 1.09 MB becomes 0.37 MB. The desktop packaging scripts set it through one helper, `scripts/lib/sync-server.sh`: `mac-app.sh`, `release.sh`, `package-linux.sh` and `package-appimage.sh`. They build the server with `sync-worker-build.sh` or take a finished folder that the variable already names (a signed macOS release refuses one and builds its own). `linux-build.sh` does it on the host and mounts the folder into the container; `package-windows.ps1` only takes a finished folder. Beta builds get it like any other; web and Android get none. The folder names the commit it was built from (`COMMIT`), and a script refuses one from another commit. A packaging script that cannot get the server stops.
- **The check of those files**: `sync-worker-build.sh` writes their SHA-256 to `SHA256SUMS` after the build-path guard passed, and every packaging script compares the folder with it before the app is built. That matters for a folder handed to a container or another computer, and the app holds the files compressed, where no later scan can read them.

If the sign-in fails in slice 5, slices 1 to 4 stand and the fallback is Cloudflare's button on a small repository.

**Each needs the owner's OK:** the deploy; the sign-in client; making it public, which is permanent and needs a DNS record on Delupad's domain; any template repository.

### Slice 7 as built

The screens are in `apps/delu-pad/src/delu_sync/`: `cloudflare_ui.rs` (the sheets of the set-up), `setup_ui.rs` (the page while sync is off, the address and key sheets) and `pictures.rs`. `cargo xtask shot sync-setup` draws each screen offscreen, against a fake Cloudflare, under the drawing's name for it.

- A build with no sign-in client or no server files offers no Cloudflare step: step 1 connects a server by its address, and no words name Cloudflare.
- A server typed by hand gets no "ready" sheet: Next goes straight to the recovery key, step 1 reads "Server connected", and the privacy words say "the server you connect to", because someone else may run it.
- "Not now" on a new copy's key throws that key away and says once that it will not work.
- A new copy's key is saved as "Delupad recovery key (new).txt", so that it does not write over the old key's file.

### Slice 8 as built

- **One engine path**: a change (update, new password, remove) signs in, picks no account but the one the server is in, and gives the permission back as a set-up does (`Cloudflare::change`).
- **One record** of the server Delupad made: its address, the account's name and ID, the Worker's name and ID, and whether it was taken over. The rows show only with that record and a build that can sign in. Neither ID is shown or logged.
- **Only that Worker** is touched, found by its ID. Another account chosen says so and nothing is forgotten. Only a complete list without it says "Your sync server is gone" and offers "Set up again" and "Turn off sync", and nothing is forgotten before the press. For a removal the same list is success: it is forgotten here with the usual notice.
- **The server a change was pressed for** is the one forgotten when it ends, whatever the settings name by then.
- **Update** uploads the files with `keep_bindings` and no migration, so no secret is sent or dropped. A server already at this version is left alone, and one that does not say its version is not uploaded over: it may be newer.
- **A new password** is saved in the keychain before the server takes it. A refused save sends nothing; a change that surely did not arrive puts the old one back. For about 15 seconds after Cloudflare took it, the server answers now with the new one, now with the old one, so a reset, like using the server that is there, waits for three good answers in a row before it says done. That makes a refusal just after it rare, not impossible: devices that sync already never use this password.
- **Using the server that is there** sets a new password and nothing else, and never removes it. Half way, it offers "Start again", not removal.
- **Tried on the real Cloudflare on 27 December 2026**, with a test program and not the app: update, new password, using the server that is there, and remove all work, and test notes went on syncing. The wait after a new password came out of that try and has run only against the fake.

## A new server can refuse its first library

Design, 28 December 2026. Built.

**What was seen.** Three servers were made from the same files:

| | Upload to first `POST /v1/vaults` | Answer |
|---|---|---|
| New name | about 2 minutes | 201 in 389 ms |
| Name 2 minutes old | **about 6 seconds** | **500 `internal_error` in 644 ms** |
| Same account, made again | about 33 seconds | 201 in 343 ms |

The refused one had just given three good answers to `GET /v1/creation`. It was asked for the library once only.

**The gap.** The set-up says "ready" after three good `GET /v1/creation` (`ready`, `crates/delu-cloudflare/src/flow.rs:666`). The entry answers that alone (`creation_check`, `crates/delu-sync-server/src/worker.rs:431`) and names no Durable Object. The first library is the first request that needs one (`forward`, `worker.rs:454`). And the app asks for it once: `dsync_recovery_finish` (`apps/delu-pad/src/delu_sync/dsync_ui.rs:1623`) shows any refusal at once, and the app's wait for a new address (`waits_for_the_address`, `apps/delu-pad/src/delu_egress.rs:186`) repeats only a 404 with "error code: 1042".

**Every way to this 500.** The answer had our version and our code `internal_error`, so the entry ran and answered. That leaves out Cloudflare's own error pages, `plain_error` (no code) and the rate limit (503).

| Where in `worker.rs` | What fails | Fits? |
|---|---|---|
| `config_error`, 146, at the entry | the setup password | No: the same entry took it a second earlier |
| `config_error`, 146, in the object | the object has no password yet | Possible, if it runs other settings than the entry |
| 270, before the object is called (461 to 464) | rebuilding the request, no binding, no stub | Hardly: nothing there waits, and 644 ms is long |
| **270, from the call to the object (466)** | Cloudflare cannot start or reach the object, or it breaks off | **Best**: a good first library took 343 and 389 ms, so this one got as far as the object or waited for it |
| 663 and 796, in the object | its storage or the transaction fails | Possible: the time fits too |
| `internal()` in `handler.rs`, from `create_vault` or `add_device` | a fault of our own | Hardly: the same files and the same request worked twice |

The log kept the code and not the message, and only `config_error` has a message of its own. So it cannot tell these apart.

**What Cloudflare says.** New code is released "[globally in an eventually consistent manner](https://developers.cloudflare.com/durable-objects/platform/known-issues/#code-updates)", and a new Worker can call an object that runs the version before. Ours has such a version: the empty Worker that holds the name, which has no storage class. For a renamed class, the class and the code can be out of step "[for a few seconds](https://developers.cloudflare.com/durable-objects/reference/durable-objects-migrations/)". No page says this of a new class. The runtime [tries some failed calls again by itself](https://developers.cloudflare.com/durable-objects/best-practices/automatic-retries/), up to five times in ten seconds, but not a failure inside the object.

**Not proven:** that the object was not ready yet; that time was the reason (6 seconds against 33 and 120 is three cases); that a second ask would have worked.

**The fix: the app asks again when it makes the first library.** One owner, `dsync_recovery_finish`:

1. While `commit_create` ends in `Rejected` with the code `internal_error`, and the half-way set-up says Delupad made the server (`HalfWay::cloudflare`), wait and call it again with the same `prepared`. The pauses are those of the new address, `ADDRESS_PAUSES` with `address_pause` in `delu_egress.rs` (2, 3, 5, 10, 20, 20 s: one minute), which `dsync_ui.rs` shares (it waits them on the app's clock, so tests move it). Any other answer ends it at once, and so does every answer of a server typed by hand.
2. The button says "Turning on…" meanwhile, as today. No new state and no new words.
3. An old error goes from the sheet when the button is pressed (`delu_error = None`); today it stays under "Turning on…".
4. `failure_of_client` (`dsync.rs:1614`) gives `internal_error` its own sentence: "Your sync server had a problem. Your notes are unchanged. Try again in a few minutes."

Asking again is safe. A 5xx in the object is rolled back (`run_tx`, `worker.rs:612`). Had the library been made all the same, the next ask gets 409 `vault_exists`, which `commit_create` takes as made (`crates/delu-sync/src/client.rs:1544`). Each ask is signed anew, so it is no replay; that is why the loop is here and not in the transport, which sends the same bytes again.

**It holds if the guess is wrong**, for any fault that passes within a minute. For one that does not, the person gets the sentence and the button.

**If it comes anyway, today:** the sheet "Keep a copy somewhere else" stays with "Your sync server refused the request (internal_error). Your notes are unchanged. Try again later, or ask whoever runs the server." They run it themselves, so that helps nobody. The key, the tick and the button stay, and pressing again sends the same library; after a restart Continue leads there too. From the code this works; on the real Cloudflare nobody has pressed twice.

**Turned down:**

- *A readiness check that wakes an object.* It would wake another object than the library's, and one good answer says little: the address itself went back to 404 after good ones. If the fault lasted, the set-up would remove a server that may be fine.
- *A fixed wait before "Done".* Everybody waits, for a guess.
- *A change of the server.* The runtime repeats already what is safe to repeat, and the app must handle a 500 anyway.

**Tests for the builder:** a server that answers 500 twice and then works ends with sync on and one library; one that always answers 500 ends with the sentence, the key kept and a second press that works; a server typed by hand is asked once. The next real try should note how many asks it took; the test program does so already.

## After a sign-up

Design, 28 December 2026. Drawn in [the mockup](../../design/mockup-sync-cloudflare.html) as `before` and `wait`. Built.

The first picture and two sentences change, and nothing else. The owner agreed to the sentences on 28 December 2026 and asked for the hint to sign up with Google, Apple or GitHub:

| Where | Today | New |
|---|---|---|
| Picture 1 (`trio`, `pictures.rs:264`) | Sign up: Email, Password, Create Account | Sign up: Google, Apple, GitHub, "or email and password" |
| Under it, before and during the wait (`pictures.rs:286`) | The free plan is enough. New accounts need a confirmed email. | Google, Apple or GitHub is quickest. Signing up with a password? Confirm your email, then come back here. |
| "Continue in your browser" (`cloudflare_ui.rs:628`) | Delupad continues automatically after you authorize it. If you closed the page or lost your place, open it again. | Delupad continues automatically after you authorize it. If you just signed up or lost your place, open the page again. |

The button under it is "Open the page again", as today. That the plan is free stands on the page before, with "No credit card required."

**Why these three first.** An account made with one of them [is created on the first sign-in](https://developers.cloudflare.com/fundamentals/user-profiles/login/). The one made with Google on 28 December 2026 got its server with no email to confirm. Apple and GitHub are not tried, so the words promise only "quickest". The approval page was seen after that sign-up; whether it came by itself is not written down, and the sentence for the wait fits both.

**One approval is enough when the email is confirmed before it.** Cloudflare refuses the server, not the approval, and the approval given after the mail was confirmed worked. The order sign up, confirm, open the page again, authorize was not walked in one go. Delupad waits 30 minutes for the browser, which leaves time for the mail. It cannot check the email earlier: it knows nothing of the account before the approval. Who authorizes first still gets "Confirm your email" and approves a second time.

For update, new password and remove the wait sheet has the same sentence. There it is harmless: "or lost your place" is the part that fits.

## Owner questions

1. **Which button?** Recommended: ours, in Delupad. The cost: the permission is expected to cover every Worker in the account, and the sign-in client belongs to the owner's Cloudflare account.
2. **1 GB without R2, or 10 GB with its checkout?** Recommended: 1 GB. The cost: many pictures fill it sooner.
3. **May the first try run in your account?** Recommended: yes, after slices 1 to 4. It is free and removed afterwards.
