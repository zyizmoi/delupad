# Notes on Android are files of their own

Status: approved by the owner, 29 December 2026. Slices 1 and 2 are being built. It changes the Android row of [BRIEF 3.4](BRIEF.md#34-sync-no-account-any-tool).

**The aim.** A new person's notes are ordinary `.md` files in `Documents`, seen by the Files app and
other apps, still there after an uninstall, and found again by a new install.

**The answer.** Delupad makes the folder `Documents/Delupad/notes` itself, which needs no permission,
and opens Android's folder picker inside it. The person taps **Use this folder**, then **Allow**. The
mirror we have stays underneath. A new install does the same two taps and finds the notes there.

## Today

| Fact | Where |
|---|---|
| A first launch fills a library in private storage before any screen is shown | `android.rs` `seed_library` |
| Uninstalling deletes it. There is no Android backup of it | manifest `allowBackup="false"` |
| A picked folder is copied to a mirror in private storage. The app works on the mirror | `android/saf.rs`, `android/mirror.rs` |
| A save goes to the mirror first, then out to the folder. The folder is read when the app opens, comes back or leaves | `write_back`, `rescan` |
| A write that fails, or access that is gone, is only a line in the log | `android.rs` `write_back` |
| Comments, highlights, Trash and History (`.delu/`) never reach the folder | `Saf.SKIP`, `shared_mirror.rs` `UNLISTED` |
| The picker opens at the top of the storage, where no folder can be used | `picker_initial.rs` |
| Measured on a phone: 500 notes copied in for the first time in 9.9 s, 1,875 in 47 s | phone check, 25 December 2026 |

We support Android 8 (API 26) and newer, and target API 36. The app is an `.apk` on GitHub today, not on Google Play.

## The four ways

| | A. Picker at Documents | B. All files access | C. MediaStore, no permission | D. Folder made first, then the picker |
|---|---|---|---|---|
| Steps after Continue | Picker at Documents. Make a folder, name it, **Use this folder**, **Allow** | A page of the system settings. Turn on **Allow access to manage all files**, go back | None | Picker already inside `Delupad/notes`. **Use this folder**, **Allow** |
| After an uninstall | Files stay | Files stay | Files stay | Files stay |
| A new install finds them | The person looks for the folder and picks it | Turn the switch on again, then found by path | **No.** The files belong to the old install | Same two taps, and the picker shows the notes |
| Android versions | 8 and newer | 11 and newer. Older ones need the old storage permission | 10 and newer | 11 and newer. 8 to 10 fall back to A |
| Other apps' files | Seen | Seen | **Not seen**, so a folder synced by Syncthing looks empty | Seen |
| Access taken away | The mirror has every word. Say so, ask again | The notes cannot be opened until it is back | As B, and a file another app wrote anew may no longer be ours to read | As A |
| A write fails (full, card removed) | The words are in the mirror. Sent again later | The save fails, as on a computer | The save fails | As A |
| A change by another app | Seen on return to the app | Can be watched | Own files only | As A |
| 1,000 notes | First copy about 20 s (from the 500 measured). Then only what changed. Two copies on the phone | No copy. Random reads and writes [up to twice as slow](https://developer.android.com/training/data-storage/shared/media) as MediaStore on shared storage | As B | As A |
| Our code | All stays | `saf.rs`, `mirror.rs`, `shared.rs` and most of `Saf.java` could go, **if** picked folders were dropped too | A third way to store notes | All stays, a little added |
| Delu Sync and git | Work on the mirror. What they bring goes out to the folder | Work on the folder itself | Work on what the app can see | As A |
| Google Play | No review | Form and approval | No review | No review |

### What the sources say

- **Folder picker.** From Android 11 an app cannot be given the top of the storage or `Download`. `Documents` is not on that list ([access restrictions](https://developer.android.com/training/data-storage/shared/documents-files#document-tree-access-restrictions)). A grant that is kept lasts over restarts, and is lost when the folder is moved or deleted ([persist permissions](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions)). [`EXTRA_INITIAL_URI`](https://developer.android.com/reference/android/provider/DocumentsContract#EXTRA_INITIAL_URI) (API 26) sets where it opens; if that place cannot be found, the system chooses.
- **Making the folder without a permission.** Android's own source allows it: an app may create folders anywhere on shared storage but new ones at the top level (`isDirAccessAllowedForFuse` in [MediaProvider](https://android.googlesource.com/platform/packages/providers/MediaProvider/+/refs/heads/android16-release/src/com/android/providers/media/MediaProvider.java)). The guides do not say it in words, so slice 1 starts by trying it on a phone.
- **All files access.** Google asks for a form and an approval, and may remove an app without them. "Document management" is a permitted use, but the app must explain why the folder picker is not enough ([Play policy](https://support.google.com/googleplay/android-developer/answer/10467955)). We could not say that honestly: our picker way works. The permission opens every file in shared storage ([guide](https://developer.android.com/training/data-storage/manage-all-files)).
- **MediaStore.** After a reinstall, files are ["attributed to the previously installed version"](https://developer.android.com/training/data-storage/shared/media#app-attribution) of the app, and the permission that then helps covers pictures, video and sound, not `.md`. For documents the same page points to the folder picker.

### What other apps do

| App | Way |
|---|---|
| Obsidian | Asks at the first launch: device storage (recommended, kept after an uninstall, needs "All files" access) or app storage (deleted with the app) ([help](https://obsidian.md/help/android)) |
| Markor | Any folder, with all files access ([F-Droid](https://f-droid.org/en/packages/net.gsantner.markor/)) |
| Logseq | All files access ([F-Droid](https://f-droid.org/en/packages/com.logseq.app/)). People have [asked for the picker instead](https://discuss.logseq.com/t/use-storage-access-framework-for-best-privacy-compatibility/6462) |
| Syncthing | The fork uses all files access ([F-Droid](https://f-droid.org/en/packages/com.github.catfriend1.syncthingfork/)). The first app stopped in 2024: Google made "Play publishing something between hard and impossible", and nobody maintained it ([README](https://github.com/syncthing/syncthing-android)) |

B is the usual way because these apps work on real paths. We already have the hard part, the mirror.

### Why D and not B

- [CONSTITUTION](../../CONSTITUTION.md) Article 6 says to ask the system for the fewest permissions, and that article may not be loosened. A way that needs one folder rules out one that opens them all.
- B is not fewer steps, and its screen is a warning about every file on the phone.
- A refusal by Google would take the notes' home away from everyone at once.
- With B, a loss of access stops all writing. With D, the person writes on and nothing is lost.
- B's wins are speed at the first copy and seeing other apps' changes live. Slice 5 can get both closer.
- SQLite does not decide it: the app keeps no database, only files. Renames work under B, and under D the app's own saves are renames in private storage.

B is not offered as a second choice either: two ways to store notes means two sets of faults.

## 1. The words

### Getting started, page 1

> **Where your notes live**
>
> A writing app. Your notes are plain files in a folder you choose.
>
> Your notes will be saved in `Documents/Delupad/notes`
> They stay there if you remove Delupad. Android asks first: tap **Use this folder**, then **Allow**.
>
> [ **Continue** ]
> [ Use a folder I already have… ]
> [ Keep notes inside Delupad ]
> Only Delupad can open them there, and removing it deletes them.

| Moment | What is shown |
|---|---|
| Continue | The picker, inside `Documents/Delupad/notes` |
| The system asks | "Allow Delupad to access files in notes?" with Cancel and Allow (Android's words) |
| The folder is empty | The tutorial note goes in, page 2 opens |
| It holds notes (a new install) | "Opening 214 notes…", then page 2. No tutorial, no question |
| Android 8 to 10 | The second line reads: "Android asks first: make a folder in Documents, open it and allow it." The picker opens at Documents |
| **Back or Cancel in the picker** | The page stays, with: "**No folder chosen yet.** Try again, or keep your notes inside Delupad." |
| **Keep notes inside Delupad** | A library in private storage, as today, then page 2 |
| **× on the page**, or Android's Back on it | The same, and once: "Your notes are inside Delupad. Removing the app deletes them." with **Choose a folder**, which makes the folder and opens the picker in it, as Continue does |

Nothing is created before one of these. The app never opens the picker by itself.

### Other places

| Place | Words |
|---|---|
| Settings, the folder's row | `Documents/Delupad/notes`, or "Inside Delupad. Removing the app deletes them." with **Keep them in Documents…** |
| Settings, Add a folder | As today; the picker opens at Documents |
| A page after a write failed | "3 changes are not in your folder yet. They are safe inside Delupad." with **Try again** |
| Access is gone or the folder was moved | "Delupad can't reach `Documents/Delupad/notes`. 3 changes are only inside Delupad." with **Choose the folder** |
| [Tester guide](../beta/tester-guide.md), [Android page](../development/android.md), [README](../../README.md) | Where the notes are, and what removing the app deletes |

The number is the files whose mirror differs from the record of the last sync. It is counted, not guessed.

## 2. People who already have notes inside the app

Article 7: nothing moves by itself. An update changes no library and no path.

**The offer, once for each library,** as a line above the open note:

> Your notes are inside Delupad. If you remove the app, they go too.
> [ **Keep them in Documents** ] [ Not now ]

"Not now" ends it for good; the row in Settings stays.

**How it is safe: the notes stay where they are, and the folder gets a copy.** The private library
becomes the mirror of the new folder. That is one line in the list of picked folders, not a move.

1. Delupad makes `Documents/Delupad/<library name>`, or "<name> 2" if that is taken, and opens the picker there.
2. The first sync has no record, so it only adds: every note goes out, and nothing is deleted on either side. A note of the same name with other text is kept beside ours.
3. "Copying 214 notes…", then "Your notes are now in `Documents/Delupad/Demo` too." The second line shows only when every file has landed.
4. Stopped halfway, it goes on at the next open. The private copy was never touched.

Comments, History, Trash, order and settings stay as they were, because the library did not move. "Keep
notes inside Delupad" followed later by a change of mind is this same path. A library with a folder
cannot be renamed in the sidebar, as for picked folders today.

## 3. What lives where

| What | Where | After an uninstall and a new install |
|---|---|---|
| Notes, pictures, attachments | The folder, and the mirror | **Kept** |
| Changes not yet in the folder | The mirror | Lost. This is why the app must say so (slice 2) |
| Comments, highlights, Graph choices, pins and order, Trash | `.delu/` in the mirror only; also in the folder from slice 4 | Lost until slice 4, then kept |
| History (20 versions a note) | `.delu/library/history` in the mirror | Lost. On a computer it is beside the notes and stays |
| Settings, "seen" marks | Private storage | Lost |
| AI keys, sync keys, sign-ins | Android's keystore, private storage | Lost, and that is right |
| The permission for the folder | Android | Asked again: two taps |

History stays inside: it is a copy of a note for every few minutes of writing, and each would go through
the picker's slow way. "Clear storage" in Android's settings does the same as an uninstall.

Slice 4 carries exactly what `is_synced` allows ([sync-protocol](sync-protocol.md), section 1). It also
lets comments travel when another app syncs the folder with a computer. Comment logs that changed on both
sides are joined line by line, never kept twice.

## 4. Losing access, and sync

- **A save is on disk in the mirror before the folder is touched.** No failure of the folder can lose it.
- A failed write is tried at the next save, at the next open and when **Try again** is pressed. No timer.
- A folder that cannot be listed is never read as empty, so nothing goes to the Trash. This holds today.
- **Android takes the permission away when the folder is renamed, moved or deleted,** and does not give it back when the old name returns (seen on a Pixel 7, 29 December 2026, three ways: no permission is left on the app's list). Only the person can give it again, so the line keeps **Choose the folder**, and what waits goes out then.
- **Choosing the folder again** keeps the mirror and forgets what the folder held: both sides are joined and nothing is deleted. Remembered, it would read an empty new folder as "all deleted". The price: a note deleted elsewhere in that time comes back. The record keeps only which files were written here since the last sync:
  - A file not written here takes the folder's text, and the text it had goes to History.
  - A file written here goes out. If the folder's changed too, the folder's is kept beside it as a conflict copy.
- **Other text on both sides that was never synced** (a new note written while the folder was away, or a first sync): the folder's text keeps the name, with the links that go by it, and ours is kept beside it as a conflict copy, which goes to the folder. Comments stay with the `delu-id` in the text that carries it. An open note changes as it does for any change from outside.
- **After a run with nothing failed, every note has the same text on both sides** (files past the size and count limits aside).
- **Delu Sync and git** need no change. They work on the mirror, and what they bring goes out as a save does. With the app closed, nothing moves in either direction.

## 5. Slices

No release goes out between 1 and 2.

| | Work | Tests | On the phone |
|---|---|---|---|
| **1. A new person gets a folder** | First try the folder on a phone, with no permission. A fresh install starts with an empty folder list and fills nothing. Make the folder, open the picker in it (at Documents if it could not be made), page 1 with all its rows above, the count while notes are copied in. An existing `notes` is used as it is, not "notes 2" | Page 1 in each state at 320 and 390. Fresh start creates nothing. An existing library starts as before. An empty folder gets the tutorial, one with notes does not. The picker's address | Install, two taps, write. The file is in Files and opens in another app. Uninstall: still there. Install: two taps, the same notes. Also Back, Cancel, ×, keep inside |
| **2. Say when words are not in the folder** | The count, the two lines, Try again, Choose the folder, the record dropped then | The shared-folder model test with access lost, a failed write and another folder chosen: no text is ever missing from both sides, nothing is trashed | Rename the folder in Files while the app is open, write, choose it again. Fill the storage |
| **3. The offer for notes inside the app** | The line, the Settings row, the private library as the mirror, the closing words | The library is byte for byte the same before and after. Killed at every step and gone on. A name that is taken | An install with two libraries of test notes: one accepted, one "Not now". Compare hashes |
| **4. Comments and Trash go with the notes** | `.delu/` by `is_synced`, logs joined by line | Two sides comment on one note: both are kept. Never a "(conflict)" file under `.delu/` | Comment, uninstall, install: the comment is on its words |
| **5. Only if wanted: faster, and live** | Find where the 20 ms a note go. Watch the open note's folder while the app is in front: Android's own storage provider reports changes to a listing that is held open ([FileSystemProvider](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/core/java/com/android/internal/content/FileSystemProvider.java)) | One change, one read; nothing while still | 1,000 notes: first copy, one save, an hour idle |

Not built: moving libraries, finding a folder by searching the phone, a second way to store notes,
anything special for Android 8 to 10 beyond its line of text.

**Not known yet:** whether every maker's picker opens inside the folder; the time to copy 1,000 notes out
(500 in took 9.9 s, and out takes more steps for each file). Slices 1 and 3 measure both.

## 6. The owner's answers, 29 December 2026

1. **The folder** is `Documents/Delupad/notes`, the same as on a computer.
2. **Comments, highlights and the Trash** go into the folder later (slice 4).
3. **No "all files" permission.**
