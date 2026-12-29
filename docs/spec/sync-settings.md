# Settings › Sync

Status: design, 24 December 2026. Slices 1 to 6 are built; the rest is not.

Setting up sync for a person who has never seen it. The drawing is
[design/mockup-sync-settings.html](../../design/mockup-sync-settings.html); it wins over this
text on looks and exact words. The protocol is [sync-protocol.md](sync-protocol.md).

**What does not change:** a person compares one code on both screens before a device is added,
confirms that they kept the recovery key before sync turns on, and sees the note counts before a
new device sends anything. Pairing is by typed digits, not by QR.

## States

| State | What a person sees |
|---|---|
| Off | Three rows: start with this device, join from another, use the recovery key. Then the server guide |
| Set up, 1 to 3 | Server address; what the server gets; recovery key with a tick. Notes are sent only after step 3 |
| The server says no | The setup password box appears in step 1, with where to find it |
| On | Last sync, Sync now and the switch; devices; server |
| Add a device | Copy invite, then 8 digits to read across. IDs only behind "Can't paste there?" |
| Join | Invite and 8 digits. Address and IDs only behind "Can't paste? Type it instead" |
| Compare and approve | The same question and the same code, in the same lines, on both devices |
| Last step | Counts of equal and differing notes, what is sent, then Start syncing |
| Not syncing | One row for every reason: the reason, that notes are safe, the button that helps |
| Lost key | The same row, then Join, Use key or Turn off |
| Remove, turn off, delete | What stops, what stays. Deleting can be undone for 7 days |

## While sync runs

- A server that has synced before and does not answer is said so ("Can't reach …") after one
  try. Only an address that no round has finished against is asked again for a minute: a new
  Cloudflare address can answer "not found" at first.
- A round that moves 100 files or more, up or down, says how far it is on the same line:
  "Syncing… 1,206 of 2,307 files". The line is drawn again about a hundred times in a round, not
  for each file, nothing wakes to draw it, and no time left is guessed. A smaller round says only
  "Syncing…".

## Words that depend on where you stand

- A clash whose texts have no known writer reads "Different versions": there may be three.
- A second device in reads "Your notes now sync between your devices."
- A server Delupad made that is older than the app: a device that holds no record of it says
  "Update it from the device that set it up", because only that one has the Update button.
- Removing a server names the other folders of this device that have synced with it.
- A spent daily limit takes over from "Your server is full": it is what stops sync until
  midnight, and a server still full says so again then.

## A device's name

A device nobody named is called by its hardware model ("MacBook Air", "Mac mini", "Pixel 7"),
so that a list of them can be told apart, else by its kind ("Mac", "Windows PC"). Never by the
computer's own name, which often holds its owner's. Sync sends it sealed. Git sync writes a
name into each commit where the git host reads it: there it is the typed name, else the kind,
never the model. One exception: a conflict copy's file name holds a device's name, so where git
and Delu Sync are both kept on for one folder, the git host reads it there.

## Words

"Synced copy", "added", "invite", "8 digits", "safety code", "setup password", "recovery key".
Library ID and Invite ID show only where they are typed by hand or kept with the key. Not on any
screen: vault, enrolled, pairing ID, fingerprint, creation secret, recovery slot, public key,
purge. A row's title and its button never say the same words. The file `creation-secret` keeps
its name; the screen names it as the place to look.

## Parts

Rows, buttons, boxes, switch, checkbox and sheet are the app's own. Rules for every sync sheet:

- **Desktop:** 480 wide, buttons at the right, the way out first and the action last.
- **Phone:** as tall as its content, at most 85 % of the window, then the body scrolls and the
  buttons stay. Buttons are full width, the action on top, as in the format update sheet.
- **Boxes** fill the width they have. A label is 6 px from its box; 16 px part two fields. An
  error takes the place of the help line under its box, and what was typed stays.
- **Enter** never presses "Same code, add it", Remove or Delete; focus starts on the way out.
- **The folder that syncs is the one on the screen:** the open note's, else the one whose page
  or empty state is shown. Every sheet that ties a folder to a synced copy names it before the
  press.
- **A recovery key being typed back** draws as dots until **Show**, which draws it and reads it
  aloud. It is still kept nowhere. After a paste with a fault, the cursor is in the box with the
  fault.

## Build slices

Each is a day or less, in this order. Tests use the fake server; screens are checked in light and
dark at 1280 and 390, and at 320 for overflow.

1. **The page.** `Page::Sync` after Delu AI, with every sync row moved from General.
   - General has no sync row. Search and links to sync settings open the new page.
   - Where a build has Delu Sync off (the web), the page shows git sync and the "Coming soon" row; a beta shows git sync's row as "Coming soon".
2. **The sheet.** One frame with the rules above, used by all sync sheets.
   - No box or button passes the edge at 320. A three-line sheet is not taller than its content.
3. **Set up.** Three steps in one sheet; step 1 asks the server (`GET /v1/creation`).
   - A wrong address or a closed server is said in step 1, before a key is shown.
   - A server without that route still works. Not now at any step leaves nothing on the server; after a "Turn on sync" that got halfway it asks the server to delete the copy, which the server does within 7 days.
   - Turn on sync is disabled until the tick is set.
4. **Recovery page (owner question 1).** File, print and screen hold address, Library ID and key.
   - With only the saved file, a new device opens the synced copy by one paste.
   - An old file with only the key still works when address and ID are typed.
   - Print shows only where the app can print. No key reaches a log. §7.2 of the protocol is updated.
5. **Add and join.** Invite, 8 digits, and the way by hand.
   - After a paste only the digits are left to type, and the server's name is on screen.
   - IDs are shown in fours and accepted with spaces, hyphens and small letters.
   - A wrong invite, wrong digits and an invite out of time each have their own sentence.
6. **Compare and last step.** One code view for both devices.
   - Both devices break the code in the same places at every width.
   - "They differ" and Cancel both end the invite, and no key is sent.
   - Nothing is uploaded before Start syncing.
7. **On, remove, turn off, delete.** Switch, device rows, safety codes behind Show.
   - Turning off keeps the address and the key; turning on again needs no set-up.
   - Remove shows the safety code and the recovery key warning. Delete needs the typed word.
   - The other states of today's page keep a row: another sync tool in use, git also on.
8. **Not syncing.** Every `DeluFailure` goes through the one row.
   - The row has one shape: the switch keeps its top right. On a phone the reason takes the
     row's width and the buttons stand under it.
   - A test walks all reasons: each has a sentence and a next step from the mock-up's table.
   - A test fails when a word from the "not on any screen" list is in a sync string.

## Owner questions

1. **Should the recovery page also hold the server address and the Library ID?** Decided 24
   December 2026: yes, all three on the recovery page. Today it holds
   the key alone, which is not enough to get back in. Recommended: yes. The cost: whoever finds
   the page needs nothing else to read the notes, and the screen says so.
2. **Should git sync move to this page too, as the last group?** Decided 24 December 2026:
   yes, so that all sync is in one place. The cost: people who used it in General have to find
   it once.
3. **Should sync wait for a server that is ready to run?** The guide asks a person to build the
   server and set up https. Recommended: yes, offer a ready-made one before sync is switched on.
   No screen can make that step easy. The cost: sync comes later.
