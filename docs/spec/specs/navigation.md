# Navigation: history, back and forward, and leaving full-page views

*Written 4 Dec 2026. Status: accepted; the owner answered the four open questions on 4 Dec 2026 (§14). Designed the same day; §11.3 lists where the mockups differ from this text. Builds on [BRIEF.md](../BRIEF.md), [CONSTITUTION.md](../../../CONSTITUTION.md), [DESIGN.md](../../../DESIGN.md) (§5, §9, §10, §12), [design-notes.md](../../../design/design-notes.md) (§7, §11.6), [motion.md](../../../design/motion.md), [idea-visualisation.md](idea-visualisation.md) and [voice-capture.md](voice-capture.md). Generic mechanics follow Zed's navigation history (§4). Mockups: [mockup-navigation.html](../../../design/mockup-navigation.html), frames in `design/navigation/` (§11).*

Two owner requests:

1. "If the user clicks an internal link to another doc, they should have a back button to go back to where they came from."
2. The settings page's close control, "esc back to writing" at the far top right, "is a bit of an awkward position".

Both are one problem: Delu has no visible idea of *where you came from*. This spec gives every window one navigation history, puts Back and Forward where people look for them, and makes every full-page view (Settings, Graph, Trash) leave through that same history, so "close" always means "back to the exact place I was".

---

## 1. What exists today

| Piece | Where | State |
|---|---|---|
| A per-window history of documents | [nav_history.rs](../../../apps/delu-pad/src/nav_history.rs), field `Workspace::nav` in [app.rs](../../../apps/delu-pad/src/app.rs) | Inherited from the Quiet fork. Records only documents (`Workspace::try_open` calls `visit`). 100 entries back, unbounded forward. Skips deleted documents lazily. No position per entry: scroll comes back through the per-document reading position, so two visits to one note share one position |
| Shortcuts | `nav_history::bind_keys` | ⌘[ and ⌘] (Ctrl on Windows and Linux, plus Alt+← and Alt+→). In a board, ⌘[ and ⌘] stay "send backward" and "bring forward" |
| Menu | `nav_history::menu` | Go › Back, Forward in the macOS menu bar |
| Visible buttons | none | Not in the top bar, the mockups or DESIGN.md |
| Mouse buttons 4 and 5 | GPUI maps them to `MouseButton::Navigate` on every platform (§6.2) | The app does not listen for them |
| Settings exit | [delu_settings.rs](../../../apps/delu-pad/src/delu_settings.rs) `settings-esc`, around line 1286; `close_settings` in [settings.rs](../../../apps/delu-pad/src/settings.rs) around line 2660 | "esc back to writing" at the far right of the top bar. Returns to `settings_from` (the document, the folder, or the default page), not to a position |
| Graph exit | Esc in [app.rs](../../../apps/delu-pad/src/app.rs) around line 4225 | Esc clears the path, then the focus, then closes the Graph (idea-visualisation §7.1). No button |
| Trash exit | shares `settings_from` with Settings | Hides the library sidebar like Settings does; no visible exit |
| Phone back | `phone-back` in [delu_mobile/shell.rs](../../../apps/delu-pad/src/delu_mobile/shell.rs), around line 809 | Always goes to the library (`View::Default`), whatever you came from |
| Android system back | `set_back_handler` and `set_back_enabled` exist in the vendored GPUI Android backend (patch 0061) | Not wired in the app. The manifest sets `enableOnBackInvokedCallback="false"` |
| Web URL | [platforms/web/index.html](../../../platforms/web/index.html) reads `?lib=`, `?input=` and other debug parameters | The URL never changes; the browser's Back leaves the app |

So request (a) is mostly a visibility and scope problem: the history exists but is invisible, document-only, and position-blind.

---

## 2. Principles

