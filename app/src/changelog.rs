//! Changelog: after an update, a quiet card at the foot of the sidebar lists
//! what this version changed, once. The notes are compiled in (no network);
//! a new library (first launch) never sees it.
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{div, linear_color_stop, linear_gradient, px, relative, AnyElement, ClickEvent, FontWeight, ScrollHandle, Window, App};

use crate::design::{Button, ButtonSize, Card};
use crate::theme::Theme;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 0.1.11's first note; a library moved this launch says it with its counts instead.
const REAL_FOLDERS: &str = "The library is now real folders named by title, matching the sidebar";

/// Each version's notes (English). Only the running version's are shown; a version without notes shows nothing.
const NOTES: &[(&str, &[&str])] = &[
    ("0.2.0", &[
        "The sidebar groups your top-level folders, each folder's page is where you start, and the header buttons are rearranged",
        "Databases are here: make one from the New menu, the / menu or a CSV file",
        "Focus Mode, Typewriter Mode and Paragraph Focus in the … menu",
        "View › Zoom In / Out scale the note's text only; Text size takes a custom size",
        "The quiet command-line tool and Settings › Agent Connector let AI agents work in your library",
        "Clearer dark mode, switched from the View menu",
        "New menus, buttons, scrollbars and icons",
        "Choose how many days the Trash keeps deleted pages",
        "Move pages and folders into another top-level folder; Favorites fold into Pinned",
        "Pasting keeps formatting on Windows and Linux; any shortcut can be cleared",
        "Import from SiYuan; child pages, Keep Window on Top, spaces between Chinese and English",
    ]),
    ("0.1.14", &[
        "Find and replace supports regular expressions",
        "Obsidian [[wikilinks]] open the note they point to",
        "Turkish interface; Arabic lays out right to left",
        "Choose the interface and document fonts in Settings",
        "LXGW WenKai and Zhuque Fangsong can be the document font, downloaded when you pick them; the board's handwriting font downloads the first time a board needs it",
        "Font lists are grouped by kind, searchable, preview on hover, and keep favorites and recent picks",
        "Settings › Documents clears out images and files no note uses",
        "New setting: Backspace returns to title (Settings › General)",
        "Search keeps up with large libraries; deleting many notes and emptying the Trash are faster",
        "Windows and Linux: Copy as Markdown is now Ctrl+Shift+M",
        "The … menu lists every item directly; Reading mode and Show references are switches",
        "Pinch to zoom boards on a trackpad; a sidebar hidden by a narrow window comes back when it widens",
        "Fix lag when switching documents, code block folds not saving, a crash in the board's background picker, and hard-to-read buttons in dark mode",
    ]),
    ("0.1.13", &[
        "Boards: add one to a note, or open .excalidraw files",
        "Version history: … › Version history shows earlier saves",
        "French and Arabic interfaces",
        "Copy as Markdown (⌘⇧C); copy a file's path from the sidebar",
        "Settings › Documents can switch to another library folder",
        "Pasted web images are saved into the library, so they never expire",
        "Less memory on picture-heavy pages, imports and deletes in the background, smoother sidebar",
    ]),
    ("0.1.12", &[
        "Drag files, or Files on this computer, into a sidebar folder or between rows",
        "The whole page is a drop target; importing into the sidebar asks first",
        "Home cards have squircle corners and a grey ring on hover",
        "The … menu on Home and folder pages opens the folder in your file manager",
        "Breadcrumbs start at My documents and fold in a narrow window",
        "The window keeps room for the note; the sidebar is solid in full screen",
        "Fix a hang when creating a document in a folder",
    ]),
    ("0.1.11", &[
        "The library is now real folders named by title, matching the sidebar",
        "A new first launch that can bring notes from Obsidian, Typora and more",
        "Open edits Markdown in place; Import copies into the library",
        "Japanese, Spanish, and Korean interfaces",
        "Set the web search site, link browser, window background, and interface size",
        "Documents reopen where you left off",
        "Markdown: display math and full-width punctuation; table columns fit their content",
        "Import Obsidian picture embeds and callouts",
        "The Open Last Document shortcut can be changed",
        "Faster launch: the document list is cached between launches",
        "Paste as written (Cmd+Shift+V / Ctrl+Shift+V)",
        "Pictures use less memory; images embedded in Markdown show",
        "Code blocks scroll sideways; drag-selecting scrolls at the edge",
        "Fix page jumps, the caret at wrapped lines, pasting screenshots, moving by word in text fields, and the PDF file extension",
        "Windows: no crash when the graphics device is lost",
        "Updates download only from the official site over HTTPS",
    ]),
    ("0.1.10", &[
        "Check, download, and restart to update the Linux AppImage in the app",
        "Choose Document, Markdown, or Folder from the New menu; quick creation can remember your last choice",
        "Drag the horizontal scrollbar to navigate wide tables",
        "Align Markdown table columns and preserve alignment when saving",
        "Long input fields scroll with the caret, including link fields",
        "Align folder buttons and improve naming newly created folders",
    ]),
    ("0.1.9", &[
        "macOS: fix Cmd+Q not quitting, while keeping save checks before exit",
        "Windows: fix unresponsive close, maximize, and minimize buttons",
        "Keep text selection visible over highlight colors",
    ]),
    ("0.1.8", &[
        "Edit local Markdown files in place, keep imported files as .md, and import folders or drag files in",
        "Choose a supported system language on first launch and keep your manual language choice",
        "Organize notes in nested folders: create, rename, drag to move, and undo file operations",
        "Reduce memory used by images, document previews, and rendering caches",
        "Keep the page in place after resizing table columns",
        "Windows: remove the duplicate Home button in the sidebar",
    ]),
    ("0.1.7", &[
        "Check every window before quitting; reload or save a copy when saving fails",
        "Preserve unsaved work as recovery copies when quitting and restore it on next launch",
        "Markdown exports include inline attachment links and files",
        "Safer local-file exports and more reliable handling of write failures",
        "Windows: fix extra deletion and newlines when using the Weasel input method",
    ]),
    ("0.1.6", &[
        "Keep typing after clicking blank space or returning to a window; faster library refresh",
        "Wide tables use the page margins and stay still during vertical scrolling",
        "Save regularly during continuous typing and hide block handles while writing",
        "macOS: the default global quick-note shortcut is now Option+Space",
        "Windows: paste screenshots and image files, export PDF and print, and delete words correctly",
    ]),
    ("0.1.5", &[
        "The app is now called Quiet.md",
        "Manage several documents at once from Home: duplicate, move, delete",
        "Empty the Trash in one step",
        "Arrow keys move through the insert menu's icons",
        "Deleting every document no longer creates an empty one",
        "Windows: shortcuts read Ctrl / Alt, and a failed launch explains itself and leaves a log",
    ]),
];