1. **One history per window, one meaning of "back".** Every control that says back (the arrow, ⌘[, mouse button 4, the browser's Back, Android's system back, the phone chevron, the settings exit) walks the same list.
2. **Back returns to the exact place.** The same note, scrolled to the same spot, with the caret where it was. Not the top of the note, not the folder.
3. **Close is Back.** Leaving Settings, the Graph or Trash goes to the entry before it in the history. There is no separate "where did I open this from" state.
4. **The history is a convenience, never a store.** It holds ids and positions only, it is bounded, it is never written to the notes folder, and losing it loses nothing.
5. **Quiet controls.** Two small arrows where every browser, Finder and Zed put them. They never move, never animate at rest, and grey out instead of vanishing.

---

## 3. Vocabulary

| Term | Meaning |
|---|---|
| **Place** | What the main pane shows: a note, a folder page, Today, Inbox, Unfiled, the Graph (with its focus), Trash, or a Settings page |
| **Position** | Where you were in a place: scroll anchor and caret for a note; camera and focus for the Graph; scroll for a list |
| **Entry** | One place plus its position, in the history |
| **Move** | Anything that replaces the current place, or jumps far within a note (§5) |
| **Back stack, forward stack** | The entries behind and ahead of the current one, per window |

User-facing words: "Back" and "Forward", the macOS and browser words. Tooltips: "Back to *Parking reform*  ⌘[", "Forward to *Flat hunt*  ⌘]". The menu bar keeps Go › Back, Forward.

---

## 4. Reference: Zed's navigation history

The generic mechanics follow Zed. Files are cited at the commit Delu vendors GPUI from, `e2f00a41ac6789f0ae52b229567ad5715266e400` ([vendor/zed/upstream.toml](../../../vendor/zed/upstream.toml)). Only the GPUI crates are vendored; `workspace` and `editor` are read from GitHub.

| What | Zed file | Lines (approx.) | What Delu takes |
|---|---|---|---|
| `GoBack`, `GoForward` actions | [crates/workspace/src/pane.rs](https://github.com/zed-industries/zed/blob/e2f00a41ac6789f0ae52b229567ad5715266e400/crates/workspace/src/pane.rs) | 286 to 292 | Same names. Delu already has them in `nav_history` |
| `MAX_NAVIGATION_HISTORY_LEN = 1024` | pane.rs | 323 | A bound on every stack. Delu keeps 100 (§7) |
| `NavHistory(Arc<Mutex<NavHistoryState>>)` with `backward_stack`, `forward_stack`, `closed_stack` as `VecDeque`s, and a `mode` | pane.rs | 472 to 485 | Two `VecDeque`s and a mode. No closed stack (Delu has no tabs to reopen). No mutex: one window, one thread |
| `NavigationMode`: `Normal`, `GoingBack`, `GoingForward`, `ClosingItem`, `ReopeningClosedItem`, `Disabled` | pane.rs | 489 to 497 | `Normal`, `GoingBack`, `GoingForward`, `Disabled`. The mode decides which stack the outgoing entry goes to. Delu's `going: Option<(Dir, String)>` is the same idea; this spec makes it an enum |
| `NavigationEntry { item, data: Option<Arc<dyn Any>>, timestamp, is_preview, row }` | pane.rs | 507 to 516 | An entry is a weak reference to the thing plus opaque per-item position data. Delu: `Entry { place, pos }` with `pos` a typed enum so it can be serialised on the web (§8.3) |
| `NavHistory::push`: in `Normal` push to back and clear forward; in `GoingBack` push to forward; in `GoingForward` push to back; each `pop_front` at the bound | pane.rs | 4911 to 4989 | Exactly this |
| `NavHistory::pop(mode)` | pane.rs | 4894 to 4909 | Exactly this |
| `remove_item` and `retain_entries` drop a closed item's entries from all stacks | pane.rs | 4991 to 5000, 5067 to 5080 | Delu drops dead entries lazily at navigation time instead (§7.2), so a restored note comes back |
| `Pane::navigate_backward` defers to `Workspace::go_back` | pane.rs | 930 to 953 | Defer the step to after the current event, so a Back fired inside a render or a key handler never re-enters |
| Back and Forward `IconButton`s, disabled by `can_navigate_backward`/`forward`, tooltip with the bound key | pane.rs | 3505 to 3560 | Same: disabled, not hidden; tooltip shows the key |
| `on_mouse_down(MouseButton::Navigate(Back/Forward))` on the pane | pane.rs | 4739 to 4765 | Same listener on the window root (§6.2) |
| `Workspace::navigate_history_impl`: pop; if the item is gone, reopen by path; if the step changed nothing (`navigated == false`), loop to the next entry | [crates/workspace/src/workspace.rs](https://github.com/zed-industries/zed/blob/e2f00a41ac6789f0ae52b229567ad5715266e400/crates/workspace/src/workspace.rs) | 3363 to 3490 | The skip loop: a step that lands where you already are, or on something gone, tries the next entry. Delu reopens by note id rather than path. Checked against the upstream file at this commit (4 Dec 2026): Zed's `pop` takes the entry off the stack before the check, so an entry it skips is **dropped**; Delu skips but **keeps** it (§7.3), so a restored note comes back. Zed also decides "changed nothing" by position (`Item::navigate` returns false when the caret is already at the offset; the item index is the other test); Delu decides by place, because in-note jumps are not moves yet (§5.2), so a step to an entry for the note you are on is skipped whatever its position |
| `go_back`, `go_forward` | workspace.rs | 3493 to 3509 | Same |
| `Item::navigate(data)`, `include_in_nav_history` | [crates/workspace/src/item.rs](https://github.com/zed-industries/zed/blob/e2f00a41ac6789f0ae52b229567ad5715266e400/crates/workspace/src/item.rs) | 221, 384 | Each surface (note, board, table, Graph, list) restores its own position and says whether it took part |
| `NavigationData { cursor_anchor, cursor_position, scroll_anchor, scroll_top_row }` | [crates/editor/src/editor.rs](https://github.com/zed-industries/zed/blob/e2f00a41ac6789f0ae52b229567ad5715266e400/crates/editor/src/editor.rs) | 1671 to 1676 | Position = an anchor that survives edits plus a plain fallback |
| `MIN_NAVIGATION_HISTORY_ROW_DELTA = 10` | editor.rs | 307 | In-note jumps count only when far (§5.2) |
| `Editor::navigate`: resolve the anchor, else clip the fallback point; set scroll anchor; move the caret without pushing history | [crates/editor/src/items.rs](https://github.com/zed-industries/zed/blob/e2f00a41ac6789f0ae52b229567ad5715266e400/crates/editor/src/items.rs) | 653 to 700 | Restore with history pushing disabled, so restoring is not itself a move |

Where Delu departs from Zed, and why:

- **No de-duplication of earlier visits.** Zed's `push` removes any older entry with the same item and row (`retain(!is_same_location)`), so the back stack lists each place once. A browser keeps them all. Delu follows the browser, because on the web the browser's own history is the stack (§8) and cannot be de-duplicated. Only an immediate repeat (the same place and position as the current entry) is dropped, as today.
- **Per window, not per pane.** Delu has one main pane per window.
- **No persistence across launches** on native, as in Zed. The web keeps it across a reload because the browser does (§8.4).

---

## 5. What counts as a move

### 5.1 Moves (a new entry; the forward stack is cleared)

| Source | Example | Notes |
|---|---|---|
| Wikilink or internal link in a note | Click `[[Parking reform]]`, ⌘-click, Enter on a focused link | Includes links in tables, callouts, boards and embeds. A link to a heading or block lands on it (§5.2) |
| Link in a margin note or a Delu card that names a note | "Contradicts *Flat hunt* ¶4" | |
| Search results, the sidebar search field | Enter on a result | Lands on the matched block |
| Palette (⌘K) | A note row, a `#tag` row, "Open settings", "Show the Graph" | Command rows that do not change the place (toggle focus mode) are not moves |
| Graph | Open a node (double-click, Enter, "Open note" in the side panel), open from Tensions or the proposal queue | Opening the Graph itself is a move. Selecting, focusing and path-finding inside it are **not** moves; they change the Graph entry's position (§5.3) |
| Connections panel and local graph | Open a related note | |
| Backlinks ("Linked here") | Click a backlink row | Lands on the linking block |
| Voice filing | "Filed in *Weekly review* · Show" jumps there | voice-capture §8. Filing itself is not a move; the jump is |
| Settings | Open with ⌘, the gear, the palette, or a deep link such as "Set up a key" on a margin banner | One entry for all of Settings (§9.2) |
| Graph, Trash | Open from the sidebar, palette or ⌘⇧G | |
| Library places | Sidebar rows: a note, a folder page, Today, Inbox, Unfiled, Pinned | Decided (§14 Q1): they count, as in every browser and as today |
| New note | ⌘N, "New note here" | You can go back to where you were |
| Note opened from outside | Finder, a `delu://` link, a share target | A move in the window it lands in |

### 5.2 Jumps inside the open note

A jump inside the same note counts as a move when **all** of these hold, after Zed's `MIN_NAVIGATION_HISTORY_ROW_DELTA`:

- it came from a link, a search hit, a backlink, a heading in the outline, or Go to block;
- the target block is not the block the caret is in;
- the target was off screen, or at least 10 blocks away.

Plain scrolling, arrow keys, clicks in the text, find-in-note (⌘F) next and previous, and margin-note navigation (⌥] / ⌥[) are not moves. They only update the current entry's position.

### 5.3 Not moves

- Opening and closing transient layers: the palette, menus, the slash menu, margin cards, the phone sheet, the drawer, dialogs, toasts. Esc and system back close these **before** touching history (§6.4).
- Settings page changes inside Settings: they replace the Settings entry's page (§9.2).
- Graph camera, focus, filter, layout switch ("Links · Meaning · Table"): they update the Graph entry's position.
- Undo, redo, a sync that changes the open note, a rename.
- A step that fails: if the open note cannot be saved (`Confirm::SaveFailed`), nothing moves and both stacks stay as they were (the existing `a_step_counts_only_once_open` test).

---

## 6. Controls

### 6.1 Buttons

**Desktop, wide and expanded classes.** Two icon buttons at the left of the 44 px top bar, before the crumb: `chevron-left` and `chevron-right` (Nucleo UI Outline 18), 28 × 28 hit area, radius 6, 2 px apart, 12 px before the crumb. Ink `--ink-3`; hover fill `--paper-3`; disabled `--ink-4` with no hover and no tooltip key. They are always present, so the crumb never shifts.

- Sidebar shown: the arrows start 16 px from the sidebar's right hairline.
- Sidebar hidden: the arrows follow the sidebar toggle (and the macOS traffic lights, using `design::chrome::bar_clear`).
- Graph: before the "Graph" title in its own top bar.
- Settings: the settings column has its own exit (§9). The top bar keeps the arrows too, so the shortcut and the arrows mean the same everywhere.
- Focus mode: the arrows hide with the rest of the chrome; the shortcuts still work.

**History menu.** Right-click, or press and hold for 500 ms, on either arrow: a menu of up to 12 entries in that direction, nearest first. Each row: kind icon (note, folder, Graph, Trash, Settings), title in the UI face, and for notes the folder in `--ink-3`. Choosing a row jumps there in one step (several pops at once). Entries that no longer exist are left out.

**Medium class and tablets (56 px top bar).** After the sidebar button: back and forward, 44 × 44 targets (48 when the input mode is touch), then the title. Tablet landscape adds the folder crumb after the title, as today.

**Phone (compact, 48 px top bar).** The existing chevron becomes Back, and its label names where Back goes, as iOS does: "‹ Essays" when you came from the Essays folder, "‹ Parking reform" when you followed a link from that note, "‹ Library" when the stack is empty (it then goes to the library, as today). The label truncates with an ellipsis at the available width. There is no forward button on the phone; Forward lives in the palette ("Go forward") and on ⌘] with a hardware keyboard.

### 6.2 Keys, mouse and trackpad

| Input | Back | Forward | Platforms | Notes |
|---|---|---|---|---|
| Keyboard | ⌘[ | ⌘] | macOS | Existing. In a board, ⌘[ and ⌘] stay layer order (the board's key context is deeper) |
| Keyboard | Ctrl+[ and Alt+← | Ctrl+] and Alt+→ | Windows, Linux | Existing |
| Vim mode | Ctrl+O | Ctrl+I | all | Existing in `editor/vim.rs` |
| Mouse button 4 and 5 | Back | Forward | Windows (`XBUTTON1/2`, [gpui_windows/src/events.rs](../../../vendor/zed/crates/gpui_windows/src/events.rs) line 364), Linux X11 buttons 8 and 9 ([x11/event.rs](../../../vendor/zed/crates/gpui_linux/src/linux/x11/event.rs) line 29), Wayland `BTN_SIDE`/`BTN_EXTRA` ([wayland/client.rs](../../../vendor/zed/crates/gpui_linux/src/linux/wayland/client.rs) line 2361) | GPUI turns these into `MouseButton::Navigate` ([gpui/src/interactive.rs](../../../vendor/zed/crates/gpui/src/interactive.rs) line 465). Listen on the window root with `on_mouse_down`, as Zed's pane does |
| Swipe event | Swipe right | Swipe left | macOS | GPUI maps `NSEventType::Swipe` to `Navigate` ([gpui_macos/src/events.rs](../../../vendor/zed/crates/gpui_macos/src/events.rs) line 223). This covers mice that send swipes (Logitech MX), the Magic Mouse, and the trackpad when System Settings › Trackpad › "Swipe between pages" is set to three fingers |
| Two-finger trackpad swipe | | | macOS | **Not in v1.** macOS's default two-finger "swipe between pages" arrives as horizontal scroll and needs `trackSwipeEventWithOptions`, which GPUI does not implement. A vendored patch could add it later; it would also have to give way to horizontal scrolling in tables and boards. The three-finger swipe works now |
| Browser gestures | | | web | The browser's own two-finger swipe, Back button, mouse buttons and ⌘[ act on the browser history, which the app mirrors (§8). The app must not also act on them (§8.5) |
| Edge swipe | | | iOS (later) | GPUI's iOS backend has `on_back_gesture` ([gpui/src/gestures.rs](../../../vendor/zed/crates/gpui/src/gestures.rs) line 400). design-notes §11.6 keeps edge swipes out on web and Android because the browser and the system own the edges. iOS is deferred |

### 6.3 Android system back

Wire GPUI's `set_back_handler` and `set_back_enabled` ([gpui_android window.rs](../../../vendor/zed/crates/gpui_android/src/android/window.rs) lines 101 and 449; the trait methods are in [gpui/src/platform.rs](../../../vendor/zed/crates/gpui/src/platform.rs) line 1478). GPUI's `Window` has no public wrapper for them yet: add one in a small vendored patch (`cargo xtask vendor save android-back`).

One pure function decides what back does, in this order (it extends design-notes §11.6, "same as Esc"):

1. Close the top transient layer: menu, palette, dialog, the phone sheet (first to content height, as swipe-down does), the drawer.
2. Dismiss the on-screen keyboard if it is up and nothing else is open. (Android does this itself before calling the app; listed so tests cover it.)
3. Inside Settings on a phone: from a page to the Settings list.
4. Go back in history.
5. With an empty back stack and a note open: go to the library.
6. In the library: leave the app: finish the activity, as the framework does for a Back it does not handle at the root of a task, so the task goes to the background and the next launch starts on the last note.

The handler stays enabled (`set_back_enabled(true)` at install) and the app finishes the activity in case 6. Reporting the press unhandled is not enough on Android 13+: the window's input method keeps an `OnBackInvoked` callback registered, so an unhandled Back reaches the IME's callback and the app stays (emulator-5554, API 36, 9 Dec 2026). The system's predictive "back to home" animation is therefore not used. Predictive back inside the app (`enableOnBackInvokedCallback="true"` with progress) is out of scope; the manifest keeps `false`.

### 6.4 Esc

Esc keeps its meaning: close the top layer, then return to the caret (DESIGN.md §12). On a full-page view with nothing open on top, Esc leaves the view through history (§9). In Settings it is one layer at a time: a menu closes first, then a phone page goes to the Settings list (and the tablet portrait's section list closes), then Settings leaves. In a note, Esc never goes back: it would fire while writing.

---

## 7. The stacks

### 7.1 Data

```rust
// apps/delu-pad/src/nav_history.rs (sketch). Pure, no GPUI types, wasm-safe.
pub(crate) struct NavHistory {
    back: VecDeque<Entry>,      // bounded by MAX
    forward: VecDeque<Entry>,   // bounded by MAX
    at: Option<Entry>,
    mode: Mode,                 // Normal | GoingBack(seq) | GoingForward(seq) | Disabled
    next_seq: u64,              // matches the web history state (§8)
}
pub(crate) struct Entry { seq: u64, place: Place, pos: Option<Pos> }
#[non_exhaustive] pub(crate) enum Place {
    Note(NoteId), Folder(FolderKey), Today, Inbox, Unfiled, Pinned,
    Graph, Trash, Settings(SettingsPage),
}
#[non_exhaustive] pub(crate) enum Pos {
    Text { scroll: BlockAnchor, caret: Option<CaretAnchor> }, // block id + offset, with a fallback index
    Board { camera: Camera },
    Table { row: u32 },
    Graph { focus: Option<NoteId>, camera: Camera, layout: GraphLayout },
    List { first_row: u32 },
}
```

- **Leaving records the position.** Before a move, the current entry's `pos` is read from the surface and stored, then the entry goes onto the back stack (Zed pushes the outgoing item's `NavigationData` the same way).
- **Restoring does not record.** The step runs in `GoingBack` or `GoingForward` mode, and the surface restores its position with history pushing off (Zed's `SelectionEffects::nav_history(false)`).
- **Anchors survive edits.** `BlockAnchor` is the block id plus the offset of the viewport top inside it, plus the block's index as a fallback. If the block is gone, use the index, clipped; if that fails, the note's reading position; then the top. The caret is a block id and a character offset, clipped to the block.
- **Defer the step** to after the current event (`window.defer`), as Zed does, so a Back from inside a key handler never re-enters the workspace.

### 7.2 Limits, memory and lifetime

| Rule | Value | Why |
|---|---|---|
| Entries per stack | 100 back, 100 forward; the oldest drops first | The existing `MAX`. Zed's 1024 is for code jumps; people rarely go back more than a few dozen notes |
| Size of one entry | about 80 bytes plus the id (ids are short strings; titles are not stored) | Titles are looked up live, so a rename shows the new name |
| Most memory per window | under 32 KB | Constitution Article 1: does not grow with the library |
| Lifetime | the window. A new window starts empty. Closing the window drops it | As Zed |
| Disk | never written to the notes folder or `.delu/` | Principle 4 |
| Web | mirrored in `sessionStorage` (§8.4), at most 200 entries | Survives a reload, not a closed tab |

### 7.3 Deleted, moved, renamed

Note ids are stable across rename and move (writes go by id: [tree_writes.rs](../../../apps/delu-pad/src/tree_writes.rs)), so:

- **Renamed or moved:** the entry still works; the tooltip and menu show the new title and folder.
- **Moved to Trash:** skipped when stepping, as today (`documents_gone_are_skipped`), but **not removed** from the stacks: if the note is restored, the entry works again. The skip is Zed's loop in `navigate_history_impl`: pop, check, try the next.
- **Purged, or deleted on another device and synced:** skipped the same way. Entries are removed only when they fall off the bound.
- **A note became a folder, or a folder was removed from the sidebar:** skipped.
- **A Graph entry whose focus note is gone:** opens the Graph without a focus.
- **Every entry in a direction is gone:** the button is disabled. The check runs when the stacks change and when the library changes, not per frame.
- **Nothing is shown for a skip.** Skipping is silent; the arrow's tooltip always names the real target, so there is no surprise.

---

## 8. The web build

### 8.1 The browser's history is the stack

On the web the browser's session history is authoritative, so the browser's Back button, its swipe gesture, mouse buttons and the Android system back on Chrome all work with no extra code paths:

- **Every move** calls `history.pushState({ delu: 1, seq, place }, "", url)`.
- **Position updates** (scrolling, a Graph focus change, a Settings page change) call `history.replaceState` on the current entry, at most once per 500 ms of quiet so scrolling does not spam the API.
- **The app's own Back and Forward** (arrow, ⌘[, palette) call `history.back()` and `history.forward()` and do nothing else.
- **`popstate`** is the only place the web build steps: read `state.seq` and `state.place`, compare with the current `seq` to know the direction, and open the place. Because the state carries the place itself, a step works even after the app's own mirror has dropped old entries.
- **The arrows' enabled state** comes from the mirror's stacks (the browser does not expose `canGoBack` everywhere).

Add the web-sys features `History`, `PopStateEvent` and `Storage` to the existing list in [apps/delu-pad/Cargo.toml](../../../apps/delu-pad/Cargo.toml). The code lives in a new `web/nav.rs` next to `web/storage.rs`.

### 8.2 URLs

Hash routes, so the static web folder needs no server rewrites, and the existing query (`?lib=`, `?input=` and the rest) is kept as is:

| Place | URL hash |
|---|---|
| Note | `#/n/<id>` |
| Folder page | `#/f/<key>` |
| Today, Inbox, Unfiled, Pinned | `#/today`, `#/inbox`, `#/unfiled`, `#/pinned` |
| Graph | `#/graph`, or `#/graph/<id>` with a focus |
| Trash | `#/trash` |
| Settings | `#/settings/<page>` (`general`, `editor`, `appearance`, `delu`, `library`, `graph`, `shortcuts`, `about`) |

The id is the library's opaque note id, never the title or path: browser history is often synced to a browser account, and note titles are private (§14 Q2). `document.title` stays "Delu Pad" for the same reason.

### 8.3 Opening from a URL

On load, after the library is ready, the hash opens its place with `replaceState` (not a push). An unknown id or a malformed hash opens the default page, replaces the hash with the default page's, and shows the toast "That note isn't in this library." Nothing else in the URL is touched.

### 8.4 Reload

A reload keeps the browser's session history and its state objects, but the app's mirror is gone. The mirror (seq, place and position only) is written to `sessionStorage` under `delu.nav` on each change and read back on load. If it is missing or does not contain the current `seq`, the app starts a fresh mirror from the current entry: Back still works, because `popstate` carries the place.

### 8.5 No double steps

The browser already acts on mouse buttons 4 and 5, its own swipe, and on macOS ⌘[ and ⌘]. On the web build:

- The app does **not** bind `MouseButton::Navigate` ([gpui_web/src/events.rs](../../../vendor/zed/crates/gpui_web/src/events.rs) line 1266 maps them); the browser's step arrives as `popstate`.
- For ⌘[, ⌘], Ctrl+[ and Alt+←/→ the app calls `history.back()` or `forward()` and the key event must be `preventDefault`ed so the browser does not step too. Check in the Orca browser that one key press is one step (§12.3); if `gpui_web` does not prevent the default for handled keys, add that to the web patch set.

### 8.6 Layers on the phone-sized web

On a compact-width web page, Android Chrome's back gesture would otherwise skip past an open sheet. When the phone sheet, the full-screen palette or the drawer opens, push a layer entry (`{ delu: 1, layer: true, seq }`, same URL). `popstate` onto the entry under a layer closes the layer; closing the layer by other means calls `history.back()` to remove its entry. Desktop-width layers do not do this.

---

## 9. Leaving full-page views

### 9.1 How other apps do it

| App | Settings is | Exit | Back inside settings | Notes |
|---|---|---|---|---|
| **Zed** | Its own window (Settings Editor, ⌘,), "a separate conceptual space with its own sense of focus" ([Zed blog](https://zed.dev/blog/settings-ui)) | Close the window: traffic light or ⌘W | Categories on the left; no back | Works because it is a window; Delu's settings is a page in the main window |
| **macOS System Settings** | Its own app window | Traffic light, ⌘W, ⌘Q | Back and forward chevrons at the top left of the content toolbar; ⌘[ goes back | Top-left back is the platform convention |
| **Notion** | A modal over the workspace, left nav | Esc, or a click on the scrim | none | A modal can use Esc and scrim because the page under it is still visible |
| **Obsidian** | A modal, left tab list | Close button at the top right of the modal, Esc. Users ask for ⌘W ([forum](https://forum.obsidian.md/t/cmd-w-should-close-the-settings-pane/71968)) | none | Notes have back and forward arrows at the top left of each tab |
| **Bear** | A standard preferences window (⌘,) | Traffic light, ⌘W | none | |
| **Linear** | A full page that replaces the app; the sidebar becomes the settings nav | "‹ Back to app" at the top of the settings sidebar; Esc | none | Closest to Delu: a full page in the same window, sidebar swapped for settings nav. Widely copied |

The pattern: **a settings window closes like a window; a settings page leaves from the top left, at the head of its own navigation.** Delu's settings is a page that swaps the library sidebar for its own nav (DESIGN.md §10, [settings.png](../../../design/settings.png)), so it is Linear's case. The top-right "esc back to writing" sits where a modal's close button would be, on a screen that is not a modal, far from the nav the eye is already scanning, which is why it feels awkward.

### 9.2 Settings

**Placement.** The first row of the settings column, where the "Settings" section label sits now, becomes the exit:

- Desktop and tablet landscape: a 28 px row (rows are 28 high, radius 6): `chevron-left` 16 px in `--ink-3`, then the **name of the place Back goes to** in UI 13 / 600 `--ink`, truncated, then an `esc` key cap at the right edge. For example "‹ Stop making cities build par… [esc]". With no previous place: "‹ Notes". Hover fill `--paper-3`. Tooltip: "Back to *title*  Esc".
- Below it, 12 px down, the section label "Settings" stays, then the page list as today.
- A close at the right end of the settings top bar, on every layout: a ghost ✕ (28 px, 44 on touch, 48 on the phone bar), tooltip "Back to *title* (Esc)". It is one step with the exit row, Back, Esc and ⌘W, and it is always there, also at 1000 with the sidebar closed and on a phone, where the section column is hidden. It never steps inside Settings (owner, 5 Dec 2026; this supersedes "the right side is empty" above).
- The crumb "Settings › Delu" stays at the left, after the global arrows.
- Tablet portrait: the sidebar button opens the section list; Esc closes it first. The close in the bar leaves Settings.
- Phone: the chevron in the 48 px bar goes from a page to the Settings list; the list's left control is the library drawer (owner's change, 5 Dec 2026). The ✕ close sits at the right end of the same bar on both, so Settings always has a way back to the note.

**Why the destination's name and not "Back to writing".** You may have come from the Graph, Trash or a folder, so "writing" can be wrong; the name tells you exactly where you will land (principle 2) and matches the phone's "‹ Essays". The owner chose this over a fixed label (§14 Q3). The close's tooltip carries the same name.

**Why not a close button (×) at the top left.** × reads as "dismiss a modal" or "discard", and Settings saves every change at once. A back chevron says "go back where you were", which is what it does. The ✕ added on 5 Dec 2026 is at the right end, the place a window's close is, and never at the top left where it would compete with the named exit; the tooltip says where it goes.

**Behaviour.**

| Action | Result |
|---|---|
| Open Settings (⌘,, gear, palette, a deep link to a page) | A move: pushes one Settings entry |
| Change page inside Settings | Replaces the Settings entry's page; not a new entry. On the web, `replaceState` |
| The exit row, Esc (nothing open on top), ⌘W (§14 Q4), ⌘[, mouse back, browser back, system back | Back: to the entry before Settings, at its exact position and caret |
| ⌘] after leaving | Reopens Settings on the page you left |
| ⌘, while in Settings | Nothing (already there) |
| A Settings link that opens a note (for example "Show unused files") | A move like any other; Back returns to Settings on that page |
| Esc with a field focused (the key field, a stepper) | First blurs the field and keeps typed text; a second Esc leaves |

`settings_from` and `close_settings` are replaced by the history; `close_surface` is `go(Dir::Back)` with a fallback to the default page when the back stack is empty, and Settings, the Graph, Trash and a folder page each call it from their close. The close control's tooltip, the exit row and the phone chevron all read the destination through `back_name`.

### 9.3 Graph

- The Graph keeps the library sidebar (as in [desktop-graph-2000.png](../../../design/ideas/desktop-graph-2000.png)), so the global arrows in its top bar, before "Graph", are the exit.
- Esc keeps idea-visualisation §7.1: clear the path, then the focus, then leave the Graph, now **through history** (back to the exact note and position), not to a fixed view.
- ⌘W leaves the Graph like Settings (§14 Q4). ⌘⇧G toggles: in the Graph it goes back.
- Focus, camera, filters and layout are the Graph entry's position: Back into the Graph shows it as you left it.
- Opening a note from the Graph is a move; Back returns to the Graph with the same focus and camera.
- Phone: the Graph is a full screen with the "‹ *place*" chevron.

### 9.4 Trash

- **Show the library sidebar in Trash.** Trash is a list of notes like Inbox, and hiding the sidebar is why it has no visible exit today. With the sidebar, the global arrows and any sidebar row leave it. (Code: drop `View::Trash` from the sidebar-hiding checks in [app.rs](../../../apps/delu-pad/src/app.rs) around lines 3770 and 3830.)
- Esc (nothing open on top) and ⌘W go back, as in Settings.
- Restoring a note from Trash does not navigate. "Open" on a trashed note's preview is a move.

### 9.5 One rule for future full-page views

A view that **replaces the library sidebar** puts its exit as the first row of the column that replaced it, named after the destination. A view that **keeps the sidebar** relies on the top bar's arrows. Every such view leaves through history, on Esc, ⌘W, the arrows and every system back.

---

## 10. Budgets (the constitution)

| Article | Effect | Check |
|---|---|---|
| 1. Memory | Under 32 KB per window; ids and positions only; nothing loaded for entries behind you | Unit test on the bound; size of `Entry` asserted |
| 2. Power | No timers, no polling. Arrow states recompute on a stack change or a library change, never per frame. The web `replaceState` debounce is one scheduled callback | Idle probe unchanged (`cicd/perf.yaml`) |
| 3. Tokens | No AI involvement | n/a |
| 4. Latency | Back uses the normal open path: under the proposed 100 ms to open a 10k-word note. The position is applied on the first frame, without an animated scroll. The skip loop checks ids against the in-memory entry list, with no I/O | Add `perf-back.txt` to `tools/harness/examples`, timed like `perf-open.txt` |
| 5. The AI never writes your text | Navigation writes nothing to notes | n/a |

---

## 11. UI requirements for the designer (Fable)

Mockups are in `design/mockup-navigation.html` (built by `design/mockup-navigation.build.mjs`) with frames in `design/navigation/`, light first, dark where listed. The design rules are DESIGN.md §10b; the motion is `design/motion.md` §4, Navigation. Reuse existing tokens and components only: icon buttons, rows, key caps, menus, toasts. No new colours.

### 11.1 Screens and states

| # | Frame | States to draw |
|---|---|---|
| N1 | Desktop note, wide, top bar with arrows | Fresh window (both disabled); Back enabled; both enabled; Back hovered with tooltip "Back to *Parking reform*  ⌘["; Back pressed; keyboard focus ring on Back. Light and dark |
| N2 | Desktop, sidebar hidden | Traffic lights, sidebar toggle, arrows, crumb |
| N3 | Desktop, expanded class (1000 to 1323) and medium class | Arrows with the margin as gutter; medium with the drawer button |
| N4 | History menu | Right-click on Back: 8 rows mixing a note, a folder, the Graph, Settings; one long title truncated. Forward menu once |
| N5 | Following a link and coming back | Two frames: the caret on `[[Parking reform]]` in note A; after Back, note A at the same scroll with the caret on the link. Shows "exact place" |
| N6 | Settings, desktop, new exit row | Exit row at rest, hovered, keyboard-focused; long destination truncated; "‹ Notes" with no previous place; top bar without "esc back to writing". Light and dark. Replaces [settings.png](../../../design/settings.png) |
| N7 | Settings, tablet portrait and landscape | Portrait: chevron + crumb as exit. Landscape: exit row at the head of the section list |
| N8 | Settings, phone | Settings list with "‹ *place*"; a page with "‹ Settings". Resolves DESIGN.md discrepancy 32 only if the owner wants it here |
| N9 | Graph, desktop | Arrows before "Graph" in the Graph top bar; Back enabled |
| N10 | Trash, desktop | With the library sidebar, arrows, list of trashed notes |
| N11 | Tablet portrait and landscape note | Sidebar button, arrows (44 and 48 targets), title, crumb in landscape |
| N12 | Phone note | "‹ Essays" (came from the library); "‹ Parking reform" (followed a link); a long title truncated; dark variant |
| N13 | Phone Graph | Full screen with "‹ *place*" |
| N14 | Toast | "That note isn't in this library." (web deep link to a missing note), with the existing toast component |
| N15 | Focus mode | Arrows hidden (one frame, to confirm nothing remains) |

### 11.2 Motion moments

Add to [motion.md](../../../design/motion.md) §4 under a new "Navigation" heading, and to [mockup-motion.html](../../../design/mockup-motion.html):

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Back or Forward to a note | Same as "Open a note": drawn at once at the restored position, title and body fade from 0. No slide and no direction cue: pages never travel (motion.md §3 rule 5) | `--dur-short`, `--ease-out` | Instant |
| Restored scroll position | Applied on the first frame. Never an animated scroll | | Same |
| Landing on a block from a link, search or backlink | The existing block landing, if any. Back does **not** replay it | | |
| Arrow press | 1 px down | `--dur-micro`, `--nudge` | Colour only |
| Arrow becomes enabled or disabled | Ink colour blends | `--dur-micro` | Same |
| History menu | Menu motion: from its button, 4 px | `--dur-short`, `--shift-s` | Fade |
| Leave Settings | Settings fades out with no travel; the destination is drawn at once underneath | `--dur-exit`, `--ease-in` | Instant |
| Open Settings | Unchanged: fades in 16 px up | `--dur-medium`, `--shift-l` | Fade |
| Exit row hover | Background colour | `--dur-micro` | Same |
| Phone back | Same as Back to a note; the chevron label swaps at once | `--dur-short` | Instant |
| Leave the Graph | Graph fades out; no camera move | `--dur-exit` | Instant |

No Delu moment for navigation: it answers nothing the writer did to Delu.

### 11.3 Where the mockups differ from this text

The designer's pass (4 Dec 2026) departs from the sections above on the points below. On visual details the design wins ([CLAUDE.md](../../../CLAUDE.md)), so build from the mockups and DESIGN.md §10b on these points. The text above is left as first written; items 8 and 9 change behaviour, not only looks, and wait for the owner's nod.

| # | This spec says | The mockups draw | Why |
|---|---|---|---|
| 1 | §6.1: the pair is `chevron-left` and `chevron-right` | `arrow-left` and `arrow-right` (Nucleo UI Outline 18, both already in the app's icons) | Beside the crumb's "›", a greyed "›" reads as one more level. Rule: arrows are history; a chevron always has a name next to it ("‹ Parking reform", "Essays › Title") |
| 2 | §6.1: enabled ink `--ink-3` | `--ink-2`, the ghost icon button, the same as More | Colour is the only sign that an arrow works, and `--ink-3` is too close to the disabled `--ink-4` |
| 3 | §6.1: a disabled arrow has no tooltip | It has a plain one, "Back ⌘[", with no place | A grey arrow in a fresh window should still say what it is |
| 4 | §6.1: the history menu is rows only | A one-word label at the top, "Back" or "Forward", and the nearest row selected when it opens | The two lists look alike; Enter on a just-opened list is a plain Back |
| 5 | §6.1: at medium width and on tablets the bar gains the pair and keeps the rest | When the bar is full the folder leaves the crumb first, then the title is cut; the right side never moves. In tablet portrait the reader status folds to its counter, as on the phone | 96 px of arrows left "Stop making c…" of the title in portrait |
| 6 | §6.1: the phone says "‹ Library" when the stack is empty | "‹ Notes" | One word for "nothing before" everywhere, the one the owner chose for the exit row (§14 Q3) |
| 7 | §9.2: "‹ Stop making cities build par… [esc]"; the label 12 px below | About 18 characters fit in the 216 column beside the key cap: "‹ Stop making cities … [esc]". The tooltip carries the whole title. The label sits 14 px below | Measured in the frame. Truncation is the common case, so the tooltip matters |
| 8 | §9.2: in tablet portrait the top bar's chevron, before "Settings › Delu", is the exit | The bar is the same as in a note: sidebar button, the pair, then "Settings › Delu". The sidebar button opens the settings sections as the 320 drawer, and its first row is the named exit row | The pair never changes slot between views, the exit is named at every size (§14 Q3), and tablet portrait gets a page switcher. With the phone's Settings list (N8) this is a design for DESIGN.md discrepancy 32 |
| 9 | §9.2: `close_settings` falls back to the default page when the back stack is empty; the arrow's state there is not given | In Settings, the Graph and Trash the Back arrow is never greyed: with nothing before, it goes to the default page, and its tooltip says "Back to *Notes*" | Close is Back (principle 2): the exit row, Esc, ⌘W and the arrow must agree |
| 10 | §11: `design/mockup-nav.html`, `design/nav/`, and the moments added to `mockup-motion.html` | `design/mockup-navigation.html`, `design/navigation/`; the moments play in that file's "Try it" window, which has a Reduced switch | One file holds the history model and its motion |

Drawn as specified, but worth the owner's eye: on the phone the Graph's bar now says only where Back goes ("‹ Essays"), so nothing in the bar says "Graph" ([phone-graph.png](../../../design/navigation/phone-graph.png)). The canvas makes it plain, and a second label beside the first would read as a crumb.

---

## 12. Tests

### 12.1 Unit (`nav_history.rs`, pure, run native and wasm)

Keep the five existing tests and add:

1. Leaving a note records its position; Back restores that position, not the reading position, when the note appears twice in the stack with different positions.
2. Restoring does not push (mode is `GoingBack` or `GoingForward` during the step).
3. A move clears forward; Back then Forward round-trips position and caret.
4. Immediate repeat (same place and position) adds nothing; A, B, A keeps three entries (no Zed-style de-duplication).
5. Trashed entries are skipped but kept; after a restore, Back reaches them again.
6. Rename keeps entries valid (same id); the label reads the new title.
7. Settings: open pushes one entry; three page changes leave one entry; Back leaves Settings; Forward reopens the last page.
8. Graph: focus and camera are position, not moves; Back into the Graph restores them; a missing focus note opens the Graph unfocused.
9. A failed open (`SaveFailed`) changes neither stack.
10. Bound: 250 moves keep 100 back; forward is bounded too.
11. In-note jump threshold: a link to a block 3 blocks away and on screen is not a move; 12 blocks away is.
12. History menu jump of k steps equals k single steps.
13. Android back order (§6.3): one table-driven test over layer, keyboard, settings page, history, library, unhandled.
14. Web mapping: given the current `seq` and a `popstate` state, the direction and target are right, including a state older than the mirror's bound.
15. `Entry` size stays under 128 bytes (memory budget).

### 12.2 App and harness

- GPUI tests in `apps/delu-pad/tests`: click a wikilink, dispatch `GoBack`, assert the note, scroll anchor and caret; dispatch a `MouseButton::Navigate(Back)` mouse-down and assert the same; Esc in Settings, Graph and Trash returns to the prior entry.
- `design/chrome_tests.rs`: the top bar contains the arrows in every view except focus mode; the Settings view contains the exit row and no "esc back to writing".
- Harness script `perf-back.txt`: open a 10k-word note, follow a link, go back; time the step (§10).

### 12.3 Web, in the Orca browser

1. Follow a link, press the browser's Back: the first note at the same scroll.
2. Browser Forward, then reload: the same note; Back still works.
3. Open `…#/n/<unknown>`: the default page and the toast.
4. One press of ⌘[ (and of mouse button 4, and one trackpad swipe) is exactly one step.
5. Open Settings, change two pages, browser Back: the note you came from.
6. Phone width: open the sheet, press back (Android emulator Chrome): the sheet closes, the note stays.
7. The URL never contains a note title.

### 12.4 Android emulator

System back through each case of §6.3; from the library the app goes to the background.

---

## 13. Acceptance criteria

1. Following any internal link, then pressing Back (arrow, ⌘[, mouse button 4, three-finger swipe, browser Back, Android back) returns to the note you left, at the same scroll and with the caret where it was.
2. Back and Forward arrows are visible in the top bar on desktop and tablets in every view except focus mode, disabled when there is nowhere to go, with tooltips that name the destination and the shortcut.
3. The phone's top-left chevron goes back through history and names its destination.
4. Every move in §5.1 creates an entry; nothing in §5.3 does.
5. Settings has no exit at the top right. Its exit is the first row of the settings column (desktop, tablet landscape) or the top-left chevron (tablet portrait, phone), named after the destination. Esc, ⌘W and every Back leave it to the exact previous place.
6. The Graph and Trash leave the same way; Trash shows the library sidebar.
7. Deleted, trashed or purged notes are skipped silently; restored ones come back; renamed ones keep working.
8. History is per window, bounded at 100 entries each way, under 32 KB, never written to disk on native, and mirrored only in `sessionStorage` on the web.
9. On the web, the browser's Back and Forward work, a reload keeps the place, one input is one step, and URLs hold no titles.
10. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass; the idle probe and the open-note timing do not regress.

---

## 14. Owner decisions

The four questions this spec left open were answered by the owner on 4 Dec 2026. Each recommendation was accepted. All four are final.

| # | Question | Decision |
|---|---|---|
| Q1 | Do sidebar clicks count as moves? | **Yes.** A click on a note, a folder, Today, Inbox, Unfiled or Pinned in the sidebar is a move like any other (§3). Back never skips a place you saw |
| Q2 | What goes in the web URL? | **The hidden note id** (`#/n/<id>`), never the title or the path. The tab title is always "Delu Pad" (§8) |
| Q3 | What does the settings exit say? | **Where you will return**: the destination's name ("‹ Parking reform", "‹ Graph"), and "‹ Notes" when there is nothing before (§9.2) |
| Q4 | Should ⌘W close Settings, the Graph and Trash before it closes the window? | **Yes.** In Settings, the Graph or Trash, ⌘W closes the view and goes back; a second ⌘W closes the window. In a note it closes the window as now (§9) |

Why each was recommended, for the record:

- **Q1.** Every browser, Finder, Obsidian and Zed count sidebar clicks, it is how the app behaves today, and leaving them out makes Back skip places you saw.
- **Q2.** Readable paths would be nicer to look at, but browser history is often synced to a browser account, and note titles are private. Deep links still work.
- **Q3.** The destination's name is always true, even when you came from the Graph or Trash, and it matches the phone. A fixed "‹ Back to writing" keeps the old copy but is wrong when you did not come from a note.
- **Q4.** Zed, System Settings and Bear close settings with ⌘W because their settings are windows, and Obsidian users ask for it. The risk is someone expecting the window to close; a second ⌘W does that.

The four smaller calls this spec made stand, with the owner's agreement:

| Call | Where |
|---|---|
| The two-finger trackpad swipe waits for a GPUI patch | §6.2 |
| No Forward button on the phone; Forward is in the palette and on ⌘] | §6.1 |
| History is not kept across quits on native | §4 |
| Back and Forward have no slide or direction animation | §11.2 |