static PENDING: AtomicBool = AtomicBool::new(false);
/// The library just moved to real folders: (documents, folders), until the card is closed.
static MIGRATED: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

/// The library was moved to real folders this launch: say so on the card.
pub fn migrated(r: &crate::store::MigrationReport) { *MIGRATED.lock().unwrap() = Some((r.docs, r.folders)); }

fn notes() -> Option<&'static [&'static str]> { NOTES.iter().find(|(v, _)| *v == VERSION).map(|(_, n)| *n) }

/// At launch, once preferences and themes are loaded: a library that existed
/// before this launch and was last opened by an older version gets the card.
/// Records this version either way, so it shows only once.
pub fn startup(existed: bool) {
    let mut p = crate::settings::prefs();
    if p.seen_version == VERSION { return }
    let upgraded = existed && (p.seen_version.is_empty() || crate::update::newer(VERSION, &p.seen_version));
    PENDING.store(upgraded && notes().is_some(), Ordering::Relaxed);
    p.seen_version = VERSION.into();
    if let Err(e) = crate::settings::save(&p) { log::warn!("changelog: {e:#}"); }
}

/// The card, while it has not been closed: this version's notes, and the
/// move to real folders when it happened this launch.
pub fn card(on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Option<AnyElement> {
    // the site's live demo is not an update anyone installed
    if cfg!(target_family = "wasm") { return None }
    let notes = notes().filter(|_| PENDING.load(Ordering::Relaxed));
    let moved = *MIGRATED.lock().unwrap();
    if notes.is_none() && moved.is_none() { return None }
    let title: String = if notes.is_some() { format!("Updated to {VERSION}") } else { "Your library now uses real folders".into() };
    // the notes are the card's body: in the dark `muted-foreground` (#a3a3a3, about 6:1 on the card)
    // rather than the caption grey, which sank to 3.7:1 there
    let body = if crate::theme::dark() { crate::design::color::muted_foreground() } else { Theme::text_caption() };
    let line = |text: String| div().w_full().min_w_0().flex().gap(px(6.)).text_size(px(12.)).line_height(px(18.)).text_color(body)
        .child(div().flex_none().child("·")).child(div().flex_1().min_w_0().child(text));
    // Padding, not margin: the scroll area's extent leaves a child's margin
    // out, so scrolled to the end the last line lost its bottom 6pt.
    let mut list = div().pt(px(6.)).w_full().min_w_0().flex().flex_col().gap(px(4.));
    if let Some((docs, folders)) = moved {
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let place = if cfg!(target_os = "macos") { "Finder" } else if cfg!(target_os = "windows") { "File Explorer" } else { "your file manager" };
        let text = format!("The library now uses real folders: {place} shows what the sidebar shows, files named by title ({docs} document{}, {folders} folder{})", s(docs), s(folders));
        list = list.child(line(text));
    }
    for &note in notes.unwrap_or_default() {
        if moved.is_some() && note == REAL_FOLDERS { continue }
        list = list.child(line(note.into()));
    }
    // The list's scroll position, kept between frames: the fade below shows while more is under it.
    thread_local! { static SCROLL: ScrollHandle = ScrollHandle::new(); }
    let scroll = SCROLL.with(|h| h.clone());
    let more = scroll.max_offset().y > px(0.5) && scroll.offset().y > -scroll.max_offset().y + px(0.5);
    let face = crate::design::color::card();
    // A card; at most half the sidebar, a longer list scrolls inside it.
    Some(Card::new("changelog").flex_none().max_h(relative(0.5)).min_w_0().overflow_hidden().mx(px(crate::sidebar::SB_X - 4.)).mb(px(2.)).pl(px(12.)).pr(px(6.)).pt(px(8.)).pb(px(10.))
        .child(div().flex_none().w_full().min_w_0().flex().items_center().justify_between()
            .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(Button::ghost("changelog-close").icon("x").sized(ButtonSize::Xs)
                .on_click(move |e, w, cx| { PENDING.store(false, Ordering::Relaxed); *MIGRATED.lock().unwrap() = None; on_close(e, w, cx); })))
        .child(div().relative().flex_1().min_h_0().flex().flex_col()
            .child(crate::design::scroll::make_room(div().id("changelog-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll), "changelog-list", 0.).child(list).child(crate::design::scroll::bar("changelog-list", &scroll, 0.)))
            // A line cut by the card's bottom edge fades out instead; gone once the list is at its end.
            .when(more, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(24.))
                .bg(linear_gradient(180., linear_color_stop(face.opacity(0.), 0.), linear_color_stop(face, 1.))))))
        .into_any_element())
}
