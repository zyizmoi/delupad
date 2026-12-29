//! 设置: preferences (`preferences.json` in `Store::settings_dir()`, this computer's app settings
//! folder; the document theme, font and size go with the top-level folder's own look) and the
//! settings view — a category list in the sidebar, one page per category,
//! each page a column of grouped rows. Only what a
//! user really needs to change lives here.
#![allow(unsafe_code, reason = "AppKit calls through Objective-C messages")]

use crate::design::{
    Button, ButtonSize, Field, FieldSize, MenuItem, MenuLabel, Popover, Segment, Segmented,
    Separator, Switch, menu,
};
use crate::input::{TextField, TextFieldEvent};
use crate::window_frame::RoundWindow as _;
use crate::{
    app::{View, Workspace},
    theme::{self, Theme},
    themes, ui,
};
use delu_doc::vfs::PathExt as _;
use gpui::{prelude::FluentBuilder, *};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

// ---- preferences

#[cfg(not(test))]
static FEISHU: AtomicBool = AtomicBool::new(false);
#[cfg(not(test))]
static TYPEWRITER: AtomicBool = AtomicBool::new(false);
#[cfg(not(test))]
static PARAGRAPH_FOCUS: AtomicBool = AtomicBool::new(false);
static PREFS: RwLock<Option<Preferences>> = RwLock::new(None);

#[cfg(test)]
thread_local! {
    // The look flags `apply` writes, per test thread: a test beside this one
    // cannot change the base or the typewriter between two reads.
    static TEST_FEISHU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TEST_TYPEWRITER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The active document theme draws blocks the 飞书 way (else Craft's).
pub fn feishu() -> bool {
    #[cfg(test)]
    {
        crate::themes::test_base().unwrap_or_else(|| TEST_FEISHU.with(|f| f.get()))
    }
    #[cfg(not(test))]
    {
        FEISHU.load(Ordering::Relaxed)
    }
}
pub(crate) fn set_base(feishu: bool) {
    #[cfg(test)]
    {
        TEST_FEISHU.with(|f| f.set(feishu));
    }
    #[cfg(not(test))]
    {
        FEISHU.store(feishu, Ordering::Relaxed);
    }
}
/// 打字机模式 is on (typewriter.rs).
pub fn typewriter() -> bool {
    #[cfg(test)]
    {
        TEST_TYPEWRITER.with(|f| f.get())
    }
    #[cfg(not(test))]
    {
        TYPEWRITER.load(Ordering::Relaxed)
    }
}

pub(crate) fn set_typewriter(on: bool) {
    #[cfg(test)]
    {
        TEST_TYPEWRITER.with(|f| f.set(on));
    }
    #[cfg(not(test))]
    {
        TYPEWRITER.store(on, Ordering::Relaxed);
    }
}
/// 段落聚焦 is on (typewriter.rs).
pub fn paragraph_focus() -> bool {
    #[cfg(test)]
    {
        // A test reads its own snapshot, as `prefs` does. The process-wide atomic is shared by
        // tests running beside each other, and `apply` in another test's `fresh`/`load` reset it
        // between a switch's click and the assertion that followed (the pre-merge gate's
        // `bar_controls_answer_where_they_paint_after_a_move` flake).
        prefs().paragraph_focus
    }
    #[cfg(not(test))]
    {
        PARAGRAPH_FOCUS.load(Ordering::Relaxed)
    }
}
/// Titles travel is on (empty is the default; "off" turns it off). The Motion level
/// gates it separately (Playful only, in `title_travel::eligible`).
pub fn title_travel_on() -> bool {
    prefs().title_travel != "off"
}
/// Whether the interface language is Chinese. English is the default and the fallback;
/// `apply` sets this from the system locale (there is no language picker).
static ZH_LOCALE: std::sync::RwLock<bool> = std::sync::RwLock::new(false);

/// Whether the interface language is Chinese (see `ZH_LOCALE`).
pub fn locale_zh() -> bool {
    *ZH_LOCALE.read().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "android")]
use android_languages as gather_languages;
#[cfg(not(any(
    target_os = "macos",
    target_os = "android",
    target_os = "windows",
    target_family = "wasm"
)))]
use env_languages as gather_languages;
/// The user's preferred languages, in order, as language tags (`zh-Hans-CN`, `en-SG`):
/// the platform's own list, most preferred first.
#[cfg(target_os = "macos")]
use macos_languages as gather_languages;
#[cfg(target_family = "wasm")]
use web_languages as gather_languages;
#[cfg(target_os = "windows")]
use windows_languages as gather_languages;

fn preferred_languages() -> Vec<String> {
    gather_languages()
}

/// The first preferred language Delupad supports (English or Chinese) decides: walk the
/// list in order and take the first supported one, as `Bundle.preferredLocalizations`
/// does on Apple platforms (Apple Developer Documentation: it returns the user's
/// preferred localizations that the app supports, most preferred first). So `en-SG`
/// then `zh-Hans` is English. Tags compare by primary subtag, case aside, ignoring any
/// encoding or modifier (`zh_CN.UTF-8` is `zh`). No supported language: English.
fn pick_zh(languages: &[String]) -> bool {
    for lang in languages {
        let tag = lang.trim().to_lowercase();
        let primary = tag.split(['-', '_', '.', '@']).next().unwrap_or_default();
        match primary {
            "zh" => return true,
            "en" => return false,
            _ => {}
        }
    }
    false
}

/// The language read once at startup (see `pick_zh`); `apply` re-reads only this cache,
/// so the platform is never asked again.
static SYSTEM_ZH: std::sync::LazyLock<bool> = std::sync::LazyLock::new(detect_zh);

#[cfg(test)]
static GATHER_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn detect_zh() -> bool {
    #[cfg(test)]
    GATHER_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    pick_zh(&preferred_languages())
}

/// Whether the system locale is Chinese, by the first supported preferred language.
/// Read once (see `SYSTEM_ZH`); every `apply` reuses it.
fn system_zh() -> bool {
    *SYSTEM_ZH
}

/// Linux and other POSIX: `LANGUAGE` is the user's ordered preference list; without it
/// the effective locale (`LC_ALL`, else `LC_MESSAGES`, else `LANG`) is the one entry.
#[cfg(not(any(
    target_os = "macos",
    target_os = "android",
    target_os = "windows",
    target_family = "wasm"
)))]
fn env_languages() -> Vec<String> {
    if let Ok(v) = std::env::var("LANGUAGE")
        && !v.trim().is_empty()
    {
        return v.split(':').map(|s| s.trim().to_string()).collect();
    }
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var)
            && !v.trim().is_empty()
        {
            return vec![v];
        }
    }
    vec![]
}

/// macOS: `NSLocale.preferredLanguages`, the user's preferred languages in order (the
/// list `Bundle.preferredLocalizations` matches against the app's localizations).
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "NSLocale.preferredLanguages through Objective-C messages"
)]
fn macos_languages() -> Vec<String> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    // SAFETY: Foundation messages read inside `pooled`'s autorelease pool; every pointer
    // is checked for null before use and the strings are copied out before it drains.
    crate::macos_access::pooled(|| unsafe {
        let list: *mut Object = msg_send![class!(NSLocale), preferredLanguages];
        if list.is_null() {
            return vec![];
        }
        let count: usize = msg_send![list, count];
        (0..count)
            .filter_map(|i| {
                let item: *mut Object = msg_send![list, objectAtIndex: i];
                if item.is_null() {
                    return None;
                }
                let p: *const std::os::raw::c_char = msg_send![item, UTF8String];
                (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
            })
            .collect()
    })
}

/// Web: `navigator.languages`, the user's preferred languages in order.
#[cfg(target_family = "wasm")]
fn web_languages() -> Vec<String> {
    let Some(win) = web_sys::window() else {
        return vec![];
    };
    let arr = js_sys::Array::from(&win.navigator().languages());
    (0..arr.length())
        .filter_map(|i| arr.get(i).as_string())
        .collect()
}

/// Android: `LocaleList.getDefault()`, the system's ordered locale list, read over JNI
/// with the same gather-everything-then-fall-back shape as the battery state.
#[cfg(target_os = "android")]
fn android_languages() -> Vec<String> {
    use anyhow::Context as _;
    use gpui_platform_android::{android_app, java_string_to_rust, with_activity};
    use jni::{jni_sig, jni_str, objects::JValue};
    let Some(app) = android_app() else {
        return vec![];
    };
    let read = with_activity(&app, |env, _activity| -> anyhow::Result<Vec<String>> {
        let cls = env
            .find_class(jni_str!("java/util/LocaleList"))
            .context("LocaleList class")?;
        let list = env
            .call_static_method(
                &cls,
                jni_str!("getDefault"),
                jni_sig!(() -> "java.util.LocaleList"),
                &[],
            )
            .context("LocaleList.getDefault")?
            .l()
            .context("locale list is not an object")?;
        let size = env
            .call_method(&list, jni_str!("size"), jni_sig!(() -> i32), &[])?
            .i()
            .context("locale list size is not an int")?;
        let mut out = vec![];
        for i in 0..size.min(16) {
            let loc = env
                .call_method(
                    &list,
                    jni_str!("get"),
                    jni_sig!((arg: i32) -> "java.util.Locale"),
                    &[JValue::Int(i)],
                )?
                .l()
                .context("locale is not an object")?;
            let tag_obj = env
                .call_method(
                    &loc,
                    jni_str!("toLanguageTag"),
                    jni_sig!(() -> "java.lang.String"),
                    &[],
                )?
                .l()
                .context("language tag is not an object")?;
            out.push(java_string_to_rust(env, tag_obj).context("language tag decode")?);
        }
        Ok(out)
    });
    read.unwrap_or_default()
}

/// Windows: `GetUserPreferredUILanguages`, the user's UI languages in order.
#[cfg(target_os = "windows")]
#[allow(
    unsafe_code,
    reason = "GetUserPreferredUILanguages through the windows crate"
)]
fn windows_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut size: u32 = 0;
    let mut count: u32 = 0;
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size) }
        .is_err()
        || size == 0
    {
        return vec![];
    }
    let mut buf = vec![0u16; size as usize];
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut size,
        )
    }
    .is_err()
    {
        return vec![];
    }
    buf.split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// A UI string in the interface's language: the Chinese original, or its English
/// translation. English is the default and the fallback when a translation is missing;
/// new strings need English only and may pass it as both arguments.
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if locale_zh() { zh } else { en }
}

#[cfg(test)]
mod locale_tests {
    use super::{GATHER_CALLS, pick_zh, system_zh};

    fn pick(tags: &[&str]) -> bool {
        pick_zh(&tags.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn first_supported_preferred_language_wins() {
        assert!(!pick(&["en-SG", "zh-Hans"]));
        assert!(pick(&["zh-Hans", "en"]));
        assert!(pick(&["fr", "zh"]));
        assert!(!pick(&["fr"]));
        assert!(!pick(&[]));
        assert!(pick(&["ZH_cn.UTF-8"]));
        assert!(!pick(&["fr-FR", "de-DE", "en-US"]));
    }

    #[test]
    fn the_system_language_is_gathered_once() {
        let before = GATHER_CALLS.load(std::sync::atomic::Ordering::Relaxed);
        let _ = system_zh();
        let _ = system_zh();
        let after = GATHER_CALLS.load(std::sync::atomic::Ordering::Relaxed);
        assert!(
            after - before <= 1,
            "preferred languages gathered {delta} times across two reads",
            delta = after - before
        );
        assert_eq!(system_zh(), system_zh());
    }
}

/// Browsers 打开链接 can offer, by the name `open -a` takes. Only the ones
/// this Mac actually has are listed; anything else is the system default.
const BROWSERS: [&str; 8] = [
    "Safari",
    "Google Chrome",
    "Microsoft Edge",
    "Firefox",
    "Arc",
    "Brave Browser",
    "Vivaldi",
    "Opera",
];

/// At most this many besides 系统默认, so the row stays one line.
const BROWSERS_SHOWN: usize = 3;

/// The browsers installed here, in [`BROWSERS`] order (empty off macOS).
pub fn browsers() -> Vec<&'static str> {
    if !cfg!(target_os = "macos") {
        return vec![];
    }
    let user = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    BROWSERS
        .into_iter()
        .filter(|name| {
            let app = format!("{name}.app");
            Path::new("/Applications").join(&app).fs_exists()
                || user.as_ref().is_some_and(|u| u.join(&app).fs_exists())
        })
        .take(BROWSERS_SHOWN)
        .collect()
}

/// The browser a 打开链接 segment stands for (`0`: the system default, "").
pub fn browser_at(i: usize) -> String {
    i.checked_sub(1)
        .and_then(|i| browsers().get(i).copied())
        .unwrap_or_default()
        .to_string()
}
/// The preferences schema this build writes. Bump it when an existing default changes, and add
/// the matching step to [`migrate_prefs`]; a new key needs no bump (a missing key takes the
/// current default). Every save writes the value.
const PREFS_SCHEMA: u16 = 1;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// The schema this file was written with; 0 in files from before schemas. The field-level
    /// `#[serde(default)]` is deliberate: the struct's own `#[serde(default)]` would fill a
    /// missing key from `Default` (the current schema), and an old file would never migrate.
    #[serde(default)]
    pub prefs_schema: u16,
    /// Document theme id (themes.rs); empty in files from before themes, see `feishu`.
    pub theme: String,
    /// The old two-way switch, still written so older builds keep the base style.
    pub feishu: bool,
    /// Fetch `http(s)` images referenced by documents. Off by default: the one place a note's own
    /// content can make the app call a host (docs/architecture/network.md).
    pub remote_images: bool,
    /// Check for updates automatically (update.rs, feature `updater`): off by default, and
    /// the field is inert in builds without the feature (no row, no check). A new key: no
    /// schema bump.
    #[serde(default)]
    pub check_for_updates: bool,
    /// The last automatic or manual update check (Unix seconds; 0 never). Cadence only.
    #[serde(default)]
    pub last_update_check: u64,
    /// The version the user skipped in the update offer; empty when none.
    #[serde(default)]
    pub skipped_update_version: String,
    /// Older builds' 快速新建笔记 switch. Read once: off clears that shortcut's key instead
    /// (`shortcuts::init`), and it is written back on; a cleared key is off now.
    pub quick_hotkey: bool,
    /// Light or dark look: "light", "dark", or empty to follow the system.
    pub appearance: String,
    /// The last version that opened this library (changelog.rs).
    pub seen_version: String,
    /// Getting started was finished or skipped on this device (getting_started.rs). Per device
    /// and local only.
    #[serde(default)]
    pub getting_started_seen: bool,
    /// Where the first-run tour was left (its screen index), so quitting
    /// half-way resumes there instead of at the first screen (PO-FINDINGS
    /// 89). A new key: no schema bump.
    #[serde(default)]
    pub getting_started_step: u8,
    /// Bitmask of tour screens passed or skipped (bit i = screen i), so
    /// once every screen was passed or skipped the tour never offers
    /// itself again even if it was never finished. A new key: no bump.
    #[serde(default)]
    pub getting_started_passed: u32,
    /// Motion (design/motion.md): "off" is Off, "low" is Gentle, and empty (the default) or the
    /// older "high" are Playful. The OS reduced-motion setting overrides all three with Off.
    pub motion: String,
    /// Paper mode: "off" or "on"; empty (the default) is Auto,
    /// which holds still while the device saves power or runs hot. A new key: no schema bump.
    #[serde(default)]
    pub paper: String,
    /// The dark style (paper-mode spec section 9): "black" turns the page surfaces pure
    /// black; empty (the default) is today's warm dark. A new key: no schema bump.
    #[serde(default)]
    pub dark_style: String,
    /// Title travels: empty (the default) is on, "off" is off.
    /// A new key needs no schema bump: a missing key takes this default. Playful only
    /// either way (the Motion level gates it in `title_travel::eligible`).
    #[serde(default)]
    pub title_travel: String,
    /// 网页搜索 engine: "baidu", "bing", "duckduckgo"; empty is Google.
    pub search_engine: String,
    /// 启动时打开: true shows the default folder's page; false returns to the
    /// document read last (#234). Named `start_home` in older files.
    #[serde(alias = "start_home")]
    pub start_folder: bool,
    /// 打开链接: the browser a link opens in ("Safari", "Microsoft Edge"…),
    /// empty for the system default.
    pub browser: String,
    /// 外观 › 文档大纲 off: no heading outline (nor its button) beside the page. Shown by
    /// default (every UI idea ships on); only a stored `true` turns it off.
    #[serde(default)]
    pub hide_outline: bool,
    /// The sidebar hidden by hand (⌘\\ or its button): new main windows open with it hidden (#510).
    #[serde(default)]
    pub sidebar_closed: bool,
    /// 外观 › 界面字号: "small" or "large"; empty is the 13pt standard.
    pub ui_font: String,
    /// 外观 › 界面字体: the family the sidebar, menus and settings are drawn in
    /// (a system family name); empty is the platform's own sans.
    pub ui_family: String,
    /// 外观 › 文档字体: the family the note's body text and headings are drawn
    /// in (a system family name); empty follows the document theme.
    pub doc_family: String,
    /// 外观 › 正文字号: "small", "large" or "xlarge"; empty follows the
    /// document theme. Headings, tables and code keep the theme's ratio (themes::doc_len).
    #[serde(default)]
    pub doc_size: String,
    /// When 稍后 put off moving the library to real folders (Unix seconds; 0 never).
    pub migrate_later: u64,
    /// The sidebar's open folders, by path in the library, for the last few libraries (most recent
    /// first): a reload opens them again, and a move or rename keeps them (the list is written from the
    /// folders as they are now).
    #[serde(default)]
    pub open_folders: Vec<(String, Vec<String>)>,
    /// The main folders folded shut in the sidebar, by key: one is open until its arrow folds it.
    #[serde(default)]
    pub folded_tops: Vec<String>,
    /// The library last in front on this device, by key: the start shows it again
    /// ([`restore_front`]). Empty until one has been chosen or opened.
    #[serde(default)]
    pub front_library: String,
    /// 查找 › `.*`: the find box takes regular expressions.
    pub find_regex: bool,
    /// 退格键回到标题: Backspace at the start of the body merges the first
    /// paragraph into the title (the default); off keeps the caret in the body.
    pub backspace_to_title: bool,
    /// 外观's font lists: 收藏 (both lists share it) and the last families
    /// picked for each, newest first.
    #[serde(default)]
    pub font_favorites: Vec<String>,
    #[serde(default)]
    pub recent_doc_fonts: Vec<String>,
    #[serde(default)]
    pub recent_ui_fonts: Vec<String>,
    /// 文档库 › 快速笔记保存到: the folder key quick notes go to; empty,
    /// or a top-level folder that is gone, is the first open top-level folder (2.8).
    #[serde(default, alias = "quick_note_root")]
    pub quick_note_folder: String,
    /// 文档库 › 快速笔记 › 子文件夹: folders inside that one, `/`-separated, made when missing; empty: its top.
    #[serde(default)]
    pub quick_note_path: String,
    /// 快速笔记 › 名称格式: the title a new quick note gets (`time::expand_date`); empty: untitled.
    #[serde(default)]
    pub quick_note_name: String,
    /// 快速笔记 › 关闭时删除空白笔记: a quick note closed as it was made goes to the 回收站.
    #[serde(default)]
    pub quick_note_drop_empty: bool,
    /// Developer mode (perf-hud builds only): the Perf HUD and the Developer page's later tools.
    /// Off by default; the field is absent from every other build.
    #[cfg(feature = "perf-hud")]
    #[serde(default)]
    pub developer_mode: bool,
    /// The Perf HUD's top-left corner in window coordinates (dev preference, not note data);
    /// `None` is its default corner, bottom-left above the status bar.
    #[cfg(feature = "perf-hud")]
    #[serde(default)]
    pub perf_hud_pos: Option<(f32, f32)>,
    /// 打字机模式 (typewriter.rs): the caret's line stays in the middle of the page. On by
    /// default.
    pub typewriter: bool,
    /// 段落聚焦, the W3 paragraph fog (typewriter.rs): the paragraph being written stays clear,
    /// the others fade. On by default; Motion Off and reduced motion still show no fog.
    pub paragraph_focus: bool,
    /// Vim 编辑模式 (src/editor/vim.rs, from #286): the editor takes Vim's keys. Off by default.
    pub vim: bool,
    /// 代码编辑器快捷键: VS Code / Zed style editing keys
    /// (line commands now, occurrences and multi-cursor next). Off by default.
    pub code_keys: bool,
    /// Vim 编辑模式 › 自动切换输入法: outside Insert the system input method steps aside
    /// (macOS, Windows). On by default (the struct's `serde(default)`).
    pub vim_ime: bool,
    /// Delu settings that are not secret (delu_settings.rs).
    #[serde(default)]
    pub reader: crate::delu_settings::ReaderPrefs,
    /// The pair of facts the list's last line was hidden in with ×, until either changes. No counters, no note names.
    #[serde(default)]
    pub agree_hint: Option<delu_graph::LinePair>,
    /// What the idea graph saves (delu_graph/prefs.rs).
    #[serde(default)]
    pub graph: crate::delu_graph::prefs::GraphPrefs,
    /// Voice capture settings (voice/prefs.rs).
    #[serde(default)]
    pub voice: crate::voice::prefs::VoicePrefs,
}

/// A week between asks to move the library to real folders.
const MIGRATE_ASK_EVERY: u64 = 7 * 24 * 3600;
fn unix_now() -> u64 {
    crate::clock::unix_ms() / 1000
}

/// 稍后 on the move to real folders: remember when.
pub fn migrate_later() {
    let mut p = prefs();
    p.migrate_later = unix_now();
    let _ = save(&p);
}

/// Whether to ask about the move now: never put off, or a week since.
pub fn migrate_ask_due() -> bool {
    unix_now().saturating_sub(prefs().migrate_later) >= MIGRATE_ASK_EVERY
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            prefs_schema: PREFS_SCHEMA,
            open_folders: Vec::new(),
            folded_tops: Vec::new(),
            front_library: String::new(),
            theme: String::new(),
            feishu: true,
            remote_images: false,
            check_for_updates: false,
            last_update_check: 0,
            skipped_update_version: String::new(),
            quick_hotkey: true,
            appearance: String::new(),
            seen_version: String::new(),
            getting_started_seen: false,
            getting_started_step: 0,
            getting_started_passed: 0,
            motion: String::new(),
            paper: String::new(),
            dark_style: String::new(),
            title_travel: String::new(),
            search_engine: String::new(),
            start_folder: false,
            browser: String::new(),
            hide_outline: false,
            sidebar_closed: false,
            ui_font: String::new(),
            ui_family: String::new(),
            doc_family: String::new(),
            doc_size: String::new(),
            migrate_later: 0,
            find_regex: false,
            // Off: joining the first paragraph into the title renames the file, too much for one key.
            backspace_to_title: false,
            font_favorites: vec![],
            recent_doc_fonts: vec![],
            recent_ui_fonts: vec![],
            quick_note_folder: String::new(),
            quick_note_path: String::new(),
            quick_note_name: String::new(),
            quick_note_drop_empty: false,
            #[cfg(feature = "perf-hud")]
            developer_mode: false,
            #[cfg(feature = "perf-hud")]
            perf_hud_pos: None,
            typewriter: true,
            paragraph_focus: true,
            vim: false,
            vim_ime: true,
            code_keys: false,
            reader: Default::default(),
            agree_hint: None,
            graph: Default::default(),
            voice: Default::default(),
        }
    }
}

/// Brings `p` up to [`PREFS_SCHEMA`]. A stored value equal to the old default at its schema was
/// written out by an older save and takes the new default; any other value is a choice and stays.
/// Returns true when the file was below the current schema, so the caller writes it back and
/// stamps the schema even when no value moved.
fn migrate_prefs(p: &mut Preferences) -> bool {
    let from = p.prefs_schema;
    if from >= PREFS_SCHEMA {
        // A file from a newer build keeps its schema: a downgrade must not lower it.
        return false;
    }
    // Schema 0 -> 1 (6 Dec 2026): the owner's GPU UI defaults. Each comparison is the rule, not a
    // simplification: a value differing from the old default was chosen and is kept.
    if from < 1 {
        if p.hide_outline {
            p.hide_outline = false;
        }
        if !p.paragraph_focus {
            p.paragraph_focus = true;
        }
        if !p.typewriter {
            p.typewriter = true;
        }
    }
    p.prefs_schema = PREFS_SCHEMA;
    true
}

impl Preferences {
    pub fn theme_id(&self) -> String {
        if !self.theme.is_empty() {
            self.theme.clone()
        } else if self.feishu {
            "feishu".into()
        } else {
            "craft".into()
        }
    }
}

fn path() -> std::path::PathBuf {
    crate::store::Store::settings_dir().join("preferences.json")
}

/// The "off" a person chose for the two switches that came with the Delu AI page. An older
/// build drops keys it doesn't know when it saves preferences.json, which would switch them
/// back on, so they are kept here too, in a file it never writes.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct AiOffs {
    questions: bool,
    disagreements: bool,
}

fn ai_offs_path() -> std::path::PathBuf {
    crate::store::Store::settings_dir().join("delu-ai-offs.json")
}

/// Puts the kept offs back over what preferences.json says. It only ever switches off.
fn keep_ai_offs(p: &mut Preferences) {
    if let Some(offs) = read_json_or_set_aside::<AiOffs>(&ai_offs_path()) {
        p.reader.questions_enabled &= !offs.questions;
        p.reader.tensions_row &= !offs.disagreements;
    }
}

/// Records them, once there is anything to record.
fn write_ai_offs(p: &Preferences) -> anyhow::Result<()> {
    let offs = AiOffs {
        questions: !p.reader.questions_enabled,
        disagreements: !p.reader.tensions_row,
    };
    let path = ai_offs_path();
    if offs != AiOffs::default() || delu_doc::vfs::read(&path).is_ok() {
        delu_doc::vfs::write_private(path, serde_json::to_vec(&offs)?)?;
    }
    Ok(())
}

/// Reads a JSON settings file. A missing file is `None`. A file that cannot be read or parsed is
/// logged, and one that does not parse is moved aside to `<name>.bad` (replacing an older one),
/// so the defaults used in its place never overwrite it on the next save (A06-02).
pub(crate) fn read_json_or_set_aside<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    let bytes = match delu_doc::vfs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::warn!("settings: reading {}: {e}", p.display());
            return None;
        }
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(v) => Some(v),
        Err(e) => {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bad = p.with_file_name(format!("{name}.bad"));
            match delu_doc::vfs::rename(p, &bad) {
                Ok(()) => log::warn!(
                    "settings: {} does not parse ({e}); kept as {} and using defaults",
                    p.display(),
                    bad.display()
                ),
                Err(r) => log::warn!(
                    "settings: {} does not parse ({e}); could not set it aside: {r}",
                    p.display()
                ),
            }
            None
        }
    }
}

/// The preferences: this computer's (应用级), the document theme, font and
/// 正文字号 the top-level folder in front's own (W21: they go with its folder).
pub fn load() {
    let mut p = read_json_or_set_aside::<Preferences>(&path()).unwrap_or_default();
    // Before anything below writes the file back.
    keep_ai_offs(&mut p);
    // A preferences file from before the tour existed (a stamped seen_version
    // but no getting_started_seen key) counts as seen, so an update never
    // re-offers the first run. A current file always carries the key (false
    // included: quit mid-tour re-offers), and a fresh install has no file.
    let tour_stamped = !p.getting_started_seen
        && !p.seen_version.is_empty()
        && delu_doc::vfs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .is_some_and(|o| !o.contains_key("getting_started_seen"));
    if tour_stamped {
        p.getting_started_seen = true;
    }
    if let Some(root) = look_dir() {
        let look = crate::store::Store::look_at(&root);
        let d = Preferences::default();
        p.theme = look.theme.unwrap_or(d.theme);
        p.feishu = look.feishu.unwrap_or(d.feishu);
        p.doc_family = look.doc_family.unwrap_or(d.doc_family);
        p.doc_size = look.doc_size.unwrap_or(d.doc_size);
    }
    // The saved-key record against the store this run keeps (one owner: `key_state`): what the
    // last launch left is dropped for a store that keeps nothing across launches, on the first
    // load of a launch only (a later one, for another window or top-level folder, must not drop
    // what this session saved). The rest of the record is normalised on every load, because every
    // load reads the file again.
    let record_dropped = first_load_of_launch()
        && crate::key_state::at_launch(&mut p.reader, crate::key_state::session_only_at_load());
    crate::key_state::at_load(&mut p.reader);
    // The consent migration (ux-simplify slice 13) runs first, in the same save: any
    // per-provider answer in the file becomes the once-ever answer and the legacy list
    // never reaches disk again.
    let consent_migrated = p.reader.migrate_consent();
    // The OpenCode split (14 Dec 2026): a saved single-OpenCode choice from an
    // alpha build moves to the Go row when the build supplies its Go key and
    // the library saved no key of its own on Zen. A no-op in shipped builds.
    let opencode_migrated = crate::delu_settings::migrate_alpha_opencode(&mut p.reader);
    // The old Ollama / LM Studio rows fold into the one "On this computer" row.
    let local_migrated = p.reader.migrate_local_server();
    // Beta.3: one remembered model per provider. A file from beta.2 or today
    // holds a single saved model; it moves to the provider in use.
    let picks_migrated = p.reader.migrate_model_picks();
    // A file from before the schemas gets its written-out defaults moved, and is stamped at once.
    // This runs before the page-only web state below (the dev proxy pick belongs to this page,
    // not to the saved file). A failed write re-runs next launch, which is harmless.
    if (migrate_prefs(&mut p)
        || consent_migrated
        || opencode_migrated
        || local_migrated
        || picks_migrated
        || tour_stamped
        || record_dropped)
        && let Err(e) = write_prefs(&p)
    {
        log::warn!("settings: migrating preferences: {e:#}");
    }
    // The consent answer is the once-ever library answer (never shown again after "Turn on Delu" is confirmed), so a persisted answer survives a web
    // page reload like any other preference. Only the web key itself is session-only; forgetting
    // consent stays the explicit Forget/remove-key paths (beta.2 QA 8).
    #[cfg(all(target_family = "wasm", feature = "dev-proxy"))]
    crate::delu_settings::preselect_dev_proxy(&mut p.reader);
    // Item 39: on the web each library carries its own preferences file, but the
    // look belongs to the app: the browser-stored app look wins over this
    // library's copy (see `app_look`).
    #[cfg(target_family = "wasm")]
    {
        let stored = app_look_stored();
        let (appearance, dark_style) =
            app_look(stored.as_ref().map(|(a, d)| (a.as_str(), d.as_str())), &p);
        p.appearance = appearance;
        p.dark_style = dark_style;
    }
    apply(p);
}

/// True on the first call of a launch. A test thread is one launch: `clear_prefs_for_test` starts it
/// and `launch_for_test` starts another, so a test runs the loads of a real start in their real order
/// (the first one at `main`, then one per window), not every load as the first.
fn first_load_of_launch() -> bool {
    #[cfg(test)]
    {
        FIRST_LOAD.with(|f| f.replace(false))
    }
    #[cfg(not(test))]
    {
        static FIRST: AtomicBool = AtomicBool::new(true);
        FIRST.swap(false, Ordering::Relaxed)
    }
}

/// The top-level folder whose look is in use: the one in front, when a top-level folder is open.
fn look_dir() -> Option<std::path::PathBuf> {
    let root = crate::store::Store::active_dir();
    (has_folders() && root.join(crate::store::INTERNAL).exists()).then_some(root)
}

/// Whether any top-level folder is open (none before first launch picks one).
fn has_folders() -> bool {
    #[cfg(test)]
    {
        HAS_FOLDERS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        HAS_FOLDERS.load(Ordering::Relaxed)
    }
}
// Test builds isolate it per thread (like delu-doc's test-state root): parallel
// tests setting it in fresh() must not clear another test's look mid-assert.
#[cfg(test)]
thread_local! {
    static HAS_FOLDERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(not(test))]
static HAS_FOLDERS: AtomicBool = AtomicBool::new(false);
pub(crate) fn set_has_folders(on: bool) {
    #[cfg(test)]
    {
        HAS_FOLDERS.with(|f| f.set(on));
    }
    #[cfg(not(test))]
    {
        HAS_FOLDERS.store(on, Ordering::Relaxed);
    }
}

/// Another top-level folder came to the front: its look follows, and it is the one the next
/// start shows.
pub(crate) fn top_switched(cx: &mut App) {
    follow_look(cx);
    remember_front(cx);
}

/// The library in front at the start: the one last chosen or opened something in. With none
/// remembered (a first launch), the Documents folder's; a remembered one that is gone leaves
/// the first shown. Nothing is remembered by this, so a disk attached later is shown again.
pub(crate) fn restore_front(cx: &mut App) {
    let last = prefs().front_library;
    if let Some(store) = cx.try_global::<crate::shared_store::SharedStore>() {
        let tops = store.shown_tops();
        let docs = crate::store::Store::legacy_dir();
        let pick = if last.is_empty() {
            tops.iter().find(|t| t.2 == docs).map(|t| t.0.as_str())
        } else {
            Some(last.as_str())
        };
        // A key that is gone changes nothing: the first shown is in front already.
        if let Some(key) = pick {
            store.set_active_top(key);
        }
    }
    follow_look(cx);
}

fn remember_front(cx: &App) {
    // Nothing is written back after "Remove Delupad's data".
    if cx.try_global::<crate::app::DataRemoved>().is_some() {
        return;
    }
    let Some(key) = cx
        .try_global::<crate::shared_store::SharedStore>()
        .and_then(|s| s.active_top())
    else {
        return;
    };
    let mut p = prefs();
    if p.front_library != key {
        p.front_library = key;
        match write_prefs(&p) {
            Ok(()) => apply(p),
            Err(e) => crate::logging::write(&format!("Could not remember the library: {e:#}")),
        }
    }
}

/// The library in front's own look (theme, document font, themes folder) takes over in every
/// window. Changing look between top-level folders is meant (W21).
fn follow_look(cx: &mut App) {
    let before = prefs();
    load();
    let now = prefs();
    if (now.theme_id(), &now.doc_family) == (before.theme_id(), &before.doc_family)
        && themes::dir() == *THEMES_DIR.lock().unwrap()
    {
        return;
    }
    *THEMES_DIR.lock().unwrap() = themes::dir();
    themes::load(&now.theme_id(), themes::all_loaded(), || {
        cx.text_system().all_font_names()
    });
    check_fonts(cx);
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |ws, _, cx| {
                ws.history_limit = ws.store.history_limit();
                refresh_all(ws, cx)
            });
        }
    }
}
static THEMES_DIR: std::sync::Mutex<std::path::PathBuf> =
    std::sync::Mutex::new(std::path::PathBuf::new());

fn apply(p: Preferences) {
    // A test thread keeps its own copy, so tests running beside it cannot change what it reads
    // back between a `set_pref` and the frame that acts on it (test_state::fresh starts from here).
    #[cfg(test)]
    TEST_PREFS.with(|t| *t.borrow_mut() = Some(p.clone()));
    set_base(p.feishu);
    *ZH_LOCALE.write().unwrap_or_else(|e| e.into_inner()) = system_zh();
    crate::model::set_locale_zh(locale_zh());
    crate::model::set_untitled(localize(crate::model::UNTITLED));
    crate::design::motion::set_level(crate::design::motion::level_of_setting(&p.motion));
    crate::design::paper::set_pref(crate::design::paper::PaperPref::from_setting(&p.paper));
    set_typewriter(p.typewriter);
    #[cfg(not(test))]
    PARAGRAPH_FOCUS.store(p.paragraph_focus, Ordering::Relaxed);
    VIM.store(p.vim, Ordering::Relaxed);
    VIM_IME.store(p.vim_ime, Ordering::Relaxed);
    CODE_KEYS.store(p.code_keys, Ordering::Relaxed);
    // Before the themes are read (startup) the base comes from `feishu`.
    themes::select(&p.theme_id());
    themes::set_doc_font(&p.doc_family);
    themes::set_doc_size(&p.doc_size);
    theme::set_ui_family(&p.ui_family);
    *PREFS.write().unwrap() = Some(p);
}

/// Startup and each new window: with a font chosen, read the installed
/// families once so one that has been uninstalled since falls back to the
/// default face (`fonts::store`) instead of GPUI's last resort, and note which
/// punctuation it draws itself (`fonts::probe`). Without one, fonts stay
/// unenumerated; only whether the Chinese punctuation face is here is
/// looked up (`fonts::check_cjk_punct`).
pub fn check_fonts(cx: &App) {
    crate::fonts::check_cjk_punct(cx);
    let p = prefs();
    if p.ui_family.trim().is_empty() && p.doc_family.trim().is_empty() {
        return;
    }
    crate::fonts::families(cx);
    load_downloaded(&p.doc_family, cx);
    crate::fonts::probe(&p.doc_family, cx);
    crate::fonts::probe(&p.ui_family, cx);
    themes::set_doc_font(&p.doc_family);
    theme::set_ui_family(&p.ui_family);
}

/// A document font from 设置's download list: registered if this run has
/// it, else read from the cache (`Mode::Cache`: a deleted or damaged copy is
/// not fetched behind the reader's back; the font row offers it again and
/// the default face stands in, as for an uninstalled font).
fn load_downloaded(family: &str, cx: &App) {
    use crate::font_downloads as fd;
    let Some(e) = fd::by_family(family) else {
        return;
    };
    if fd::register(&e.id, cx.text_system()) {
        crate::fonts::added(&e.family);
        return;
    }
    if fd::on_disk(&e.id) {
        fd::want(&e.id);
    }
}

/// The download list's font picked while it was still on its way (its id):
/// it becomes the document font when it arrives.
static PENDING_DOC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A downloadable font arrived or failed (`font_downloads::Changed`, every
/// window): a pending pick takes effect or is dropped with a toast (the font
/// in use stays); the document font in use starts drawing in it.
pub fn font_changed(cx: &mut App) {
    use crate::font_downloads as fd;
    let c = cx.global::<fd::Changed>().clone();
    let Some(e) = fd::entry(&c.id) else { return };
    let pending = {
        let mut p = PENDING_DOC.lock().unwrap();
        if p.as_deref() == Some(c.id.as_str()) {
            p.take()
        } else {
            None
        }
    };
    let uses = prefs().doc_family.eq_ignore_ascii_case(&e.family);
    let ws = cx
        .active_window()
        .or_else(|| cx.windows().first().copied())
        .and_then(|w| w.downcast::<Workspace>());
    // A cache that turned out damaged or gone is not retried: nothing downloads (A06-06), and
    // asking again would loop. The pick is dropped with the toast below.
    if !c.ok {
        if pending.is_some()
            && let Some(w) = ws
        {
            let msg = crate::localized_format!(
                "{} 下载失败，继续使用原来的字体：{}",
                "Downloading {} failed; the current font stays: {}",
                e.name(),
                c.error.clone().unwrap_or_default()
            );
            let _ = w.update(cx, |ws, _, cx| {
                ws.show_toast_kind(ui::ToastKind::Error, &msg, cx)
            });
        }
        return;
    }
    if !(uses || pending.is_some()) {
        return;
    }
    fd::register(&e.id, cx.text_system());
    crate::fonts::added(&e.family);
    let family = e.family.clone();
    match (pending, ws) {
        (Some(_), Some(w)) => {
            let _ = w.update(cx, |ws, _, cx| ws.set_pref(|p| p.doc_family = family, cx));
        }
        _ => {
            crate::fonts::probe(&family, cx);
            themes::set_doc_font(&family);
            for w in cx.windows() {
                if let Some(h) = w.downcast::<Workspace>() {
                    let _ = h.update(cx, |ws, _, cx| refresh_all(ws, cx));
                }
            }
        }
    }
}

/// Tell the OS which look the app wants (macOS: the window material, menus
/// and dialogs follow it); empty follows the system.
pub fn apply_appearance(pref: &str) {
    // Not in a test process: `[NSApplication sharedApplication]` registers the process with the
    // window server as an app, and a test run is one process for each test under nextest (an app
    // opening and closing for every test). No test reads the OS's look; they read the preference.
    #[cfg(all(target_os = "macos", not(test)))]
    // SAFETY: called on the main thread (startup and settings handlers), where AppKit may be
    // used. NSApplication.sharedApplication is the process singleton; NSString and
    // NSAppearance class methods take a valid NUL-terminated C string (a `c""` literal) and
    // return autoreleased objects or nil; setAppearance: accepts nil (follow the system), and a
    // message to a nil receiver is a no-op in Objective-C.
    unsafe {
        use objc::runtime::Object;
        use objc::{class, msg_send, sel, sel_impl};
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let name = match pref {
            "light" => Some(c"NSAppearanceNameAqua"),
            "dark" => Some(c"NSAppearanceNameDarkAqua"),
            _ => None,
        };
        let look: *mut Object = match name {
            Some(n) => {
                let s: *mut Object = msg_send![class!(NSString), stringWithUTF8String: n.as_ptr()];
                msg_send![class!(NSAppearance), appearanceNamed: s]
            }
            None => std::ptr::null_mut(),
        };
        let _: () = msg_send![app, setAppearance: look];
    }
    #[cfg(any(not(target_os = "macos"), test))]
    let _ = pref;
}

/// Whether the app draws dark, from 外观 and the system's look.
pub fn resolved_look(pref: &str, system_dark: bool) -> bool {
    match pref {
        "light" => false,
        "dark" => true,
        _ => system_dark,
    }
}

/// The web page's first paint (the loader, before wasm) reads this hint. It is
/// not a setting: preferences.json owns that; this only keeps the loader the
/// look the app last drew with (B7-1).
#[cfg(target_family = "wasm")]
fn record_look(look: &str) {
    let Some(w) = web_sys::window() else { return };
    let Ok(Some(storage)) = w.local_storage() else {
        return;
    };
    if storage.get_item("delu.look").ok().flatten().as_deref() != Some(look) {
        let _ = storage.set_item("delu.look", look);
    }
}

/// Item 39: the app look kept in the browser, apart from any library's files.
/// `Some` only once a look has been saved app-wide; an explicitly stored empty
/// string (System / warm) still counts as stored.
#[cfg(target_family = "wasm")]
fn app_look_stored() -> Option<(String, String)> {
    let w = web_sys::window()?;
    let storage = w.local_storage().ok().flatten()?;
    let appearance = storage.get_item("delu.appearance").ok().flatten()?;
    let dark_style = storage
        .get_item("delu.dark-style")
        .ok()
        .flatten()
        .unwrap_or_default();
    Some((appearance, dark_style))
}

/// Item 39: remember the app look in the browser (see [`app_look_stored`]).
#[cfg(target_family = "wasm")]
fn record_app_look(p: &Preferences) {
    let Some(w) = web_sys::window() else { return };
    let Ok(Some(storage)) = w.local_storage() else {
        return;
    };
    let _ = storage.set_item("delu.appearance", &p.appearance);
    let _ = storage.set_item("delu.dark-style", &p.dark_style);
}

/// Draw light or dark as the preference and the system say, in the dark style the
/// preference names; true when the look or the style changed (a style change is treated
/// like a look change: themes touch and the theme blink).
pub fn sync_dark(cx: &App) -> bool {
    let on = resolved_look(
        &prefs().appearance,
        matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    );
    let black = on && prefs().dark_style == "black";
    #[cfg(target_family = "wasm")]
    record_look(if black {
        "black"
    } else if on {
        "dark"
    } else {
        "light"
    });
    #[cfg(target_os = "android")]
    crate::android::bars::set_light_icons(!on);
    let old_paper = crate::delu_theme::color(crate::delu_theme::Token::Paper);
    let changed = theme::set_dark(on);
    let style_changed = theme::set_black_style(black);
    if changed || style_changed {
        themes::touch();
        // the theme blink (design/motion.md): only once a window is up, not at startup
        if !cx.windows().is_empty() {
            crate::design::motion::theme_blink(old_paper);
        }
    }
    changed || style_changed
}

/// The last Paper mode power read, and whether one is running: the read is an OS call
/// (`pmset` on macOS, a binder call on Android), at most one per 20 s and never on the
/// main thread (paper-mode spec section 3). Events only, no timer: startup, a window
/// coming forward, a thermal change and the first key after 20 s.
static PAPER_CHECK: std::sync::Mutex<Option<web_time::Instant>> = std::sync::Mutex::new(None);
static PAPER_BUSY: AtomicBool = AtomicBool::new(false);
/// The "saving power" toast shows once per run (spec section 8).
static PAPER_TOASTED: AtomicBool = AtomicBool::new(false);

/// What the platform reports about heat: serious or critical is hot; the platforms with no
/// thermal state report Nominal, which reads as not hot.
pub fn thermal_hot(cx: &App) -> bool {
    matches!(
        cx.thermal_state(),
        gpui::ThermalState::Serious | gpui::ThermalState::Critical
    )
}

/// Item 3: Paper mode's caption explains only the choices the row offers on this
/// platform (the web build cannot see the battery saver, so it says nothing of Auto).
fn paper_caption() -> String {
    if paper_setting_words().contains(&"") {
        tr(
            "静止画面，黑白墨色。自动：设备省电或发热时停止动画。",
            "Still screen, black on white. Auto: stops moving things when the device saves power or runs hot.",
        )
        .into()
    } else {
        tr("静止画面，黑白墨色。", "Still screen, black on white.").into()
    }
}

/// Item 4: Interface size's three segments. The middle is the default size, as
/// Text size already says, not the system font (a different row entirely).
fn ui_font_labels() -> [&'static str; 3] {
    [tr("小", "Small"), tr("标准", "Default"), tr("大", "Large")]
}

/// Item 22: Title glides in only works at Motion Playful; while it cannot, its
/// switch shows off (its stored choice stays for when Motion returns).
fn title_glides_shown(on: bool, enabled: bool) -> bool {
    on && enabled
}

/// Item 39: the web look (light/dark and dark style) is the app's own, kept in
/// the browser apart from any library, so switching libraries never changes it.
/// A stored app look wins over the copy in one library's preferences file; with
/// nothing stored yet, the file's choice stands. (Native builds keep these in
/// the app settings already and never call this.)
#[allow(dead_code, reason = "the wasm load path and its tests are the callers")]
fn app_look(stored: Option<(&str, &str)>, p: &Preferences) -> (String, String) {
    match stored {
        Some((appearance, dark_style)) => (appearance.to_owned(), dark_style.to_owned()),
        None => (p.appearance.clone(), p.dark_style.clone()),
    }
}

/// The stored words Paper mode's row offers, in segment order: the web build cannot see
/// the battery saver, so Auto is not offered there (Off and On only).
pub(crate) fn paper_setting_words() -> &'static [&'static str] {
    #[cfg(target_family = "wasm")]
    {
        &["off", "on"]
    }
    #[cfg(not(target_family = "wasm"))]
    {
        &["off", "", "on"]
    }
}

/// Tests: forget the last power read, the running flag and the once-per-run toast, so a
/// refresh runs again on this process (the 20 s throttle is wall time).
#[cfg(test)]
pub(crate) fn reset_paper_refresh_for_test() {
    if let Ok(mut last) = PAPER_CHECK.lock() {
        *last = None;
    }
    PAPER_BUSY.store(false, Ordering::Relaxed);
    PAPER_TOASTED.store(false, Ordering::Relaxed);
}

/// Paper mode's answer changed: redraw every window, and toast once when Auto first holds
/// still (motion stopping with no word looks like a bug).
pub fn paper_changed(cx: &mut App, was: crate::design::paper::Paper) {
    use crate::design::paper::{Paper, PaperPref};
    let toast = was == Paper::Off
        && crate::design::paper::current() == Paper::Still
        && crate::design::paper::pref() == PaperPref::Auto
        && !PAPER_TOASTED.swap(true, Ordering::Relaxed);
    let hot = crate::design::paper::signals().hot == Some(true);
    let mut said = false;
    for h in cx.windows() {
        let Some(ws) = h.downcast::<Workspace>() else {
            continue;
        };
        let _ = ws.update(cx, |w, _, cx| {
            cx.notify();
            if toast && !said {
                said = true;
                w.show_toast_kind(
                    crate::ui::ToastKind::Info,
                    if hot {
                        tr(
                            "设备过热，动画已暂停，待降温后继续。",
                            "The device is hot. Motion is off until it cools.",
                        )
                    } else {
                        tr(
                            "正在省电。电池保护结束前，动画暂停。",
                            "Saving power. Motion is off until the battery saver ends.",
                        )
                    },
                    cx,
                );
            }
        });
    }
}

/// Refreshes Paper mode's signals off the main thread, at most once per 20 s and never
/// while one is running. Called on the events of section 3, from `init_app`, a window
/// coming forward and the editor's first key after the use-by (through `restart_blink`).
pub fn paper_refresh(cx: &mut App) {
    {
        let Ok(mut last) = PAPER_CHECK.lock() else {
            return;
        };
        if last.is_some_and(|at| crate::clock::since(at) < std::time::Duration::from_secs(20)) {
            return;
        }
        *last = Some(crate::clock::now());
    }
    if PAPER_BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let hot = thermal_hot(cx);
    let task = cx.background_executor().spawn(async move {
        // Android's "Remove animations" switch rides the same throttled read (slice 5).
        #[cfg(target_os = "android")]
        let animations = crate::android::power::animations_off();
        #[cfg(not(target_os = "android"))]
        let animations: Option<bool> = None;
        (crate::delu_reader::env::power(), animations)
    });
    cx.spawn(async move |cx| {
        let ((_on_battery, low_power), animations) = task.await;
        PAPER_BUSY.store(false, Ordering::Relaxed);
        if let Some(off) = animations {
            crate::design::motion::set_os_reduced(off);
        }
        let signals = crate::design::paper::PowerSignals {
            low_power,
            hot: Some(hot),
        };
        let was = crate::design::paper::current();
        if crate::design::paper::set_signals(signals) {
            cx.update(|cx| paper_changed(cx, was));
        }
    })
    .detach();
}

/// The current preferences (loaded on first use).
static VIM: AtomicBool = AtomicBool::new(false);
static VIM_IME: AtomicBool = AtomicBool::new(true);
static CODE_KEYS: AtomicBool = AtomicBool::new(false);
/// Vim 编辑模式 is on (read on every key and frame, so not through `prefs()`).
pub fn vim() -> bool {
    #[cfg(test)]
    {
        // A test reads its own snapshot, as `code_keys` does.
        prefs().vim
    }
    #[cfg(not(test))]
    {
        VIM.load(Ordering::Relaxed)
    }
}
/// Vim 编辑模式 › 自动切换输入法.
pub fn vim_ime() -> bool {
    VIM_IME.load(Ordering::Relaxed)
}
/// 代码编辑器快捷键 is on: the editor takes the EditorCode context.
pub fn code_keys() -> bool {
    #[cfg(test)]
    {
        // A test reads its own snapshot (as `paragraph_focus` does), so the
        // process-wide atomic another test's `load` resets cannot change it.
        prefs().code_keys
    }
    #[cfg(not(test))]
    {
        CODE_KEYS.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
thread_local! {
    static TEST_PREFS: std::cell::RefCell<Option<Preferences>> = const { std::cell::RefCell::new(None) };
}

/// Sets the preferences the calling test thread sees (nothing is read or written on disk, and
/// tests running beside it, which load and save the shared ones, cannot change them).
#[cfg(test)]
pub(crate) fn set_prefs_for_test(p: Preferences) {
    TEST_PREFS.with(|t| *t.borrow_mut() = Some(p));
}

/// A fresh test thread: nothing a previous test set or saved is in scope.
#[cfg(test)]
pub(crate) fn clear_prefs_for_test() {
    TEST_PREFS.with(|t| *t.borrow_mut() = None);
    FIRST_LOAD.with(|f| f.set(true));
}

/// The start of an app launch over the files already in place: the first `load` of a launch, as
/// `main` runs it before any window. The windows that follow load again, as they do for real.
#[cfg(test)]
pub(crate) fn launch_for_test() {
    FIRST_LOAD.with(|f| f.set(true));
    load();
}

#[cfg(test)]
thread_local! {
    static FIRST_LOAD: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Reads the preferences without copying them: for paint paths that need one field (A06-07).
/// `f` must not call [`set_prefs_for_test`], [`save`] or anything that writes them.
pub fn with_prefs<R>(f: impl FnOnce(&Preferences) -> R) -> R {
    #[cfg(test)]
    {
        TEST_PREFS.with(|t| match t.borrow().as_ref() {
            Some(p) => f(p),
            None => f(&Preferences::default()),
        })
    }
    #[cfg(not(test))]
    {
        if PREFS.read().unwrap().is_none() {
            load();
        }
        let guard = PREFS.read().unwrap();
        match guard.as_ref() {
            Some(p) => f(p),
            None => f(&Preferences::default()),
        }
    }
}

pub fn prefs() -> Preferences {
    #[cfg(test)]
    {
        // A test thread and any thread it spawns read only their own snapshot. `apply` (from
        // `fresh`, `load` or `save`) sets it; a thread that never did gets defaults rather than
        // another test's preferences from the process-wide copy.
        TEST_PREFS.with(|t| t.borrow().clone()).unwrap_or_default()
    }
    #[cfg(not(test))]
    {
        if PREFS.read().unwrap().is_none() {
            load();
        }
        PREFS.read().unwrap().clone().unwrap_or_default()
    }
}

/// Writes only `preferences.json`: owner-only, written beside and renamed in, synced (app data,
/// not a note). [`load`]'s migration uses it before the page-only web state exists.
fn write_prefs(p: &Preferences) -> anyhow::Result<()> {
    let root = crate::store::Store::settings_dir();
    delu_doc::vfs::create_private_dir_all(&root)?;
    write_ai_offs(p)?;
    delu_doc::vfs::write_private(path(), serde_json::to_vec_pretty(p)?)?;
    Ok(())
}

pub(crate) fn save(p: &Preferences) -> anyhow::Result<()> {
    write_prefs(p)?;
    #[cfg(target_family = "wasm")]
    record_app_look(p);
    // The document theme, font and 正文字号 are the top-level folder in front's (W21).
    if let Some(root) = look_dir() {
        let look = crate::store::FolderLook {
            theme: Some(p.theme.clone()),
            feishu: Some(p.feishu),
            doc_family: Some(p.doc_family.clone()),
            doc_size: Some(p.doc_size.clone()),
        };
        if crate::store::Store::look_at(&root) != look {
            crate::store::Store::save_look_at(&root, &look)?;
        }
    }
    apply(p.clone());
    Ok(())
}

/// Redraw every window's document after the theme or language changed.
pub(crate) fn refresh_all(this: &mut Workspace, cx: &mut Context<Workspace>) {
    fn refresh(ws: &mut Workspace, cx: &mut Context<Workspace>) {
        ws.settings_filter.update(cx, |f, cx| {
            f.set_placeholder(tr("搜索快捷键", "Search shortcuts"), cx)
        });
        if let Some(editor) = &ws.editor {
            editor.update(cx, |e, cx| {
                e.cache.borrow_mut().clear();
                e.refresh_theme();
                cx.notify();
            });
        }
        cx.notify();
    }
    refresh(this, cx);
    // The other windows. Skip this workspace, and never read a window that is
    // mid-update (the one a click came from): GPUI panics on that, so ask
    // `is_active` first, which is None for a window on the update stack.
    let me = cx.entity_id();
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>()
            && h.is_active(cx).is_some()
            && h.entity(cx).is_ok_and(|e| e.entity_id() != me)
        {
            let _ = h.update(cx, |ws, _, cx| refresh(ws, cx));
        }
    }
    crate::app::set_menus(cx);
    cx.refresh_windows();
}

/// A theme file in the user's editor; scripted runs only log it (they must
/// not start other apps).
fn open_in_editor(p: &std::path::Path, cx: &mut App) {
    // Android rejects file:// URIs from apps (V02-13); its Edit CSS button is hidden.
    if cfg!(target_os = "android") {
        return;
    }
    if crate::devtools::scripted() {
        eprintln!("devtools: open {}", p.display());
        return;
    }
    cx.open_url(&file_url(p));
}

/// A `file://` URL for `p`, percent-encoded so a space or other reserved character in the path
/// survives (A06-11).
fn file_url(p: &std::path::Path) -> String {
    let mut url = String::from("file://");
    for b in p.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            url.push(char::from(b));
        } else {
            let _ = std::fmt::Write::write_fmt(&mut url, format_args!("%{b:02X}"));
        }
    }
    url
}

// ---- the view

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Appearance,
    Reader,
    /// Delu Sync.
    Sync,
    /// Read-only links to notes, from the person's own server.
    #[cfg(not(target_family = "wasm"))]
    Sharing,
    #[cfg(feature = "voice")]
    Voice,
    Shortcuts,
    /// Development builds only (feature `perf-hud`): the Perf HUD and later dev tools.
    #[cfg(feature = "perf-hud")]
    Developer,
    /// Not a nav page: reached from the settings list's footer row (and the
    /// `OpenAbout` action); still a route of its own.
    About,
}

impl Page {
    /// The name in the settings list and the bar's crumb (Delupad's settings are English-only).
    pub(crate) fn title_en(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::Reader => "Delu AI",
            Page::Sync => "Sync",
            #[cfg(not(target_family = "wasm"))]
            Page::Sharing => "Sharing",
            #[cfg(feature = "voice")]
            Page::Voice => "Voice",
            Page::Shortcuts => "Shortcuts",
            #[cfg(feature = "perf-hud")]
            Page::Developer => "Developer",
            Page::About => "About",
        }
    }
    /// The one line under the page heading.
    pub(crate) fn intro_en(self) -> &'static str {
        match self {
            Page::General => "Opening, saving, searching, writing and your folders.",
            Page::Appearance => "Theme, fonts and size. The preview shows your choice.",
            Page::Reader => "Delupad asks questions about your writing. It never writes for you.",
            Page::Sync => "The same notes on all your devices.",
            #[cfg(not(target_family = "wasm"))]
            Page::Sharing => {
                "Links to your notes, from your own server. Anyone with a link can read the note."
            }
            #[cfg(feature = "voice")]
            Page::Voice => "Speak a note instead of typing it.",
            Page::Shortcuts => "One key for each command. Click a key to change it.",
            #[cfg(feature = "perf-hud")]
            Page::Developer => "Frame times, input latency and caches. Development builds only.",
            Page::About => "Version, licences and the small print.",
        }
    }
}

/// The sidebar list: the pages, one evenly spaced run (no unlabelled groups);
/// `None` is 回收站 (its own view, shown with this sidebar).
/// About is not here: it is the settings column's footer row.
pub(crate) const NAV: &[Option<Page>] = &[
    Some(Page::General),
    Some(Page::Appearance),
    Some(Page::Reader),
    // never offered on the web
    #[cfg(not(target_family = "wasm"))]
    Some(Page::Sync),
    #[cfg(not(target_family = "wasm"))]
    Some(Page::Sharing),
    #[cfg(feature = "voice")]
    Some(Page::Voice),
    // a page for a keyboard: not on a phone
    #[cfg(not(target_os = "android"))]
    Some(Page::Shortcuts),
    #[cfg(feature = "perf-hud")]
    Some(Page::Developer),
];

// ---- controls (switch on the accent, 30pt buttons, grouped rows)

const COLUMN_W: f32 = 620.;
/// The settings section column's width: the sidebar's room in Settings, for the page's glide
/// (motion-v2 step 3).
pub(crate) const NAV_W: f32 = crate::theme::SIDEBAR_WIDTH;

/// The section list's painted width: [`NAV_W`] and the cutout or side bar it reaches under.
pub(crate) fn nav_w() -> f32 {
    NAV_W + crate::delu_mobile::insets::safe().left
}

/// Between two groups (DESIGN.md, Settings rows).
pub(crate) const SECTION_GAP: f32 = 26.;

/// A titled group, flat: the section label (12.5/650 `--ink-3`), a hairline, then the
/// rows, each split from the next by a hairline. No card, border or radius.
pub(crate) fn group(
    id: impl Into<ElementId>,
    title: Option<&'static str>,
    rows: Vec<AnyElement>,
) -> Div {
    let n = rows.len();
    let mut list = div().id(id).w_full().flex().flex_col();
    for (i, r) in rows.into_iter().enumerate() {
        list = list.child(div().w_full().flex().flex_col().child(r));
        if i + 1 < n {
            list = list.child(Separator::new());
        }
    }
    div()
        .w_full()
        .debug_selector(|| "settings-group".into())
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(title.map(|t| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(caption(t))
                .child(Separator::new())
        }))
        .child(list)
}

pub(crate) fn caption(t: &'static str) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(16.))
        .font_weight(FontWeight(650.))
        .text_color(crate::design::color::muted_foreground())
        .child(t)
}

/// One setting: `design::Item` without its card padding, at least 44 high (padding 7 0),
/// its control at the end of the row.
pub(crate) fn row(
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    row_named(title, desc, control, "settings-row-title")
}

/// A row whose control goes under the words on a phone: a text box, whose own width fills the
/// row there, or buttons.
pub(crate) fn row_under(
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
    selector: &'static str,
) -> Div {
    let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    div().w_full().child(
        crate::design::Item::new(title)
            .title_debug_selector(selector)
            .description_with_key_hints(desc)
            .stacked(compact)
            .px(px(0.))
            .py(px(7.))
            .min_h(px(44.))
            .child(control),
    )
}

/// The same row with an addressable title, for tests that compare left edges across row helpers.
pub(crate) fn row_named(
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
    selector: &'static str,
) -> Div {
    let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    div().w_full().child(
        crate::design::Item::new(title)
            .title_debug_selector(selector)
            .description_with_key_hints(desc)
            .px(px(0.))
            .py(px(7.))
            .min_h(px(44.))
            .when(compact, |i| i.flex_wrap())
            .child(control),
    )
}

/// A greyed-out row: title and description in the disabled ink, for a feature
/// this build cannot offer (beta sync). The control is drawn inert by the
/// caller; nothing here takes a click.
pub(crate) fn row_off(
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    div().w_full().child(
        crate::design::Item::new(title)
            .title_debug_selector("settings-row-title")
            .disabled(true)
            .description_with_key_hints(desc)
            .px(px(0.))
            .py(px(7.))
            .min_h(px(44.))
            // Beside a badge and a switch, a phone would squeeze the words into a column.
            .stacked(compact)
            .child(control),
    )
}

/// A row whose control drops under the label when it cannot fit (the Appearance text-size presets
/// are wider than the 460 px rows column).
pub(crate) fn row_wrapped(
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    div().w_full().child(
        crate::design::Item::new(title)
            .title_debug_selector("settings-row-title")
            .description(desc)
            .px(px(0.))
            .py(px(7.))
            .min_h(px(44.))
            .flex_wrap()
            .child(control),
    )
}

pub(crate) fn desc(s: &'static str) -> Option<SharedString> {
    Some(s.into())
}

/// A miniature page in the colours it names — its surface, an ink line and a raised
/// block (the style's Paper3) — so a style reads as itself in either look: a flat
/// swatch of a near-black (or near-white) surface alone is the same blob in both
/// (QA 25/33), and Warm vs Black differ most where the raised block meets the page
/// (warm page, warm block vs black page, warm block).
fn swatch(bg: gpui::Hsla, line: gpui::Hsla, block: gpui::Hsla) -> Div {
    let mut faint = line;
    faint.a = 0.5;
    div()
        .flex_none()
        .relative()
        .w(px(38.))
        .h(px(26.))
        .rounded(px(4.))
        .border_1()
        .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
        .bg(bg)
        .child(
            div()
                .absolute()
                .right(px(4.))
                .bottom(px(4.))
                .w(px(13.))
                .h(px(10.))
                .rounded(px(2.))
                .bg(block),
        )
        .p(px(6.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().w(px(16.)).h(px(3.)).rounded(px(1.)).bg(line))
        .child(div().w(px(10.)).h(px(3.)).rounded(px(1.)).bg(faint))
}

/// Two miniature pages and the control that picks between them. The control gives way to the
/// pages: a stacked one asks for the whole row's width (large text on a phone).
fn swatched(first: Div, second: Div, control: Segmented) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(first)
        .child(second)
        .child(control.flex_shrink(1.))
}

/// A `Switch` that takes the click (the switch itself only draws).
pub(crate) fn switch(id: impl Into<ElementId>, on: bool) -> crate::design::focus::Focusable {
    switch_inner(id, on, None)
}

/// As [`switch`], with the switch's name for assistive technology: the words
/// sit in a sibling div, so without this the focusable track is announced
/// as an unlabelled switch.
pub(crate) fn switch_labeled(
    id: impl Into<ElementId>,
    on: bool,
    label: impl Into<SharedString>,
) -> crate::design::focus::Focusable {
    switch_inner(id, on, Some(label.into()))
}

fn switch_inner(
    id: impl Into<ElementId>,
    on: bool,
    label: Option<SharedString>,
) -> crate::design::focus::Focusable {
    let id = id.into();
    // The element's own id, as a debug selector too: `__delu.hit(x, y)` can say that a tap at the
    // switch's painted box reaches it (QA 57 could not tell a missing hit box from a missed tap).
    // Formatted in the closure, so a release build (no selectors) allocates nothing.
    let selector_id = id.clone();
    crate::design::focus::focusable(
        div()
            .id(id.clone())
            .debug_selector(move || selector_id.to_string())
            .when(label.is_some(), |d| d.aria_label(label.unwrap()))
            .flex_none()
            .flex()
            .items_center()
            .cursor_default()
            // On a phone every switch keeps a 44 px target around its
            // painted track (the track itself stays the same size).
            .when(crate::delu_mobile::touch_targets(), |d| {
                d.min_hit_area(size(px(44.), px(44.)))
            })
            .child(Switch::new(on).keyed(id)),
        10.,
    )
    .report_bounds()
}

/// 外观 › 主题 CSS (duplicate, edit, restore a theme's stylesheet): hidden in
/// this release while editing themes by hand settles.
const THEME_CSS: bool = false;

/// An open dropdown on 通用 (see `Workspace::select`): its choices, which one
/// is picked and which is highlighted, and what picking one does.
#[derive(Clone)]
pub struct PrefMenu {
    id: &'static str,
    labels: Vec<SharedString>,
    selected: usize,
    focused: usize,
    on: std::rc::Rc<dyn Fn(&mut Workspace, usize, &mut Context<Workspace>)>,
}

/// Which family a font list picks: the note's text or the interface's.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FontTarget {
    Doc,
    Ui,
}

impl FontTarget {
    fn key(self) -> &'static str {
        match self {
            FontTarget::Doc => "doc",
            FontTarget::Ui => "ui",
        }
    }
    /// The family in use ("" follows the theme / the platform).
    fn current(self) -> String {
        match self {
            FontTarget::Doc => prefs().doc_family,
            FontTarget::Ui => prefs().ui_family,
        }
    }
    /// Its 最近使用.
    fn recent(self, p: &Preferences) -> &Vec<String> {
        match self {
            FontTarget::Doc => &p.recent_doc_fonts,
            FontTarget::Ui => &p.recent_ui_fonts,
        }
    }
    /// The first row of the list: put the setting back to the default.
    fn reset_label(self) -> &'static str {
        match self {
            FontTarget::Doc => tr("跟随主题", "Theme default"),
            FontTarget::Ui => tr("跟随系统字体", "Default"),
        }
    }
}

/// 外观 › 文档字体 / 界面字体: the open font list. Its search field filters the
/// system's families (`crate::fonts`, read once per run); ↑ / ↓ walk the
/// list, ↩ picks.
pub struct FontMenu {
    pub field: Entity<TextField>,
    target: FontTarget,
    /// The row the arrow keys or the pointer are on (a font can be listed
    /// twice: in 收藏 and in its section). Reset when the rows change.
    focused: Option<usize>,
    /// 其他语言和符号 is open.
    others: bool,
    /// The family the page shows for now (hover / arrows), until the list
    /// closes: picked, it stays; else the saved one comes back.
    previewing: Option<String>,
    preview_task: Option<Task<()>>,
    /// The list is virtual (hundreds of families, each shaped in its own
    /// face) and follows the arrow keys.
    scroll: UniformListScrollHandle,
    _sub: Subscription,
}

/// A row of a font list.
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    /// 跟随主题 / 跟随系统字体.
    Reset,
    /// A section's caption (收藏, 最近使用, a class).
    Header(SharedString),
    /// An installed family, or (`dl`) one of `font_downloads`'s fonts.
    /// `flat`: outside its class's section (收藏, 最近使用, a search), so it
    /// says what it is.
    Font {
        family: String,
        dl: Option<&'static str>,
        flat: bool,
    },
    /// 其他语言和符号 (how many), open or not.
    Others(usize, bool),
}

impl Choice {
    /// What focus and picking go by: "" for the reset, the family, or
    /// `DOWNLOAD` and the font's id.
    fn key(&self) -> Option<String> {
        match self {
            Choice::Reset => Some(String::new()),
            Choice::Font { dl: Some(id), .. } => Some(format!("{DOWNLOAD}{id}")),
            Choice::Font { family, .. } => Some(family.clone()),
            _ => None,
        }
    }
}

/// What marks a download row's key.
const DOWNLOAD: char = '\u{1}';

/// The family a key draws in, if it can be shown now ("" for the reset; a
/// download that isn't here yet: None).
fn key_family(key: &str, cx: &App) -> Option<String> {
    let Some(id) = key.strip_prefix(DOWNLOAD) else {
        return Some(key.to_string());
    };
    let e = crate::font_downloads::entry(id)?;
    (crate::font_downloads::fonts(id).is_some() || crate::fonts::installed(&e.family, cx))
        .then(|| e.family.clone())
}

/// The sections in the order the font list shows them: Latin classes first.
fn class_order() -> [crate::font_classes::Class; 8] {
    use crate::font_classes::Class::*;
    [LatinSans, LatinSerif, Mono, Hei, Song, Kai, Yuan, Other]
}

/// What a row's font is (a download's from the catalog).
fn font_info(family: &str, dl: Option<&crate::font_downloads::Entry>) -> crate::font_classes::Info {
    use crate::font_classes::{Class, Info, guess, info};
    if let Some(e) = dl {
        let cjk = e.group == crate::font_downloads::Group::Cjk || e.id == "maple-mono-cn";
        // a Chinese font in the catalog covers simplified Chinese (tools/fonts/stage.py checks)
        let han = if cjk { 1. } else { 0. };
        return Info {
            class: e.class(),
            latin: true,
            han,
            trad: cjk,
            kana: false,
            hangul: false,
            arabic: false,
            symbol: false,
            other_lang: false,
        };
    }
    let mut i = info(family).unwrap_or_else(|| guess(family));
    if let Some(c) = crate::font_classes::known(family) {
        i.class = c;
    }
    if i.class == Class::Other && i.latin && !i.symbol {
        i.class = Class::LatinSans;
    }
    i
}

/// Folded under 其他语言和符号: symbol faces, and faces for another script.
fn folded(i: &crate::font_classes::Info) -> bool {
    i.symbol || i.other_lang
}

/// Within a section, Latin faces first.
fn rank(i: &crate::font_classes::Info) -> u8 {
    if i.latin { 0 } else { 1 }
}

/// 外观's font list. Without a search: the reset, 收藏, 最近使用 (5 at most),
/// then a section per class (`font_classes`) in the interface language's
/// order, the installed families and (文档字体) the downloadable fonts, then
/// 其他语言和符号 folded. A search lists every match, flat.
fn font_choices(term: &str, target: FontTarget, others: bool, cx: &App) -> Vec<Choice> {
    let downloads: Vec<&'static crate::font_downloads::Entry> = if target == FontTarget::Doc {
        crate::font_downloads::listed().collect()
    } else {
        vec![]
    };
    let p = prefs();
    arrange(
        term,
        others,
        &crate::fonts::families(cx),
        &downloads,
        &p.font_favorites,
        target.recent(&p),
    )
}

/// `font_choices` from its inputs.
fn arrange(
    term: &str,
    others: bool,
    families: &[String],
    downloads: &[&'static crate::font_downloads::Entry],
    favorites: &[String],
    recent: &[String],
) -> Vec<Choice> {
    use crate::font_downloads as fd;
    // installed families, minus those the download list holds
    let mut all: Vec<(String, Option<&'static fd::Entry>)> = families
        .iter()
        .filter(|f| !downloads.iter().any(|d| d.family.eq_ignore_ascii_case(f)))
        .map(|f| (f.clone(), None))
        .collect();
    all.extend(downloads.iter().map(|d| (d.family.clone(), Some(*d))));
    let name =
        |f: &str, d: Option<&fd::Entry>| d.map_or_else(|| f.to_string(), |d| d.name().to_string());
    let font = |f: &str, d: Option<&'static fd::Entry>, flat: bool| Choice::Font {
        family: f.to_string(),
        dl: d.map(|d| d.id.as_str()),
        flat,
    };
    let order = class_order();
    let sort_key = |(f, d): &(String, Option<&'static fd::Entry>)| {
        let i = font_info(f, *d);
        (
            order.iter().position(|c| *c == i.class),
            rank(&i),
            d.is_some(),
            crate::font_classes::known_rank(f),
            name(f, *d).to_lowercase(),
        )
    };
    let term = term.trim().to_lowercase();
    if !term.is_empty() {
        let mut hits: Vec<_> = all
            .into_iter()
            .filter(|(f, d)| {
                f.to_lowercase().contains(&term)
                    || d.is_some_and(|d| d.en.to_lowercase().contains(&term))
            })
            .collect();
        hits.sort_by_cached_key(sort_key);
        return hits.iter().map(|(f, d)| font(f, *d, true)).collect();
    }
    let find = |f: &String| all.iter().find(|(a, _)| a.eq_ignore_ascii_case(f)).cloned();
    let mut list = vec![Choice::Reset];
    for (label, picks) in [
        (tr("收藏", "Favorites"), favorites),
        (tr("最近使用", "Recent"), recent),
    ] {
        let rows: Vec<_> = picks.iter().filter_map(find).take(5).collect();
        if rows.is_empty() {
            continue;
        }
        list.push(Choice::Header(label.into()));
        list.extend(rows.iter().map(|(f, d)| font(f, *d, true)));
    }
    let (mut shown, mut hidden): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(f, d)| !folded(&font_info(f, *d)));
    shown.sort_by_cached_key(sort_key);
    hidden.sort_by_cached_key(|(f, _)| f.to_lowercase());
    let mut class = None;
    for (f, d) in &shown {
        let c = font_info(f, *d).class;
        if class != Some(c) {
            list.push(Choice::Header(c.label().into()));
            class = Some(c);
        }
        list.push(font(f, *d, false));
    }
    if !hidden.is_empty() {
        list.push(Choice::Others(hidden.len(), others));
        if others {
            list.extend(hidden.iter().map(|(f, d)| font(f, *d, true)));
        }
    }
    list
}

/// A row's sample text.
fn font_sample() -> &'static str {
    "The quick brown fox jumps"
}

/// A font row: its name (the interface's face), a sample in its own face
/// (下载后可预览 for a download not here yet), what it is (西文, 繁体为主 …,
/// 试用), then a check when in use, a download's size or progress, its
/// delete button, and the star that keeps it in 收藏.
/// `key` / `row` / `target`: what hovering previews and a click picks.
#[allow(clippy::too_many_arguments)]
fn font_row(
    family: &str,
    dl: Option<&'static str>,
    g: SharedString,
    focused: bool,
    current: &str,
    (key, row, target): (String, usize, FontTarget),
    cx: &mut Context<Workspace>,
) -> Div {
    use crate::font_downloads as fd;
    let e = dl.and_then(fd::entry);
    let small = |t: String| {
        div()
            .flex_none()
            .text_size(px(crate::design::geo().text_xs))
            .text_color(crate::design::color::muted_foreground())
            .child(t)
    };
    let tag = |t: &str| crate::design::Badge::new(t.to_string());
    let here = e.is_none_or(|e| {
        fd::on_disk(&e.id) || crate::fonts::installed(&e.family, cx) && !fd::registered(&e.id)
    });
    let drawable = e.is_none_or(|e| {
        crate::fonts::installed(&e.family, cx)
            || fd::fonts(&e.id).is_some() && fd::register(&e.id, cx.text_system())
    });
    let mut tags: Vec<&str> = vec![];
    if e.is_some_and(|e| e.trial) {
        tags.push(tr("试用", "Trial"));
    }
    let picked = family.eq_ignore_ascii_case(current);
    let status = match e {
        // Read from the cache, never downloaded: there is no progress to show.
        Some(e) if fd::pending(&e.id) => {
            small(tr("读取中…", "Loading…").to_string()).into_any_element()
        }
        Some(e) if !here => {
            let mb = e.size() as f64 / 1e6;
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(small(if mb < 10. {
                    format!("{mb:.1} MB")
                } else {
                    format!("{mb:.0} MB")
                }))
                .child(crate::design::icon(
                    "download",
                    14.,
                    crate::design::color::muted_foreground(),
                ))
                .into_any_element()
        }
        _ => div()
            .flex_none()
            .w(px(16.))
            .flex()
            .justify_center()
            .when(picked, |d| {
                d.child(crate::design::icon(
                    "check",
                    14.,
                    crate::design::color::foreground(),
                ))
            })
            .into_any_element(),
    };
    let fav = prefs()
        .font_favorites
        .iter()
        .any(|f| f.eq_ignore_ascii_case(family));
    let label: SharedString = e
        .map_or_else(|| family.to_string(), |e| e.name().to_string())
        .into();
    let delete_name = format!("Delete {label}");
    let star_name = if fav {
        format!("Remove {label} from favorites")
    } else {
        format!("Add {label} to favorites")
    };
    let sample = if drawable {
        div()
            .font_family(SharedString::from(family.to_string()))
            .text_color(crate::design::color::muted_foreground())
            .child(font_sample())
    } else {
        div()
            .text_color(crate::design::color::disabled())
            .child(tr("下载后可预览", "Preview after download"))
    };
    let (del, star) = (dl.map(str::to_string), family.to_string());
    let hover_key = key.clone();
    div()
        .w_full()
        .flex()
        .flex_col()
        .relative()
        .children(crate::devtools::row_probe(label.clone()))
        .child(
            MenuItem::new(g.clone())
                .selected(focused)
                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                    if *hovered {
                        w.preview_font(hover_key.clone(), row, cx)
                    }
                }))
                .on_click(
                    cx.listener(move |w, _, window, cx| {
                        w.pick_font(key.clone(), target, window, cx)
                    }),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(150.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(ui::ui_text(label)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(theme::ui_font()))
                        .child(sample),
                )
                .children(tags.into_iter().map(tag))
                .child(status)
                .when(
                    e.is_some_and(|e| fd::on_disk(&e.id) && !fd::pending(&e.id)),
                    |d| {
                        d.child(
                            div()
                                .relative()
                                .children(crate::devtools::anchor_probe(format!(
                                    "font-del-{}",
                                    del.clone().unwrap_or_default()
                                )))
                                .child(
                                    Button::ghost(SharedString::from(format!(
                                        "font-del-{}",
                                        del.clone().unwrap_or_default()
                                    )))
                                    .sized(ButtonSize::Xs)
                                    .icon("bin")
                                    .aria_label(delete_name)
                                    .on_click(cx.listener(move |w, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(id) = &del {
                                            w.delete_download(id, cx)
                                        }
                                    })),
                                ),
                        )
                    },
                )
                .child(
                    Button::ghost(SharedString::from(format!("{g}-star")))
                        .sized(ButtonSize::Xs)
                        .aria_label(star_name)
                        .child(crate::design::icon(
                            "star",
                            14.,
                            if fav {
                                crate::design::color::primary()
                            } else {
                                crate::design::color::disabled()
                            },
                        ))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            cx.stop_propagation();
                            w.toggle_favorite(&star, cx)
                        })),
                ),
        )
}

thread_local! {
    /// 正文字号's 自定义 was picked this session: its stepper shows though the size may be a preset's.
    static DOC_CUSTOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Bumped at each step of 正文字号's stepper, so only the last of a burst is written.
    static DOC_SIZE_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A segmented control, each segment `(id, i)`.
pub(crate) fn segmented(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + Clone + 'static,
    cx: &mut Context<Workspace>,
) -> Segmented {
    segmented_off(id, labels, selected, false, false, None, on, cx)
}

/// [`segmented`] whose segments report their bounds for scroll-into-view (the
/// Getting started card body).
pub(crate) fn segmented_tracked(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + Clone + 'static,
    cx: &mut Context<Workspace>,
) -> Segmented {
    segmented_off(id, labels, selected, false, true, None, on, cx)
}

/// A touch-height segmented control whose segments report their bounds for scroll-into-view.
pub(crate) fn segmented_touch_tracked(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    touch_h: f32,
    on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + Clone + 'static,
    cx: &mut Context<Workspace>,
) -> Segmented {
    segmented_off(id, labels, selected, false, true, Some(touch_h), on, cx)
}

/// A segmented control whose segments cannot be picked while `disabled` (Paper mode holding
/// Motion off, the dark style while the look is light).
fn segmented_off(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    disabled: bool,
    report: bool,
    seg_h: Option<f32>,
    on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + Clone + 'static,
    cx: &mut Context<Workspace>,
) -> Segmented {
    let g = crate::design::geo();
    let mut track = Segmented::new().named(id);
    if let Some(h) = seg_h {
        track = track.h(h + 2. * g.seg_pad);
    }
    track.children(labels.iter().enumerate().map(|(i, label)| {
        let on = on.clone();
        Segment::new((id, i), *label)
            .selected(i == selected)
            .disabled(disabled)
            .when(report, |s| s.report_bounds())
            .when_some(seg_h, |s, h| s.h(h))
            .on_click(cx.listener(move |w, _, _, cx| {
                if !disabled {
                    on(w, i, cx)
                }
            }))
    }))
}

/// A keyboard shortcut: its keys as `Kbd`s in a field, which a click puts in
/// recording (`recording`: focused, waiting for keys).
pub(crate) fn keycap(id: impl Into<ElementId>, key: &str, recording: bool) -> Field {
    keys_field(id, key, recording, tr("按下新的组合键…", "Press keys…"))
}

/// `keycap` with its own words while waiting for keys.
pub(crate) fn keys_field(
    id: impl Into<ElementId>,
    key: &str,
    recording: bool,
    waiting: &'static str,
) -> Field {
    let muted = |t: &str| {
        div()
            .text_color(crate::design::color::muted_foreground())
            .child(t.to_string())
            .into_any_element()
    };
    let body = if key.is_empty() {
        muted(if recording {
            waiting
        } else {
            tr("未设置", "Not set")
        })
    } else {
        crate::design::KbdGroup::new(crate::shortcuts::strokes(key)).into_any_element()
    };
    crate::design::focus::touch_target_close(Field::new(id))
        .sized(FieldSize::Sm)
        .focused(recording)
        .min_w(px(144.))
        .justify_center()
        .cursor_default()
        .child(body)
}

/// A small text button (恢复默认 …): a ghost button.
pub(crate) fn link_button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::ghost(id).label(label)
}

/// A row's button: an outline one at the panel size.
pub(crate) fn button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::outline(id).sized(ButtonSize::Sm).label(label)
}

// ---- theme preview

/// Preview scale against the real document. GPUI clips to rectangles (its
/// masks have no radius), so the page rounds its own bottom corners to the
/// group's (`SAMPLE_RADIUS`) instead of being clipped.
const PAGE_S: f32 = 0.9;
/// The settings group's radius (the card's).
const SAMPLE_RADIUS: f32 = crate::design::G.card_r;

/// 外观's sample page: a document with most of what a theme styles (headings,
/// long paragraphs with bold and italics, mixed Chinese and Latin text, lists,
/// a task, quote, callout, table, divider, highlighted code), at scale `s`.
fn sample_page(t: &themes::Theme, s: f32) -> Div {
    let st = t.style;
    let sc = |v: f32| px((v * s).max(0.5));
    let text = st.color("page.color").unwrap_or_else(|| st.token("text"));
    // 正文字号 too, by the same ratio as the note (themes::doc_len).
    let dl = |n: f32| themes::doc_len_in(st, n);
    let (body, line) = (dl(st.num("page.size")), dl(st.num("page.line")));
    // 文档字体 follows into the sample: what the page shows is what the note looks like.
    let (font, mono): (SharedString, SharedString) = (
        themes::doc_font_in(st, "page.font").into(),
        st.font("pre.font").into(),
    );
    let gap = sc(st.num("p.gap")).clamp(px(4.), px(9.));
    let p = |c: Div| c.text_size(sc(body)).line_height(sc(line));
    let heading = |l: u8, s: &'static str| {
        let h = format!("h{l}");
        div()
            .font_family(themes::doc_font_in(st, &format!("{h}.font")))
            .text_size(sc(dl(st.num(&format!("{h}.size")))))
            .line_height(sc(dl(st.num(&format!("{h}.line")))))
            .font_weight(FontWeight(st.num(&format!("{h}.weight"))))
            .text_color(st.color(&format!("{h}.color")).unwrap_or(text))
            .child(s)
    };
    let link = st.color("a.color").unwrap_or(text);
    let chip = |s: &'static str| {
        div()
            .px(sc(st.num("code.pad")).max(px(2.)))
            .rounded(sc(st.num("code.radius")))
            .bg(st.color("code.bg").unwrap_or_else(|| st.token("code_chip")))
            .border_1()
            .border_color(
                st.color("code.border")
                    .unwrap_or_else(|| st.token("code_chip_border")),
            )
            .font_family(mono.clone())
            .text_color(st.color("code.color").unwrap_or(text))
            .child(s)
    };
    // a piece of the first paragraph wraps inside itself when it is wider than the page
    let piece = |s: &'static str| div().min_w_0().child(s);
    let para = p(div().flex().flex_wrap().items_center())
        .child(piece(tr("Delupad 是一款", "Delupad is a ")))
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight(st.num("strong.weight")))
                .text_color(st.color("strong.color").unwrap_or(text))
                .child(tr("安静的本地笔记应用", "writing app")),
        )
        .child(piece(tr("，", ", ")))
        .child(piece(tr(
            "文档就是电脑上的文件。",
            "your notes are files. ",
        )))
        .child(piece(tr("输入 ", "Type ")))
        .child(chip("/"))
        .child(piece(tr(" 插入内容，", " to insert, ")))
        .child(piece(tr("详见", "see ")))
        // The full stop rides with the link, so it never wraps alone.
        .child(
            div()
                .flex()
                .child(
                    div()
                        .text_color(link)
                        .when(st.flag("a.underline"), |d| d.underline())
                        .child(tr("写作基础", "Writing basics")),
                )
                .child(tr("。", ".")),
        );
    // Long paragraphs wrap as one text (pieces in a flex row would break only
    // between pieces); `strong` and `em` are spans of it.
    let strong_c = st.color("strong.color").unwrap_or(text);
    let prose = |t: &'static str, strong: &'static str, em: &'static str| {
        let mut marks = vec![];
        if let Some(i) = t.find(strong).filter(|_| !strong.is_empty()) {
            marks.push((
                i..i + strong.len(),
                HighlightStyle {
                    font_weight: Some(FontWeight(st.num("strong.weight"))),
                    color: Some(strong_c),
                    ..Default::default()
                },
            ));
        }
        if let Some(i) = t.find(em).filter(|_| !em.is_empty()) {
            marks.push((
                i..i + em.len(),
                HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
            ));
        }
        marks.sort_by_key(|m| m.0.start);
        p(div()).child(StyledText::new(t).with_highlights(marks))
    };
    let long = prose(
        tr(
            "好的阅读字体让长文不累眼：字距匀称，标点端正，笔画在小字号下依然清楚。正文用文档字体排版，标题跟着一起变；代码块仍然用主题的等宽字体，不受影响。写得久了你会发现，安静的页面最适合思考，也最适合把一件事慢慢想清楚。",
            "A good reading face keeps long text easy on the eyes: even spacing, upright punctuation, strokes that stay clear at small sizes. Body text uses the document font and headings follow; code blocks keep the theme's monospace face. Write for a while and you'll find a clear page is the best place to think a thing through.",
        ),
        tr("文档字体", "document font"),
        tr(
            "代码块仍然用主题的等宽字体",
            "code blocks keep the theme's monospace face",
        ),
    );
    let mixed = prose(
        tr(
            "笔记存成 Markdown（.md）和 DocxXML 文件，同步交给 iCloud、Git 或 Syncthing。中文与 English 混排时，引号写作“这样”，书名写作《瓦尔登湖》（Walden, 1854），数字 0123456789 也排得整齐。",
            "Notes are stored as Markdown (.md) and DocxXML files; syncing is left to iCloud, Git or Syncthing. Mixed text keeps its own punctuation: “quotes”, (parentheses) and Walden (1854), and the figures 0123456789 line up.",
        ),
        "",
        tr("Walden, 1854", "Walden"),
    );
    let indent = sc(st.num("list.indent")).max(px(10.));
    // a row's marker sits on its first line; the words take the rest of the row and wrap there
    let marker = |m: Div| {
        div()
            .flex_none()
            .w(indent)
            .h(sc(line))
            .flex()
            .items_center()
            .justify_center()
            .child(m)
    };
    let item = |c: Div| p(c.flex_1().min_w_0());
    let bullet_c = st.color("bullet.color").unwrap_or(text);
    let bullet = |s: &'static str| {
        div()
            .flex()
            .child(marker(
                div().size(sc(6.).max(px(3.))).rounded_full().bg(bullet_c),
            ))
            .child(item(div()).child(s))
    };
    let num_c = st.color("number.color").unwrap_or(text);
    let number = |n: &'static str, s: &'static str| {
        div()
            .flex()
            .child(marker(p(div()).text_color(num_c).child(n)))
            .child(item(div()).child(s))
    };
    let task_size = st.num("task.size");
    let task = |done: bool, label: &'static str| {
        div()
            .flex()
            .child(marker(
                div()
                    .size(sc(task_size))
                    .rounded(sc(st.num("task.radius")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(done, |d| {
                        d.bg(st
                            .color("task.checked")
                            .unwrap_or_else(|| st.token("primary")))
                            .child(ui::icon(
                                "todo-check",
                                (task_size * s * 0.75).round(),
                                st.color("task.check").unwrap_or_else(gpui::white),
                            ))
                    })
                    .when(!done, |d| {
                        d.border_1().border_color(
                            st.color("task.border")
                                .unwrap_or_else(|| st.token("todo_box")),
                        )
                    }),
            ))
            .child(item(div()).child(label).when(done, |d| {
                d.text_color(
                    st.color("done.color")
                        .unwrap_or_else(|| st.token("todo_done")),
                )
                .when(st.flag("done.strike"), |d| d.line_through())
            }))
    };
    let quote = div()
        .flex()
        .gap(sc((st.num("quote.indent") - st.num("quote.bar")).max(4.)))
        .child(
            div()
                .flex_none()
                .w(sc(st.num("quote.bar")).max(px(1.)))
                .rounded(px(1.))
                .bg(st
                    .color("quote.bar-color")
                    .unwrap_or_else(|| st.token("quote_bar"))),
        )
        .child(
            item(div())
                .text_color(st.color("quote.color").unwrap_or(text))
                .when(st.flag("quote.italic"), |d| d.italic())
                .child(tr(
                    "每一篇指南都是用 Delupad 写成的，放心修改。",
                    "Every guide is written in Delupad. Edit them freely.",
                )),
        );
    let callout = div()
        .debug_selector(|| "settings-callout".into())
        .px(sc(st.num("callout.pad-x")))
        .py(sc(st.num("callout.pad-y")))
        .rounded(sc(st.num("callout.radius")))
        .bg(crate::theme::Theme::callout_fill())
        // The text is a column that takes the callout's width, so it wraps inside it: as two
        // text runs on one flex row its longest line was laid out at full width and clipped at
        // the window's edge (QA 58). The editor's own callout keeps the same shape.
        .child(
            p(div().flex().gap(px(6.)))
                // the editor's own: a plain callout's well and its "!" tile (editor/render.rs)
                .child(
                    div()
                        .debug_selector(|| "settings-callout-tile".into())
                        .flex_none()
                        .size(sc(24.))
                        .rounded(sc(4.))
                        .bg(crate::theme::Theme::callout_glyph())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(sc(20.))
                        .line_height(sc(24.))
                        .child("!"),
                )
                .child(
                    div()
                        .debug_selector(|| "settings-callout-text".into())
                        .flex_1()
                        .min_w_0()
                        .child(tr(
                            "一边读一边动手试，记得最快。",
                            "Try things as you read; it sticks faster.",
                        )),
                ),
        );
    let line_c = st
        .color("table.line")
        .unwrap_or_else(|| st.token("table_line"));
    let cell = |s: &'static str, head: bool| {
        div()
            .flex_1()
            .min_w_0()
            .px(px(6.))
            .py(px(3.))
            .when(head, |d| {
                d.bg(st
                    .color("th.bg")
                    .unwrap_or_else(|| st.token("table_header")))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .child(s)
    };
    let row = |a: &'static str, b: &'static str, head: bool, last: bool| {
        div()
            .flex()
            .when(!last, |d| d.border_b_1().border_color(line_c))
            .child(cell(a, head).border_r_1().border_color(line_c))
            .child(cell(b, head))
    };
    let table = div()
        .w_full()
        .rounded(sc(st.num("table.radius")))
        .border_1()
        .border_color(line_c)
        .overflow_hidden()
        .text_size(sc(dl(st.num("table.size"))))
        .line_height(sc(dl(st.num("table.line-height"))))
        .child(row(tr("按键", "Keys"), tr("作用", "Does"), true, false))
        .child(row(
            crate::shortcuts::keys("⌘ N"),
            tr("新建文档", "New note"),
            false,
            false,
        ))
        .child(row(
            crate::shortcuts::keys("⌘ K"),
            tr("搜索所有文档", "Search notes"),
            false,
            true,
        ));
    let (hr_c, hr_w) = (
        st.color("hr.color")
            .unwrap_or_else(|| st.token("separator_dots")),
        (st.num("hr.width") * s).max(0.6),
    );
    // Painted to the column's width: a row of fixed-size dots would set the
    // column's minimum width and squeeze its neighbour.
    let hr_style = st.line("hr.style");
    let hr = canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let (step, dash) = match hr_style {
                themes::LineStyle::Solid => {
                    return window.paint_quad(fill(
                        Bounds::new(b.origin, size(b.size.width, px(hr_w))),
                        hr_c,
                    ));
                }
                themes::LineStyle::Dashed => (8., 4.),
                themes::LineStyle::Dotted => (hr_w + 2.5, hr_w),
            };
            let mut x = 0.;
            while x + dash <= f32::from(b.size.width) {
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(b.origin.x + px(x), b.origin.y),
                            size(px(dash), px(hr_w)),
                        ),
                        hr_c,
                    )
                    .corner_radii(px(
                        if hr_style == themes::LineStyle::Dotted {
                            hr_w / 2.
                        } else {
                            0.
                        },
                    )),
                );
                x += step;
            }
        },
    )
    .w_full()
    .h(px(hr_w));
    let syn = |k: &str| st.color(&format!("syntax.{k}")).unwrap_or(text);
    let tok = |s: &'static str, c: Hsla| div().min_w_0().text_color(c).child(s);
    let code_line = |n: &'static str, parts: Vec<Div>| {
        div()
            .flex()
            .when(st.flag("pre.numbers"), |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .mr(px(8.))
                        .text_color(
                            st.color("pre.number-color")
                                .unwrap_or_else(|| st.token("code_line_number")),
                        )
                        .child(n),
                )
            })
            // a line longer than the sample wraps under its own start
            .child(div().flex_1().min_w_0().flex().flex_wrap().children(parts))
    };
    let code = div()
        .w_full()
        .overflow_hidden()
        .px(px(10.))
        .py(px(7.))
        .rounded(sc(st.num("pre.radius")))
        .bg(st.color("pre.bg").unwrap_or_else(|| st.token("code_bg")))
        .border_1()
        .border_color(
            st.color("pre.border")
                .unwrap_or_else(|| st.token("code_border")),
        )
        .font_family(mono.clone())
        .text_size(sc(dl(st.num("pre.size"))))
        .line_height(sc(dl(st.num("pre.line"))))
        .text_color(
            st.color("pre.color")
                .unwrap_or_else(|| st.token("code_text")),
        )
        .child(code_line(
            "1",
            vec![
                tok("# ", syn("comment")),
                tok(tr("备份文档库", "back up your notes"), syn("comment")),
            ],
        ))
        .child(code_line(
            "2",
            vec![
                tok("cd ", syn("function")),
                tok("~/Documents ", text),
                tok("&& ", syn("keyword")),
                tok("tar ", syn("function")),
                tok("-czf ", syn("attr")),
                tok("\"Delu.tar.gz\" ", syn("string")),
                tok("\"Delu Notes\"", syn("string")),
            ],
        ))
        .child(code_line(
            "3",
            vec![
                tok("echo ", syn("function")),
                tok("\"done\"", syn("string")),
            ],
        ));
    // One column, like a page: a centred text column (the theme's width, scaled,
    // up to 880 so a wide frame isn't mostly margin) whose bottom fades into
    // the paper. Blocks come in the order the 开始指南 itself uses.
    let paper = st.color("page.bg").unwrap_or_else(|| st.token("bg_body"));
    // Its own bottom corners too: nothing clips it to the page's radius.
    let fade = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(56.))
        .rounded_b(px(SAMPLE_RADIUS))
        .bg(linear_gradient(
            180.,
            linear_color_stop(paper.opacity(0.), 0.),
            linear_color_stop(paper, 1.),
        ));
    // items_start: a column stretched to the frame would shrink its blocks to fit.
    div()
        .relative()
        .size_full()
        .flex()
        .justify_center()
        .items_start()
        .bg(paper)
        .rounded_b(px(SAMPLE_RADIUS))
        .font_family(font)
        .text_color(text)
        .overflow_hidden()
        // min_w_0: the column follows the frame, not its widest unbreakable line.
        .child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .max_w((sc(st.num("page.width")) * 1.5).min(px(880.)))
                // a phone's own page margin
                .px(px(
                    if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
                    {
                        20.
                    } else {
                        40.
                    },
                ))
                .pt(px(28.))
                .flex()
                .flex_col()
                .gap(gap)
                .child(
                    div()
                        .text_size(sc(dl(st.num("title.size"))))
                        .line_height(sc(dl(st.num("title.size")) * 1.25))
                        .font_weight(FontWeight(st.num("title.weight")))
                        .font_family(SharedString::from(themes::doc_font_in(st, "title.font")))
                        .text_color(st.color("title.color").unwrap_or(text))
                        .child(tr("开始指南", "Getting started")),
                )
                .child(para)
                .child(long)
                .child(callout)
                .child(heading(1, tr("五分钟上手", "Five minutes")))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(task(true, tr("打开这份指南", "Open this guide")))
                        .child(task(
                            false,
                            crate::shortcuts::keys(tr(
                                "按 ⌘ N 新建一篇文档",
                                "Press ⌘ N for a new note",
                            )),
                        )),
                )
                .child(heading(2, tr("三种输入方式", "Three ways to write")))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(bullet(tr(
                            "斜杠菜单：输入 / 插入任意内容块",
                            "Slash menu: type / to insert any block",
                        )))
                        .child(bullet(tr(
                            "Markdown：# 加空格变标题",
                            "Markdown: # and a space make a heading",
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(number(
                            "1.",
                            tr("先读「写作基础」", "Read Writing basics first"),
                        ))
                        .child(number("2.", tr("再看「内容块」", "Then Content blocks"))),
                )
                .child(quote)
                .child(heading(2, tr("中英混排", "Mixed scripts")))
                .child(mixed)
                .child(heading(3, tr("最常用的快捷键", "Shortcuts to know")))
                .child(table)
                .child(div().w_full().py(px(2.)).child(hr))
                .child(code),
        )
        .child(fade)
}

fn badge(t: &themes::Theme) -> Option<&'static str> {
    if t.customized() {
        Some(tr("已修改", "Edited"))
    } else if t.bundled.is_none() {
        Some(tr("自定义", "Custom"))
    } else {
        None
    }
}

/// A pop-up button: a select showing the current choice, open while its menu is.
fn popup_button(id: impl Into<ElementId>, label: impl Into<SharedString>, open: bool) -> Field {
    Field::select(id)
        .sized(FieldSize::Sm)
        .max_w(px(220.))
        .open(open)
        .child(div().min_w_0().truncate().child(ui::ui_text(label.into())))
}

pub(crate) fn apply_theme(w: &mut Workspace, id: String, cx: &mut Context<Workspace>) {
    let feishu = themes::themes()
        .iter()
        .find(|t| t.id == id)
        .is_some_and(|t| t.style.feishu);
    w.theme_menu = None;
    w.set_pref(
        move |p| {
            p.theme = id;
            p.feishu = feishu;
        },
        cx,
    )
}

impl Workspace {
    /// A compact theme list; applying a choice updates the page preview below.
    pub(crate) fn render_theme_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // stays drawn for its exit (design/motion.md, "Slash menu and menus")
        let (data, exit) = crate::design::menu::show_while_leaving(
            &self.theme_menu_last,
            self.theme_menu.as_ref(),
            "theme-menu",
            window,
        );
        let focused = data?;
        if self.view != View::Settings || self.settings_page != Page::Appearance {
            return None;
        }
        let b = self.theme_anchor.get()?;
        crate::design::menu::while_leaving(exit, || {
            let current = prefs().theme_id();
            let list = themes::themes();
            let rows: Vec<AnyElement> = list
                .iter()
                .map(|t| {
                    let g = SharedString::from(format!("theme-opt-{}", t.id));
                    let (id, hover_id) = (t.id.clone(), t.id.clone());
                    MenuItem::new(g)
                        .label(t.name().to_string())
                        .selected(t.id == focused)
                        .children(badge(t).map(|b| crate::design::Badge::new(label(b))))
                        .checked(t.id == current)
                        .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                            if *hovered && w.theme_menu.as_ref() != Some(&hover_id) {
                                w.theme_menu = Some(hover_id.clone());
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |w, _, _, cx| apply_theme(w, id.clone(), cx)))
                        .into_any_element()
                })
                .collect();
            drop(list);
            let anchor = self.theme_anchor.clone();
            let menu = Popover::new("theme-menu")
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                    w.theme_menu = None;
                    cx.notify();
                }))
                // ↑ ↓ preview along the list, ↩ applies
                .handles({
                    let ws = cx.entity().downgrade();
                    move |stroke, window, cx| {
                        ws.update(cx, |w, cx| {
                            let used = w.theme_menu_key(&stroke.key, cx);
                            if used {
                                crate::app::press_list_key(cx, window, &stroke.key);
                            }
                            used
                        })
                        .unwrap_or(false)
                    }
                })
                // a press on the button itself: its click closes the menu
                .dismiss(
                    &[anchor.get()],
                    crate::docmenu::on_ws(cx, |w, cx| {
                        w.theme_menu = None;
                        cx.notify();
                    }),
                )
                .child({
                    let h = crate::design::scroll::handle("theme-menu-list");
                    crate::design::scroll::make_room(
                        div()
                            .debug_selector(|| "theme-menu".into())
                            .id("theme-menu-list")
                            .w(px(220.))
                            .max_h(px(302.))
                            .overflow_y_scroll()
                            .track_scroll(&h)
                            .py(px(menu::PAD))
                            .flex()
                            .flex_col(),
                        "theme-menu-list",
                        menu::PAD,
                    )
                    .children(rows)
                    .child(crate::design::scroll::bar(
                        "theme-menu-list",
                        &h,
                        crate::design::geo().menu_r,
                    ))
                });
            Some(
                deferred(
                    {
                        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                        anchored().anchor(corner).position(pos)
                    }
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu),
                )
                .with_priority(2)
                .into_any_element(),
            )
        })
    }

    /// A choice as a dropdown button, like 界面语言's: the picked label, a menu of the rest.
    fn select<L: Into<SharedString>>(
        &self,
        id: &'static str,
        labels: Vec<L>,
        selected: usize,
        on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + 'static,
        cx: &mut Context<Self>,
    ) -> Field {
        let labels: Vec<SharedString> = labels.into_iter().map(Into::into).collect();
        let open = self.pref_menu.as_ref().is_some_and(|m| m.id == id);
        let anchors = self.pref_anchors.clone();
        let on: std::rc::Rc<dyn Fn(&mut Workspace, usize, &mut Context<Workspace>)> =
            std::rc::Rc::new(on);
        popup_button(id, labels.get(selected).cloned().unwrap_or_default(), open)
            .child(
                canvas(
                    move |b, _, _| {
                        anchors.borrow_mut().insert(id, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .relative()
            .on_click(cx.listener(move |w, _, _, cx| {
                let open = w.pref_menu.as_ref().is_some_and(|m| m.id == id);
                w.pref_menu = (!open).then(|| PrefMenu {
                    id,
                    labels: labels.clone(),
                    selected,
                    focused: selected,
                    on: on.clone(),
                });
                cx.notify();
            }))
    }

    pub(crate) fn render_pref_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // stays drawn for its exit (design/motion.md, "Slash menu and menus")
        let (data, exit) = crate::design::menu::show_while_leaving(
            &self.pref_menu_last,
            self.pref_menu.as_ref(),
            "pref-menu",
            window,
        );
        let m = data?;
        if self.view != View::Settings || !matches!(self.settings_page, Page::General) {
            return None;
        }
        let b = *self.pref_anchors.borrow().get(m.id)?;
        crate::design::menu::while_leaving(exit, || {
            let rows = m
                .labels
                .iter()
                .enumerate()
                .map(|(i, label)| {
                    let g = SharedString::from(format!("{}-opt-{i}", m.id));
                    MenuItem::new(g)
                        .label(self::label(label))
                        .selected(i == m.focused)
                        .checked(i == m.selected)
                        .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                            if *hovered
                                && let Some(m) = &mut w.pref_menu
                                && m.focused != i
                            {
                                m.focused = i;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |w, _, _, cx| w.pick_pref(i, cx)))
                })
                .collect::<Vec<_>>();
            let anchors = self.pref_anchors.clone();
            let id = m.id;
            let menu = Popover::new("pref-menu")
                .menu()
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                    w.pref_menu = None;
                    cx.notify();
                }))
                .handles({
                    let ws = cx.entity().downgrade();
                    move |stroke, window, cx| {
                        ws.update(cx, |w, cx| {
                            let used = w.pref_menu_key(&stroke.key, cx);
                            if used {
                                crate::app::press_list_key(cx, window, &stroke.key);
                            }
                            used
                        })
                        .unwrap_or(false)
                    }
                })
                .w(px(crate::design::menu_w::SM))
                .dismiss(
                    &[anchors.borrow().get(id).copied()],
                    crate::docmenu::on_ws(cx, |w, cx| {
                        w.pref_menu = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .debug_selector(|| "pref-menu".into())
                        .w_full()
                        .flex()
                        .flex_col()
                        .children(rows),
                );
            {
                let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                Some(
                    deferred(
                        anchored()
                            .anchor(corner)
                            .position(pos)
                            .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                            .child(menu.fit(crate::design::room(pos, corner))),
                    )
                    .with_priority(2)
                    .into_any_element(),
                )
            }
        })
    }

    fn pick_pref(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(m) = self.pref_menu.take() else {
            return;
        };
        (m.on)(self, i, cx);
        cx.notify();
    }

    /// 外观 › 文档字体 / 界面字体: open (or close) the font list, its search
    /// field focused.
    pub(crate) fn toggle_font_menu(
        &mut self,
        target: FontTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // while it is only fading, a press on its button opens it again rather than closing air
        if self.font_menu_open() {
            self.close_font_menu(cx);
            return;
        }
        crate::font_classes::scan(cx);
        // downloaded fonts this run hasn't loaded: their samples need them
        if target == FontTarget::Doc {
            for e in crate::font_downloads::listed() {
                if crate::font_downloads::on_disk(&e.id)
                    && crate::font_downloads::fonts(&e.id).is_none()
                {
                    crate::font_downloads::want(&e.id);
                }
            }
        }
        let field = cx.new(|cx| TextField::new(tr("搜索字体", "Search fonts"), cx));
        // Typing re-filters the list; the keys walk it (the field stops the
        // window's own key handling, so the events come from here).
        let sub = cx.subscribe_in(&field, window, |w, _, ev: &TextFieldEvent, window, cx| {
            match ev {
                TextFieldEvent::Changed => {
                    if let Some(m) = &mut w.font_menu {
                        m.focused = None;
                        m.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                }
                TextFieldEvent::Down | TextFieldEvent::Up => {
                    w.move_font_focus(*ev == TextFieldEvent::Down, cx)
                }
                TextFieldEvent::Submit => w.pick_focused_font(window, cx),
                TextFieldEvent::Cancel => w.close_font_menu(cx),
                _ => {}
            }
            cx.notify();
        });
        // Open on the family in use.
        let scroll = UniformListScrollHandle::new();
        let current = target.current();
        if let Some(i) = font_choices("", target, false, cx).iter().position(|c| matches!(c, Choice::Font { family, flat: false, .. } if family.eq_ignore_ascii_case(&current))) { scroll.scroll_to_item(i, ScrollStrategy::Center); }
        self.font_menu = Some(FontMenu {
            field,
            target,
            focused: None,
            others: false,
            previewing: None,
            preview_task: None,
            scroll,
            _sub: sub,
        });
        // opened again while the last one was fading: it is open now
        self.font_menu_closing = false;
        cx.notify();
    }

    /// Whether the font list is open: it is closed the moment it starts fading, though its state
    /// is kept for the exit (a trigger opens it again, it does not close air).
    pub(crate) fn font_menu_open(&self) -> bool {
        self.font_menu.is_some() && !self.font_menu_closing
    }

    /// Closes the font list without picking: a font shown for the moment
    /// gives way to the saved one again.
    pub(crate) fn close_font_menu(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.font_menu.as_ref() else {
            return;
        };
        // the list stays drawn for its exit, so its state is kept until the presence says it is
        // gone (`render_font_menu` clears it then); only the preview goes back at once
        let (target, previewing) = (m.target, m.previewing.is_some());
        self.font_menu_closing = true;
        if previewing {
            self.show_font(target, None, cx);
        }
        cx.notify();
    }

    /// The page in `family` for now (None: the saved choice again), without
    /// saving it.
    fn show_font(&mut self, target: FontTarget, family: Option<&str>, cx: &mut Context<Self>) {
        let p = prefs();
        let family = family.unwrap_or(match target {
            FontTarget::Doc => &p.doc_family,
            FontTarget::Ui => &p.ui_family,
        });
        crate::fonts::probe(family, cx);
        match target {
            FontTarget::Doc => themes::set_doc_font(family),
            FontTarget::Ui => theme::set_ui_family(family),
        }
        refresh_all(self, cx);
    }

    /// The pointer or the arrows on a row: the page takes that font after a
    /// short pause (walking the list doesn't relayout the note at every row);
    /// a download not here yet isn't previewed.
    fn preview_font(&mut self, key: String, row: usize, cx: &mut Context<Self>) {
        let Some(m) = &mut self.font_menu else { return };
        if m.focused == Some(row) && m.preview_task.is_some() {
            return;
        }
        m.focused = Some(row);
        let target = m.target;
        m.preview_task = Some(cx.spawn(async move |w, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(140))
                .await;
            let _ = w.update(cx, |w, cx| {
                let Some(family) = key_family(&key, cx) else {
                    return;
                };
                let Some(m) = &mut w.font_menu else { return };
                if m.previewing.as_deref() == Some(family.as_str()) {
                    return;
                }
                m.previewing = Some(family.clone());
                w.show_font(target, Some(&family), cx);
            });
        }));
        cx.notify();
    }

    /// The font list under its button: a search field, then the rows
    /// (`font_choices`), each font drawing a sample in its own face.
    pub(crate) fn render_font_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // the state is kept for the exit; the list is not open the moment it starts closing
        let open = self.font_menu_open();
        let pres = crate::design::motion::presence("font-menu", 0, open, window);
        if !pres.shown() {
            self.font_menu = None;
            self.font_menu_closing = false;
            return None;
        }
        if self.view != View::Settings || self.settings_page != Page::Appearance {
            // the page is leaving or changing: its own exit carries the menu away with it
            self.font_menu = None;
            self.font_menu_closing = false;
            return None;
        }
        let menu = self.font_menu.as_ref()?;
        let b = *self.font_anchors.borrow().get(menu.target.key())?;
        crate::design::menu::while_leaving(pres.leaving(), || {
            let target = menu.target;
            let current = target.current();
            let choices = std::rc::Rc::new(font_choices(
                &menu.field.read(cx).text,
                target,
                menu.others,
                cx,
            ));
            let n = choices.len();
            let focused = menu.focused;
            let list = if n == 0 {
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(theme::ui_font_small()))
                    .line_height(px(theme::ui_font_small() + 5.))
                    .text_color(Theme::text_caption())
                    .child(tr("没有匹配的字体", "No matching font"))
                    .into_any_element()
            } else {
                // the rows keep the menu's 4 from the side: while the list scrolls, the shared scrollbar's lane beside them
                crate::design::scroll::make_room(uniform_list("font-list", n, cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| {
                    let g = SharedString::from(format!("font-{}-{i}", target.key()));
                    match &choices[i] {
                        // a virtual list's rows are all one height
                        Choice::Header(label) => MenuLabel::new(label.clone()).h(px(menu::row_h())).into_any_element(),
                        Choice::Others(count, open) => {
                            let open = *open;
                            div().w_full().flex().flex_col().child(MenuItem::new(g.clone()).icon(if open { "chevron-down" } else { "chevron-right" })
                                .child(div().flex_1().text_color(crate::design::color::muted_foreground()).child(crate::localized_format!("其他语言和符号（{}）", "Other scripts and symbols ({})", count)))
                                .on_click(cx.listener(move |w, _, _, cx| { if let Some(m) = &mut w.font_menu { m.others = !open; m.focused = None; } cx.notify(); }))).into_any_element()
                        }
                        Choice::Reset => {
                            let picked = current.is_empty();
                            // A virtual list's rows don't stretch on their own.
                            div().w_full().flex().flex_col().child(MenuItem::new(g.clone()).selected(focused == Some(i)).label(target.reset_label()).checked(picked)
                                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered { w.preview_font(String::new(), i, cx) }))
                                .on_click(cx.listener(move |w, _, window, cx| w.pick_font(String::new(), target, window, cx)))).into_any_element()
                        }
                        c @ Choice::Font { family, dl, .. } => font_row(family, *dl, g, focused == Some(i), &current, (c.key().unwrap_or_default(), i, target), cx).into_any_element(),
                    }
                }).collect()
            }))
            .track_scroll(&menu.scroll)
            .h(px((n as f32 * menu::row_h()).min(420.))), "font-list", menu::PAD)
            .into_any_element()
            };
            let bar_handle = menu.scroll.0.borrow().base_handle.clone();
            let anchors = self.font_anchors.clone();
            let key = target.key();
            // The list's column is 460 wide on a desktop; a phone is narrower than that (390 at the
            // design's width), and the popover hung from the field's right edge ran off the window
            // and clipped its samples (QA 58). Keep it inside the window's margins; `hang` and
            // `snap_to_window_with_margin` then have room to place it.
            let width = (f32::from(crate::window_frame::content(window).size.width)
                - 2. * crate::design::menu::EDGE)
                .min(460.);
            let popup = Popover::new("font-menu")
                .flex()
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| w.close_font_menu(cx)))
                .entry(menu.field.read(cx).focus_handle(cx))
                // a press on the button itself: its click closes the list
                .dismiss(
                    &[anchors.borrow().get(key).copied()],
                    crate::docmenu::on_ws(cx, |w, cx| w.close_font_menu(cx)),
                )
                .child(
                    div()
                        .debug_selector(|| "font-menu".into())
                        .w(px(width))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .debug_selector(|| "font-menu-search".into())
                                .p(px(menu::PAD))
                                .child(
                                    Field::new("font-search")
                                        .sized(FieldSize::Sm)
                                        .child(crate::design::icon(
                                            "search",
                                            14.,
                                            crate::design::color::muted_foreground(),
                                        ))
                                        .child(div().flex_1().min_w_0().child(menu.field.clone())),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .pb(px(menu::PAD))
                                .child(list)
                                // its bottom end clear of the popover's corner, which is the menu's padding below it
                                .when(n > 0, |d| {
                                    d.child(crate::design::scroll::bar_corners(
                                        "font-list",
                                        &bar_handle,
                                        0.,
                                        (crate::design::geo().menu_r - menu::PAD).max(0.),
                                    ))
                                }),
                        ),
                );
            Some(
                deferred(
                    {
                        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                        anchored().anchor(corner).position(pos)
                    }
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(popup),
                )
                .with_priority(2)
                .into_any_element(),
            )
        })
    }

    /// A row picked (its key): saved, and kept in 最近使用.
    fn pick_font(
        &mut self,
        family: String,
        target: FontTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = family.strip_prefix(DOWNLOAD) {
            return self.pick_download(id, window, cx);
        }
        // the list stays drawn for its exit; the choice and the preview change now
        let previewed = self
            .font_menu
            .as_ref()
            .is_some_and(|m| m.previewing.is_some());
        self.font_menu_closing = true;
        window.focus(&self.focus, cx);
        let recent = family.clone();
        self.set_pref(
            move |p| {
                let list = match target {
                    FontTarget::Doc => &mut p.recent_doc_fonts,
                    FontTarget::Ui => &mut p.recent_ui_fonts,
                };
                if !recent.is_empty() {
                    list.retain(|f| !f.eq_ignore_ascii_case(&recent));
                    list.insert(0, recent.clone());
                    list.truncate(5);
                }
                match target {
                    FontTarget::Doc => p.doc_family = family,
                    FontTarget::Ui => p.ui_family = family,
                }
            },
            cx,
        );
        // a preview of another family than the one saved now
        if previewed {
            self.show_font(target, None, cx);
        }
    }

    /// A row's star: in or out of 收藏 (both lists share it).
    fn toggle_favorite(&mut self, family: &str, cx: &mut Context<Self>) {
        let family = family.to_string();
        self.set_pref(
            move |p| {
                if p.font_favorites
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&family))
                {
                    p.font_favorites
                        .retain(|f| !f.eq_ignore_ascii_case(&family));
                } else {
                    p.font_favorites.insert(0, family);
                }
            },
            cx,
        );
    }

    /// ↑ / ↓ in the font list: from the row in focus (first press: the
    /// family in use) to the next row that is a choice; the page previews it.
    fn move_font_focus(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(menu) = &self.font_menu else { return };
        let choices = font_choices(&menu.field.read(cx).text, menu.target, menu.others, cx);
        let rows: Vec<(usize, String)> = choices
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.key().map(|k| (i, k)))
            .collect();
        if rows.is_empty() {
            return;
        }
        let current = menu.target.current();
        let at = match menu.focused {
            Some(r) => rows.iter().position(|(i, _)| *i == r),
            None => rows.iter().position(|(i, k)| {
                !k.is_empty()
                    && k.eq_ignore_ascii_case(&current)
                    && matches!(choices[*i], Choice::Font { flat: false, .. })
            }),
        };
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(i), true) => (i + 1).min(rows.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        let (row, key) = rows[next].clone();
        if let Some(m) = &mut self.font_menu {
            m.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.preview_font(key, row, cx);
    }

    /// ↩ in the font list: the row in focus, else the first choice.
    fn pick_focused_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.font_menu.as_ref().and_then(|m| {
            let choices = font_choices(&m.field.read(cx).text, m.target, m.others, cx);
            let key = match m.focused {
                Some(r) => choices.get(r).and_then(Choice::key),
                None => choices.iter().find_map(Choice::key),
            };
            key.map(|k| (k, m.target))
        });
        if let Some((key, target)) = picked {
            self.pick_font(key, target, window, cx);
        }
    }

    /// A download row picked: a font this run has (or the system's own copy)
    /// becomes the document font at once; else it is read from the cache or
    /// downloaded, the list staying open on its progress, and becomes the
    /// document font when it arrives (`font_changed`).
    fn pick_download(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::font_downloads as fd;
        let Some(e) = fd::entry(id) else { return };
        if fd::fonts(id).is_some() && fd::register(id, cx.text_system())
            || crate::fonts::installed(&e.family, cx) && !fd::registered(id)
        {
            crate::fonts::added(&e.family);
            let family = e.family.clone();
            return self.pick_font(family, FontTarget::Doc, window, cx);
        }
        *PENDING_DOC.lock().unwrap() = Some(id.to_string());
        fd::want(id);
        cx.notify();
    }

    /// The trash button of a downloaded font: its files go; the document
    /// font goes back to 跟随主题 if it was this one.
    fn delete_download(&mut self, id: &str, cx: &mut Context<Self>) {
        use crate::font_downloads as fd;
        let Some(e) = fd::entry(id) else { return };
        if let Err(err) = fd::delete(id) {
            return self.show_toast_kind(
                ui::ToastKind::Error,
                &format!("{}: {err}", tr("删除失败", "Deleting failed")),
                cx,
            );
        }
        if prefs().doc_family.eq_ignore_ascii_case(&e.family) {
            self.set_pref(|p| p.doc_family.clear(), cx);
        }
        let t = crate::design::Toast::new(
            ui::ToastKind::Success,
            crate::localized_format!("已删除 {}", "Deleted {}", e.name()),
        );
        self.show_toast_with(t, cx);
    }

    /// Keys while a 通用 dropdown is open; true when used.
    pub(crate) fn pref_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(m) = &mut self.pref_menu else {
            return false;
        };
        match key {
            "up" => m.focused = m.focused.saturating_sub(1),
            "down" => m.focused = (m.focused + 1).min(m.labels.len().saturating_sub(1)),
            "enter" | "space" => {
                let i = m.focused;
                self.pick_pref(i, cx);
                return true;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Keys while the theme dropdown is open; true when used.
    pub(crate) fn theme_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let ids: Vec<String> = themes::themes().iter().map(|t| t.id.clone()).collect();
        let at = self
            .theme_menu
            .as_ref()
            .and_then(|p| ids.iter().position(|id| id == p))
            .unwrap_or(0);
        match key {
            "up" => self.theme_menu = Some(ids[at.saturating_sub(1)].clone()),
            "down" => {
                self.theme_menu = Some(ids[(at + 1).min(ids.len().saturating_sub(1))].clone())
            }
            "enter" | "space" => {
                apply_theme(self, ids[at].clone(), cx);
                return true;
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

/// A byte count as MB text for a settings row: one decimal under 10 MB.
fn mb_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 10. {
        format!("{mb:.1}")
    } else {
        format!("{mb:.0}")
    }
}

/// Stages verified AppImage bytes over the running AppImage's own path: write the
/// `.new` sibling, make it executable, then rename over the live file (the running
/// process keeps its open inode; the next launch is the new version). Linux only; every
/// other platform's installer is its own (Sparkle on macOS, the browser on web).
#[cfg(all(feature = "updater", target_os = "linux"))]
fn stage_appimage(bytes: &[u8]) -> Result<(), String> {
    let Some(appimage) = std::env::var_os("APPIMAGE") else {
        return Err(
            "This build cannot replace itself. Download the new version from the notes page."
                .to_string(),
        );
    };
    let path = std::path::PathBuf::from(appimage);
    let Some(name) = path.file_name() else {
        return Err("Could not stage the update (no file name).".to_string());
    };
    let staged = path.with_file_name(format!("{}.new", name.to_string_lossy()));
    std::fs::write(&staged, bytes).map_err(|e| format!("Could not stage the update ({e})"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&staged, &path).map_err(|e| format!("Could not stage the update ({e})"))
}

/// Non-Linux builds cannot stage an AppImage; the row says to download instead.
#[cfg(all(
    feature = "updater",
    not(target_os = "linux"),
    not(target_os = "macos"),
    not(target_family = "wasm")
))]
fn stage_appimage(_bytes: &[u8]) -> Result<(), String> {
    Err(
        "This build cannot replace itself. Download the new version from the notes page."
            .to_string(),
    )
}

impl Workspace {
    /// Change preferences and refresh what depends on them.
    /// 正文字号's stepper moved to `pref`: the note and the sample redraw at once; the preferences and
    /// the folder's look are written when the steps stop for half a second, not at every step.
    pub(crate) fn set_doc_size_soon(&mut self, pref: String, cx: &mut Context<Self>) {
        let mut p = prefs();
        p.doc_size = pref.clone();
        apply(p);
        refresh_all(self, cx);
        cx.notify();
        let turn = DOC_SIZE_GEN.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |w, cx| {
                if DOC_SIZE_GEN.with(|g| g.get()) == turn {
                    w.set_pref(|p| p.doc_size = pref, cx)
                }
            });
        })
        .detach();
    }

    pub(crate) fn set_pref(&mut self, f: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        let old = prefs();
        let mut p = old.clone();
        f(&mut p);
        // The theme, font and text size are the library's (save): a second tab changes none.
        let look = |p: &Preferences| {
            (
                p.theme.clone(),
                p.feishu,
                p.doc_family.clone(),
                p.doc_size.clone(),
            )
        };
        if look(&p) != look(&old) && self.tab_refuses(cx) {
            return;
        }
        if let Err(e) = save(&p) {
            self.show_toast_kind(
                ui::ToastKind::Error,
                &format!("{}: {e}", tr("设置保存失败", "Saving settings failed")),
                cx,
            );
            return;
        }
        if p.reader != old.reader {
            self.reader_apply_prefs(cx);
        }
        // Neither single switch left: nothing uses the similar-notes model.
        let uses = |p: &Preferences| p.graph.similar || p.graph.same_question;
        if uses(&old) && !uses(&p) {
            self.similar_unused(cx);
        }
        // A folder put on the list is not read from here on; one taken off may be again.
        if p.graph.ignore_folders != old.graph.ignore_folders {
            self.reader_sync_client(cx);
            self.reader_evaluate(cx);
            self.share_skipped_changed(cx);
        }
        // The agree row gates the comparing of notes, which the graph holds, and whether what
        // Delu found is shown.
        if p.graph != old.graph
            || p.reader.tensions_row != old.reader.tensions_row
            || crate::delu_ai_rows::agree_on(&p) != crate::delu_ai_rows::agree_on(&old)
        {
            crate::delu_graph::model::switches_changed(&self.graph, cx);
        }
        if p.appearance != old.appearance {
            apply_appearance(&p.appearance);
        }
        if p.doc_family != old.doc_family {
            crate::fonts::probe(&p.doc_family, cx);
        }
        if p.ui_family != old.ui_family {
            crate::fonts::probe(&p.ui_family, cx);
        }
        if (p.vim, p.vim_ime) != (old.vim, old.vim_ime)
            && let Some(ed) = &self.editor
        {
            ed.update(cx, |e, cx| e.vim_pref_changed(cx));
        }
        // The key context is built in the editor's render: repaint it so the
        // next key already sees the new mode.
        if p.code_keys != old.code_keys
            && let Some(ed) = &self.editor
        {
            ed.update(cx, |_, cx| cx.notify());
        }
        if p.dark_style != old.dark_style {
            sync_dark(cx);
        }
        if p.theme_id() != old.theme_id()
            || p.doc_family != old.doc_family
            || p.doc_size != old.doc_size
            || p.ui_family != old.ui_family
            || p.paper != old.paper
            || p.dark_style != old.dark_style
            || {
                let dark = sync_dark(cx);
                if dark {
                    crate::delu_face::play(crate::delu_face::Moment::Blink, cx);
                }
                dark
            }
        {
            refresh_all(self, cx);
        }
        self.gx_line_settle(cx);
        cx.notify();
    }

    /// The updater switch moved. On macOS Sparkle mirrors it (and background-checks at
    /// once when it turns on); elsewhere turning it on checks at once. Turning it off
    /// never fetches. Automatic checks otherwise run only from launch (see
    /// `update_launched`), at most one a day.
    #[cfg(feature = "updater")]
    fn update_switch_changed(&mut self, on: bool, _cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        crate::update::set_automatic(on);
        #[cfg(not(target_os = "macos"))]
        if on {
            self.update_run_check(false, _cx);
        }
    }

    /// One launch, main windows only. On macOS this also starts Sparkle. The shared
    /// daily gate decides: with the switch off (the default) nothing is sent.
    #[cfg(feature = "updater")]
    pub(crate) fn update_launched(&mut self, cx: &mut Context<Self>) {
        use crate::update::feed;
        #[cfg(target_os = "macos")]
        crate::update::sparkle_start();
        let p = prefs();
        if feed::check_due(p.check_for_updates, p.last_update_check, unix_now()) {
            self.update_run_check(false, cx);
        }
    }

    /// "Check now": a manual check always bypasses the cadence, never the platform
    /// stand-downs (Flatpak, web, unconfigured), which explain instead of fetching.
    #[cfg(feature = "updater")]
    fn update_check_now(&mut self, cx: &mut Context<Self>) {
        self.update_run_check(true, cx);
    }

    #[cfg(feature = "updater")]
    fn update_run_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        use crate::update::feed::{self, UpdateState};
        if feed::is_flatpak() {
            feed::set_state(UpdateState::Unavailable(
                tr(
                    "更新来自你的软件中心（Flatpak）。",
                    "Updates come from your software centre (Flatpak).",
                )
                .into(),
            ));
            cx.notify();
            return;
        }
        if cfg!(target_family = "wasm") {
            feed::set_state(UpdateState::Unavailable(
                tr(
                    "网页版会在本站发布新版本时更新，重新加载页面即可。",
                    "The web build updates when this site serves a new version. Reload the page.",
                )
                .into(),
            ));
            cx.notify();
            return;
        }
        if !feed::configured() {
            feed::set_state(UpdateState::Unavailable(
                tr(
                    "这个构建没有配置更新源。",
                    "This build has no update feed configured.",
                )
                .into(),
            ));
            cx.notify();
            return;
        }
        #[cfg(target_os = "macos")]
        {
            self.set_pref(|p| p.last_update_check = unix_now(), cx);
            if manual {
                crate::update::check_now();
            } else {
                crate::update::check_in_background();
            }
            feed::set_state(UpdateState::Checking);
            cx.notify();
        }
        #[cfg(not(target_os = "macos"))]
        {
            // Belt and braces behind `check_due`: an automatic check with the switch
            // off sends nothing, whatever the caller.
            if !manual && !prefs().check_for_updates {
                feed::set_state(UpdateState::Idle);
                return;
            }
            self.set_pref(|p| p.last_update_check = unix_now(), cx);
            feed::set_state(UpdateState::Checking);
            cx.notify();
            let http = crate::delu_egress::models_http();
            let skipped = prefs().skipped_update_version;
            cx.spawn(async move |this, cx| {
                let outcome = match feed::fetch_manifest(&*http).await {
                    Ok(bytes) => feed::evaluate(
                        &bytes,
                        feed::pubkey_b64(),
                        env!("CARGO_PKG_VERSION"),
                        unix_now(),
                        feed::platform_key(),
                        (!skipped.is_empty()).then_some(skipped.as_str()),
                        manual,
                    )
                    .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                };
                let _ = this.update(cx, |_, cx| {
                    let state = match outcome {
                        Ok(feed::Outcome::UpToDate) => UpdateState::UpToDate,
                        Ok(feed::Outcome::Available(m)) => UpdateState::Available(m),
                        Ok(feed::Outcome::Skipped(v)) => UpdateState::Skipped(v),
                        Ok(feed::Outcome::WithdrawnRunning(v)) => UpdateState::Withdrawn(v),
                        Err(e) => UpdateState::Failed(e),
                    };
                    feed::set_state(state);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The offer's "Update" (not macOS, not web): download the signed artifact, verify
    /// it against the manifest, then stage it over the running AppImage atomically.
    /// Any failure keeps the running version and says so in the row.
    #[cfg(all(
        feature = "updater",
        not(target_os = "macos"),
        not(target_family = "wasm")
    ))]
    fn update_apply(&mut self, cx: &mut Context<Self>) {
        use crate::update::feed::{self, UpdateState};
        let UpdateState::Available(manifest) = feed::state() else {
            return;
        };
        feed::set_state(UpdateState::Checking);
        cx.notify();
        let http = crate::delu_egress::models_http();
        cx.spawn(async move |this, cx| {
            let staged: Result<String, String> =
                match feed::fetch_artifact(&*http, &manifest.artifact.url).await {
                    Ok(bytes) => {
                        match feed::verify_artifact(&bytes, &manifest.artifact, feed::pubkey_b64())
                        {
                            Ok(()) => {
                                let version = manifest.version.clone();
                                cx.background_executor()
                                    .spawn(async move { stage_appimage(&bytes).map(|()| version) })
                                    .await
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    Err(e) => Err(e),
                };
            let _ = this.update(cx, |_, cx| {
                feed::set_state(match staged {
                    Ok(version) => UpdateState::ReadyToRestart(version),
                    Err(e) => UpdateState::Failed(e),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// "Restart now" after an AppImage is staged: relaunch the replaced file, then quit
    /// through the app's normal quit path (saves flush first). macOS never reaches this:
    /// Sparkle's own driver owns install and restart there.
    #[cfg(feature = "updater")]
    fn update_restart(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if let Some(appimage) = std::env::var_os("APPIMAGE") {
            let _ = std::process::Command::new(appimage).spawn();
            cx.quit();
            return;
        }
        crate::update::feed::set_state(crate::update::feed::UpdateState::Idle);
        cx.notify();
    }

    /// The updater rows (feature `updater` in this build; shipped builds without the
    /// feature have no row at all): the switch, Check now, and the one-line state —
    /// including "ready, restart" — in plain words.
    #[cfg(feature = "updater")]
    fn update_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::update::feed::{self, UpdateState};
        let title = tr("检查更新", "Check for updates");
        if feed::is_flatpak() {
            return vec![
                row(
                    title,
                    desc(tr(
                        "更新来自你的软件中心（Flatpak）。",
                        "Updates come from your software centre (Flatpak).",
                    )),
                    div(),
                )
                .into_any_element(),
            ];
        }
        if cfg!(target_family = "wasm") {
            return vec![row(
                title,
                desc(tr(
                    "网页版会在本站发布新版本时更新，重新加载页面即可。",
                    "The web build updates when this site serves a new version. Reload the page.",
                )),
                div(),
            )
            .into_any_element()];
        }
        if !feed::configured() {
            return vec![
                row(
                    title,
                    desc(tr(
                        "这个构建没有配置更新源。",
                        "Not available in this build.",
                    )),
                    div(),
                )
                .into_any_element(),
            ];
        }
        let host = feed::host_label();
        let about: SharedString = if host.is_empty() {
            tr(
                "每天一次。只发送一次获取更新源的请求，不发送任何标识或笔记内容。关闭时不检查。",
                "Once a day. It sends only one request for the update feed, with no identifier and no note text. Nothing is checked while off.",
            )
            .into()
        } else {
            format!(
                "{} {host} {}",
                tr("每天一次，从", "Once a day, from"),
                tr(
                    "。只发送一次获取更新源的请求，不发送任何标识或笔记内容。关闭时不检查。",
                    ". It sends only one request for the update feed, with no identifier and no note text. Nothing is checked while off.",
                )
            )
            .into()
        };
        let p = prefs();
        let mut rows = vec![
            row(
                title,
                Some(about),
                switch("pref-update-check", p.check_for_updates).on_click(cx.listener(
                    |w, _, _, cx| {
                        let on = !prefs().check_for_updates;
                        w.set_pref(|pr| pr.check_for_updates = on, cx);
                        w.update_switch_changed(on, cx);
                    },
                )),
            )
            .into_any_element(),
            row(
                tr("现在检查", "Check now"),
                desc(tr("随时可以点。", "Any time.")),
                button("pref-update-check-now", tr("检查", "Check"))
                    .on_click(cx.listener(|w, _, _, cx| w.update_check_now(cx))),
            )
            .into_any_element(),
        ];
        let updates = tr("更新", "Updates");
        match feed::state() {
            UpdateState::Idle => {}
            UpdateState::Checking => rows
                .push(row(updates, desc(tr("正在检查…", "Checking…")), div()).into_any_element()),
            UpdateState::UpToDate => rows.push(
                row(
                    updates,
                    desc(tr("Delupad 已是最新版本。", "Delupad is up to date.")),
                    div(),
                )
                .into_any_element(),
            ),
            UpdateState::Available(m) => {
                let about: SharedString = if m.notes.is_empty() {
                    tr("有新版本可用。", "A new version is available.").into()
                } else {
                    m.notes.clone().into()
                };
                #[cfg(not(any(target_os = "macos", target_family = "wasm")))]
                let control = button("pref-update-now", tr("更新", "Update"))
                    .on_click(cx.listener(|w, _, _, cx| w.update_apply(cx)))
                    .into_any_element();
                // On macOS the offer is Sparkle's own dialog; on web there is no fetch.
                #[cfg(any(target_os = "macos", target_family = "wasm"))]
                let control = div().into_any_element();
                rows.push(
                    row(format!("Delupad {}", m.version), Some(about), control).into_any_element(),
                );
                let version = m.version.clone();
                rows.push(
                    row(
                        tr("跳过这个版本", "Skip this version"),
                        None,
                        button("pref-update-skip", tr("跳过", "Skip")).on_click(cx.listener(
                            move |w, _, _, cx| {
                                w.set_pref(|pr| pr.skipped_update_version = version.clone(), cx);
                                crate::update::feed::set_state(
                                    crate::update::feed::UpdateState::Idle,
                                );
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
                );
            }
            UpdateState::ReadyToRestart(version) => rows.push(
                row(
                    format!("Delupad {version}"),
                    desc(tr(
                        "Delupad 已准备好。重启 Delupad 完成更新。",
                        "Delupad is ready. Restart Delupad to finish updating.",
                    )),
                    button("pref-update-restart", tr("立即重启", "Restart now"))
                        .on_click(cx.listener(|w, _, _, cx| w.update_restart(cx))),
                )
                .into_any_element(),
            ),
            UpdateState::Skipped(version) => rows.push(
                row(
                    format!("Delupad {version}"),
                    desc(tr("你已跳过这个版本。", "You skipped this version.")),
                    button("pref-update-unskip", tr("仍然检查", "Check anyway")).on_click(
                        cx.listener(|w, _, _, cx| {
                            w.set_pref(|pr| pr.skipped_update_version.clear(), cx);
                            w.update_check_now(cx);
                        }),
                    ),
                )
                .into_any_element(),
            ),
            UpdateState::Withdrawn(version) => rows.push(
                row(
                    format!("Delupad {version}"),
                    desc(tr("这个版本已被撤回。", "This version was withdrawn.")),
                    div(),
                )
                .into_any_element(),
            ),
            UpdateState::Failed(msg) | UpdateState::Unavailable(msg) => {
                rows.push(row(updates, Some(msg.into()), div()).into_any_element());
            }
        }
        rows
    }

    pub(crate) fn reload_themes(&mut self, cx: &mut Context<Self>) {
        themes::load(&prefs().theme_id(), themes::all_loaded(), || {
            cx.text_system().all_font_names()
        });
        refresh_all(self, cx);
    }

    /// Open the theme's stylesheet in the user's editor; a built-in theme is
    /// first copied in full into the themes folder (the copy replaces it).
    fn edit_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        match themes::editable_file(id) {
            Ok(p) => {
                self.reload_themes(cx);
                open_in_editor(&p, cx);
            }
            Err(e) => self.show_toast_kind(ui::ToastKind::Error, &e.to_string(), cx),
        }
    }

    fn duplicate_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        match themes::duplicate(id) {
            Ok((new_id, p)) => {
                themes::load(&new_id, themes::all_loaded(), || {
                    cx.text_system().all_font_names()
                });
                let feishu = themes::themes()
                    .iter()
                    .find(|t| t.id == new_id)
                    .is_some_and(|t| t.style.feishu);
                self.set_pref(
                    move |pr| {
                        pr.theme = new_id;
                        pr.feishu = feishu;
                    },
                    cx,
                );
                open_in_editor(&p, cx);
            }
            Err(e) => self.show_toast_kind(ui::ToastKind::Error, &e.to_string(), cx),
        }
    }

    fn remove_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Err(e) = themes::remove(id) {
            return self.show_toast_kind(ui::ToastKind::Error, &e.to_string(), cx);
        }
        self.reload_themes(cx);
        // A deleted theme of the user's own: back to Craft.
        if !themes::themes().iter().any(|t| t.id == id) {
            self.set_pref(
                |p| {
                    p.theme = "craft".into();
                    p.feishu = false;
                },
                cx,
            );
        }
    }

    pub(crate) fn open_settings(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Sync {
            self.dsync_page_opened(cx);
        }
        // Leaving the Delu AI page empties its key field: an unsaved key
        // never waits readable (or dotted) on another page.
        if self.settings_page == Page::Reader && page != Page::Reader {
            Self::clear_reader_typed_key(cx);
        }
        // Opening the AI panel earns one fresh look for a server on this
        // computer (see `local_rechecked` in delu_settings): no polling.
        if page == Page::Reader && cx.try_global::<crate::delu_settings::ReaderUi>().is_some() {
            cx.global_mut::<crate::delu_settings::ReaderUi>()
                .reset_recheck();
        }
        self.cancel_shortcut_recording(cx);
        if self.settings_page != page {
            crate::design::toast::page_changed(self.window, cx);
        }
        #[cfg(not(target_family = "wasm"))]
        if page == Page::Sharing {
            self.share_page_opened(cx);
        }
        // a page asked for inside Settings is a browser entry of its own on the web, so Back
        // lands on the list (the phone) or the page before it (QA 48 A12, QA 49 D1)
        #[cfg(target_family = "wasm")]
        let inside = self.view == View::Settings
            && (self.settings_page != page || crate::delu_settings::phone_list_open(cx));
        self.settings_page = page;
        self.theme_menu = None;
        self.pref_menu = None;
        self.settings_scroll.set_offset(point(px(0.), px(0.)));
        self.shortcut_error = None;
        if self.view != View::Settings {
            self.show_view(View::Settings, cx);
        }
        // a page was asked for, by a deep link or a row of the phone's list
        crate::delu_settings::set_phone_list(false, cx);
        #[cfg(target_family = "wasm")]
        if inside {
            self.web_push_settings_page(cx);
        }
        cx.notify();
    }

    pub(crate) fn render_settings_sidebar(
        &self,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.settings_nav(cx)
    }

    /// Close is Back: leaves 设置 (or 回收站, the Graph, a folder page) to the place before it, at
    /// its exact position; with nothing before, to the default page (navigation spec 9.2).
    /// The close control, Esc and ⌘W are this one step.
    pub(crate) fn close_surface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(crate::nav_history::Dir::Back, window, cx);
    }

    pub(crate) fn render_settings(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
            && crate::delu_settings::phone_list_open(cx)
        {
            return self.phone_settings_list(window, cx);
        }
        let page = self.settings_page;
        if page != Page::Reader {
            crate::delu_settings::reveal_field_above_keyboard(
                &self.revealed_field,
                &self.settings_scroll,
                window,
                cx,
            );
        }
        let content = if page == Page::Reader {
            self.reader_page(window, cx)
        } else {
            let body = match page {
                Page::General => self.general_page(cx),
                Page::Appearance => self.appearance_page(cx),
                Page::Sync => self.sync_page(window, cx),
                Page::Shortcuts => self.shortcut_settings(cx),
                #[cfg(not(target_family = "wasm"))]
                Page::Sharing => self.sharing_page(cx),
                #[cfg(feature = "perf-hud")]
                Page::Developer => self.developer_page(cx),
                Page::About => self.about_page(cx),
                #[cfg(feature = "voice")]
                Page::Voice => self.voice_page(cx),
                Page::Reader => div().into_any_element(),
            };
            div()
                .id("settings-content")
                // tests: which page a settings address drew
                .when(cfg!(test), |d| {
                    d.debug_selector(move || format!("settings-page-{page:?}"))
                })
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.settings_scroll)
                .child(crate::design::scroll::bar_corners_sticky(
                    "settings-content",
                    &self.settings_scroll,
                    0.,
                    crate::design::scroll::window_r(),
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_start()
                        .px(px(32.))
                        .pt(px(26.))
                        .pb(px(64.))
                        .child(
                            div()
                                .when(cfg!(test), |d| {
                                    d.debug_selector(|| "settings-column".into())
                                })
                                .w_full()
                                .when(page != Page::Appearance, |d| d.max_w(px(COLUMN_W)))
                                .flex()
                                .flex_col()
                                .gap(px(28.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(16.))
                                        .child(
                                            // the title never wraps (QA3: "Shortcuts" broke as
                                            // "Shortcut s" beside its search box at 390): on the
                                            // Shortcuts page it keeps its width and the search
                                            // field beside it shrinks, then takes its own line.
                                            div()
                                                .debug_selector(|| "settings-title".into())
                                                .when(page == Page::Shortcuts, |d| {
                                                    d.flex_none().flex_grow_1()
                                                })
                                                .when(page != Page::Shortcuts, |d| {
                                                    d.flex_1().min_w_0()
                                                })
                                                // between words only: "Connections and graph" goes on a
                                                // second line at a large text size
                                                .when(page == Page::Shortcuts, |d| {
                                                    d.whitespace_nowrap()
                                                })
                                                .text_size(px(28.))
                                                .line_height(px(31.))
                                                .font_weight(FontWeight(750.))
                                                .when(page == Page::Sync, |d| {
                                                    d.flex().items_center().gap(px(10.))
                                                })
                                                .child(
                                                    div()
                                                        .debug_selector(|| {
                                                            "settings-title-text".into()
                                                        })
                                                        .child(page.title_en()),
                                                )
                                                .children(
                                                    (page == Page::Sync)
                                                        .then(crate::delu_sync::ui::beta_mark)
                                                        .flatten(),
                                                ),
                                        )
                                        .when(page == Page::Shortcuts, |d| {
                                            d.children(self.shortcut_actions(cx))
                                        }),
                                )
                                .child(
                                    div()
                                        .mt(px(-16.))
                                        .text_size(px(14.5))
                                        .line_height(px(21.))
                                        .text_color(crate::design::color::muted_foreground())
                                        .child(if page == Page::Sync {
                                            crate::delu_sync::ui::sync_intro()
                                        } else {
                                            page.intro_en()
                                        }),
                                )
                                .child(body),
                        ),
                )
                .into_any_element()
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(Theme::bg_body())
            .round_page()
            .text_color(Theme::text())
            .font_family(theme::ui_family())
            .child(self.settings_bar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(crate::design::motion::slide_x(
                        crate::delu_mobile::metrics::slide(),
                        content,
                    )),
            )
            .into_any_element()
    }

    /// Developer (feature `perf-hud`): the Perf HUD's switch and the key that toggles it. The
    /// section is the home for later dev-only tools.
    #[cfg(feature = "perf-hud")]
    fn developer_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs();
        let key = crate::shortcuts::hint("workspace::TogglePerfHud", "⌘⇧P");
        // A browser may keep the first stroke for itself, so dev builds also take ⌥⇧⌘P.
        let alt = crate::shortcuts::keys("⌥⇧⌘P");
        div().w_full().flex().flex_col().gap(px(SECTION_GAP))
            .child(group("group-developer", Some(tr("开发", "Developer")), vec![
                row(tr("开发者模式", "Developer mode"),
                    desc(tr("性能浮层和开发工具。开发版才有这一项。",
                        "Performance overlay and developer tools. Dev builds only.")),
                    switch("pref-developer-mode", p.developer_mode).on_click(cx.listener(|w, _, _, cx| {
                        w.set_pref(|p| p.developer_mode = !p.developer_mode, cx);
                        crate::perf_hud::developer_mode_changed(
                            crate::settings::prefs().developer_mode, cx);
                    }))).into_any_element(),
                row(tr("性能浮层", "Performance overlay"),
                    Some(tr("帧时间、输入延迟、CPU、内存、唤醒次数和缓存命中率，在窗口右上角。按 {key} 开关它，浏览器占用这个键时按 {alt}；开发版第一次按会同时打开开发者模式。",
                        "Frame times, input latency, CPU, memory, wake-ups and cache hit rates, bottom-left above the status bar or the phone's dock. Drag it anywhere inside the safe area; double-click or its reset control puts it back. {key} toggles it, or {alt} where a browser keeps the first; the first press in a dev build also turns developer mode on.").replace("{key}", key).replace("{alt}", alt).into()),
                    keycap("perf-hud-key", key, false)).into_any_element(),
            ]))
            .into_any_element()
    }

    /// The Editing group, drawn inside General (ux-simplify slice 10: the
    /// Editor page is gone; its group is General's second part).
    fn editing_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = prefs();
        vec![
            group("group-editing", Some(tr("编辑", "Editing")), vec![
                // Typewriter scrolling's home since ux-simplify slice 7: the ⋯ menu row is
                // gone; ⌘⇧T still turns it, and no View preset touches it.
                row(tr("把我正在写的行放在中间", "Keep my line in the middle"), desc(tr("你正在写的行会停在正文中间。", "The line you are writing stays centred as you type.")),
                    div().flex().items_center().gap(px(12.))
                        .child(
                            div()
                                .debug_selector(|| "pref-typewriter-preview".into())
                                .flex_none()
                                .w(px(140.))
                                .h(px(52.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
                                .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .px(px(10.))
                                .gap(px(2.))
                                .when(!p.typewriter, |d| d.justify_start().pt(px(6.)))
                                .child(div().font_family(crate::theme::PROSE_FONT).text_size(px(11.)).text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3)).child(tr("上一行", "line above")))
                                .child(div().font_family(crate::theme::PROSE_FONT).text_size(px(11.)).font_weight(FontWeight(700.)).text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink)).child(tr("正在写的行", "current line")))
                                .child(div().font_family(crate::theme::PROSE_FONT).text_size(px(11.)).text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3)).child(tr("下一行", "line below"))),
                        )
                        .child(switch("pref-typewriter", p.typewriter).on_click(cx.listener(|w, _, _, cx| w.set_typewriter(!crate::settings::typewriter(), false, cx))))).into_any_element(),
                row(tr("退格键回到标题", "Backspace returns to title"), desc(tr("第一段文字并入标题。关闭后光标留在正文。", "The first paragraph joins the title. Off: the caret stays in the body.")),
                    switch("pref-backspace-title", p.backspace_to_title).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.backspace_to_title = !p.backspace_to_title, cx)))).into_any_element(),
                row(tr("Vim 编辑模式", "Vim mode"), Some(tr("普通、插入和可视模式。", "Normal, Insert and Visual modes.").into()),
                    switch("pref-vim", p.vim).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.vim = !p.vim, cx)))).into_any_element(),
                row(tr("快捷键", "Shortcuts"), Some(tr("VS Code 和 Zed 的按键。关闭时沿用 Delu 的标准按键。", "Standard: Delupad's own keys. Or the keys of VS Code or Zed.").into()),
                    self.select("code-keys", vec![tr("标准", "Standard"), tr("代码编辑器（VS Code、Zed）", "Code editor (VS Code, Zed)")], if p.code_keys { 1 } else { 0 },
                        |w, i, cx| w.set_pref(|p| p.code_keys = i == 1, cx), cx)).into_any_element(),
            ].into_iter().chain((p.vim && !cfg!(target_os = "linux")).then(|| {
                row(tr("自动切换输入法", "Switch input method automatically"), None,
                    switch("pref-vim-ime", p.vim_ime).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.vim_ime = !p.vim_ime, cx)))).into_any_element()
            }))
            .collect()).into_any_element()]
    }

    fn general_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs();
        // 打开链接: which browser a clicked link (and 网页搜索) opens in. The
        // list is what this Mac has, so the row is only there when there is a
        // choice to make.
        let browsers = browsers();
        let links = if browsers.is_empty() {
            vec![]
        } else {
            let sel = browsers
                .iter()
                .position(|b| *b == p.browser)
                .map_or(0, |i| i + 1);
            let labels: Vec<&'static str> = std::iter::once(tr("系统默认", "Default"))
                .chain(browsers.iter().copied())
                .collect();
            vec![
                row(
                    tr("打开链接", "Open links"),
                    desc(tr(
                        "点击链接时用哪个浏览器打开；网页搜索也用它。",
                        "Which browser a link opens in; “Web search” uses it too.",
                    )),
                    {
                        self.select(
                            "browser",
                            labels,
                            sel,
                            |w, i, cx| {
                                let app = crate::settings::browser_at(i);
                                w.set_pref(|p| p.browser = app.clone(), cx)
                            },
                            cx,
                        )
                    },
                )
                .into_any_element(),
            ]
        };
        let g = crate::design::geo();
        div().w_full().flex().flex_col().gap(px(g.section_gap))
            .child(group("group-general", Some(tr("基本", "Basics")), vec![
                row(tr("启动时打开", "On launch"), None,
                    segmented("pref-start", &[tr("上次文档", "Last note"), tr("文档文件夹", "Documents folder")], p.start_folder as usize,
                        |w, i, cx| w.set_pref(|p| p.start_folder = i == 1, cx), cx)).into_any_element(),
                row(tr("开始使用", "Getting started"), desc(tr("再看一遍简短介绍。", "See the short introduction again.")),
                    button("getting-started", tr("打开", "Open")).debug_name("getting-started").on_click(cx.listener(|w, _, window, cx| w.gs_reopen(window, cx)))).into_any_element(),
            ]))
            .child(group("group-links", Some(tr("链接与搜索", "Links and search")), links.into_iter().chain([
                // 网页搜索 opens the selection in the browser; which site is the
                // user's habit, so it is a preference rather than a constant.
                row(tr("网页搜索", "Web search"), None, {
                    let sel = match p.search_engine.as_str() { "baidu" => 1, "bing" => 2, "duckduckgo" => 3, _ => 0 };
                    self.select("search-engine", vec!["Google", tr("百度", "Baidu"), "Bing", "DuckDuckGo"], sel,
                        |w, i, cx| w.set_pref(|p| p.search_engine = ["", "baidu", "bing", "duckduckgo"][i].into(), cx), cx)
                }).into_any_element(),
            ]).collect()))
            .child(group("group-privacy", Some(tr("网络与隐私", "Network and privacy")), {
                let mut rows = vec![
                    row(
                        tr("下载网络图片", "Download web images"),
                        desc(tr(
                            "关闭：网络图片显示为占位，点击加载那一张。",
                            "Off: a web image shows a placeholder. Click it to load that one image.",
                        )),
                        switch("pref-remote", p.remote_images).on_click(cx.listener(
                            |w, _, _, cx| w.set_pref(|p| p.remote_images = !p.remote_images, cx),
                        )),
                    )
                    .into_any_element(),
                    row(
                        tr("每一条网络路径", "What Delupad sends over the internet"),
                        None,
                        button("privacy-guide", tr("阅读指南", "Read the guide")).on_click(
                            cx.listener(|w, _, window, cx| w.open_network_guide(window, cx)),
                        ),
                    )
                    .into_any_element(),
                    row(
                        tr("遥测与远程资源", "Telemetry and remote assets"),
                        // With the updater feature on, the switch above is the one update
                        // path; shipped builds (feature off) keep the plain "none" line.
                        desc(if cfg!(feature = "updater") {
                            tr(
                                "没有。没有统计、崩溃报告、远程字体或第三方资源。更新检查就是下面的开关。",
                                "None. No analytics, crash reports, remote fonts or third-party assets. Update checks are the switch below.",
                            )
                        } else {
                            tr(
                                "没有。没有统计、崩溃报告、更新检查、远程字体或第三方资源。",
                                "None. No analytics, crash reports, update check, remote fonts or third-party assets.",
                            )
                        }),
                        div().into_any_element(),
                    )
                    .into_any_element(),
                ];
                #[cfg(feature = "updater")]
                rows.extend(self.update_rows(cx));
                if cfg!(target_family = "wasm") {
                    rows.push(
                        row(
                            tr("浏览器存储", "Browser storage"),
                            desc(tr(
                                "保存在这个浏览器里，未加密。清除网站数据会删掉它们。",
                                "Your keys are kept in this browser without a lock. If you clear the site's data, they are gone.",
                            )),
                            div().into_any_element(),
                        )
                        .into_any_element(),
                    );
                }
                rows
            }))
            .children(self.editing_groups(cx))
            .children(self.library_groups(cx))
            .child(group(
                "group-troubleshooting",
                Some("Troubleshooting"),
                vec![
                    row(
                        "Rebuild the graph",
                        desc(
                            "Deletes Delupad's saved working copy and rebuilds it from your notes. Your notes and decisions are kept.",
                        ),
                        button("graph-rebuild", "Rebuild")
                            .debug_name("graph-rebuild")
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.graph.update(cx, |g, cx| g.rebuild(cx))
                            })),
                    )
                    .into_any_element(),
                ],
            ))
            .into_any_element()
    }

    /// 外观's two font rows (界面字体, 文档字体): the family in use and a list of
    /// every family the system has. `about` describes the row; a family that
    /// was uninstalled since it was picked says so instead.
    fn font_row(
        &self,
        target: FontTarget,
        title: &'static str,
        about: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let family = target.current();
        let description = if family.is_empty() || crate::fonts::installed(&family, cx) {
            if about.is_empty() { None } else { desc(about) }
        } else if let Some(e) = crate::font_downloads::by_family(&family) {
            Some(if crate::font_downloads::pending(&e.id) {
                tr("正在载入这个字体…", "Loading that font…").into()
            } else {
                tr("这个字体还没下载（或已被删除），暂时用默认字体显示。打开列表可以重新下载。", "That font isn't downloaded (or was deleted); the default face stands in. Open the list to download it again.").into()
            })
        } else {
            Some(
                tr(
                    "这个字体没有安装，暂时用默认字体显示。",
                    "That font isn't installed; the default face stands in for now.",
                )
                .into(),
            )
        };
        row(title, description, {
            let anchors = self.font_anchors.clone();
            let key = target.key();
            let label: SharedString = if family.is_empty() {
                target.reset_label().into()
            } else {
                crate::font_downloads::by_family(&family)
                    .map_or_else(|| family.clone(), |e| e.name().to_string())
                    .into()
            };
            let open = self.font_menu.as_ref().is_some_and(|m| m.target == target);
            popup_button(format!("{}-font-picker", target.key()), label, open)
                .child(
                    canvas(
                        move |b, _, _| {
                            anchors.borrow_mut().insert(key, b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .children(crate::devtools::anchor_probe(format!(
                    "{}-font-picker",
                    target.key()
                )))
                .relative()
                .on_click(
                    cx.listener(move |w, _, window, cx| w.toggle_font_menu(target, window, cx)),
                )
        })
    }

    fn appearance_page(&self, cx: &mut Context<Self>) -> AnyElement {
        // One copy of the preferences per draw, not one per row (A06-07).
        let pr = prefs();
        let current = pr.theme_id();
        let list = themes::themes();
        let sel = list
            .iter()
            .find(|t| t.id == current)
            .or_else(|| list.first());
        let (sel_id, sel_name, sel_path, customized, own, warnings) = match sel {
            Some(t) => (
                t.id.clone(),
                t.name().to_string(),
                t.path.clone(),
                t.customized(),
                t.bundled.is_none(),
                t.warnings.clone(),
            ),
            None => ("craft".into(), "Craft".into(), None, false, false, vec![]),
        };
        drop(list);
        let errors = themes::errors();
        let where_: SharedString = match &sel_path {
            // Inside the library: the short path (the full one wraps on narrow windows).
            Some(p) => p
                .strip_prefix(crate::store::Store::active_dir())
                .unwrap_or(p)
                .display()
                .to_string()
                .into(),
            None => tr("内置主题", "Built in").into(),
        };
        let (edit_id, dup_id, rm_id, open_id) =
            (sel_id.clone(), sel_id.clone(), sel_id.clone(), sel_id);
        let anchor = self.theme_anchor.clone();
        let picker = popup_button("theme-picker", sel_name.clone(), self.theme_menu.is_some())
            .child(
                canvas(move |b, _, _| anchor.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .relative()
            .on_click(cx.listener(move |w, _, _, cx| {
                if w.theme_menu.is_none() && !themes::all_loaded() {
                    themes::load(&prefs().theme_id(), true, || {
                        cx.text_system().all_font_names()
                    });
                }
                w.theme_menu = if w.theme_menu.is_some() {
                    None
                } else {
                    Some(open_id.clone())
                };
                cx.notify();
            }));
        // Rows left, sample right (DESIGN.md §7: 460 + rest, gap 48). On touch they stack and
        // the page scrolls; on the desktop only the rows scroll, so the picture stays in view.
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let shown = {
            let list = themes::themes();
            list.iter()
                .find(|t| t.id == current)
                .or_else(|| list.first())
                .map(|t| sample_page(t, PAGE_S))
        };
        // No caption under the preview (PO-FINDINGS 5): it named the theme
        // and size the controls beside it already say.
        let sample = div()
            .debug_selector(|| "settings-preview-page".into())
            .w_full()
            .child(
                div()
                    .id("settings-preview-frame")
                    .rounded(px(10.))
                    .border_1()
                    .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
                    .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
                    .h(px(620.))
                    .overflow_y_scroll()
                    .children(shown),
            );
        // Row previews (connections-settings spec §7): a static miniature
        // that follows its switch, so an effect you cannot see on this
        // page is visible here. Drawn once per draw, no frames at rest.
        let dim_color = if crate::settings::paragraph_focus() {
            crate::delu_theme::color(crate::delu_theme::Token::Ink3)
        } else {
            crate::delu_theme::color(crate::delu_theme::Token::Ink2)
        };
        let dim_preview = div()
            .debug_selector(|| "pref-fog-preview".into())
            .flex_none()
            .w(px(150.))
            .rounded(px(6.))
            .border_1()
            .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
            .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
            .px(px(10.))
            .py(px(7.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .font_family(crate::theme::PROSE_FONT)
                    .text_size(px(11.))
                    .text_color(dim_color)
                    .child(tr("其他段落变淡…", "Others fade…")),
            )
            .child(
                div()
                    .font_family(crate::theme::PROSE_FONT)
                    .text_size(px(11.))
                    .font_weight(FontWeight(700.0))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink))
                    .child(tr("这一段不变。", "This one stays.")),
            )
            .child(
                div()
                    .font_family(crate::theme::PROSE_FONT)
                    .text_size(px(11.))
                    .text_color(dim_color)
                    .child(tr("……你写字时。", "…while you write here.")),
            );
        let outline_preview = div()
            .debug_selector(|| "pref-outline-preview".into())
            .flex_none()
            .w(px(168.))
            .h(px(64.))
            .rounded(px(6.))
            .border_1()
            .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
            .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
            .overflow_hidden()
            .flex()
            .when(!pr.hide_outline, |d| {
                d.child(
                    div()
                        .flex_none()
                        // holds "Costs" on one line at the largest text
                        .w(px(56.))
                        .border_r_1()
                        .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule))
                        .px(px(8.))
                        .py(px(7.))
                        .text_size(px(10.5))
                        .line_height(px(15.))
                        .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink2))
                        .child(
                            div()
                                .font_weight(FontWeight(700.0))
                                .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink))
                                .child(tr("计划", "Plan")),
                        )
                        .child(div().child(tr("费用", "Costs"))),
                )
            })
            .child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink))
                    .child(
                        div()
                            .font_family(crate::theme::UI_FONT)
                            .text_size(px(12.))
                            .font_weight(FontWeight(750.0))
                            .child(tr("计划", "Plan")),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::PROSE_FONT)
                            .text_size(px(11.))
                            .child(tr("正文……", "Body text…")),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::UI_FONT)
                            .text_size(px(11.))
                            .font_weight(FontWeight(700.0))
                            .pt(px(3.))
                            .child(tr("费用", "Costs")),
                    ),
            );
        let rows = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SECTION_GAP))
            .child(group("group-appearance", None, vec![
                row(tr("外观", "Appearance"), None, {
                    let at = match pr.appearance.as_str() { "light" => 1, "dark" => 2, _ => 0 };
                    segmented("appearance", &[tr("跟随系统", "System"), tr("浅色", "Light"), tr("深色", "Dark")], at,
                        |w, i, cx| w.set_pref(|p| p.appearance = ["", "light", "dark"][i].into(), cx), cx)
                }).into_any_element(),
                {
                    let dark_look = resolved_look(
                        &pr.appearance,
                        matches!(
                            cx.window_appearance(),
                            WindowAppearance::Dark | WindowAppearance::VibrantDark
                        ),
                    );
                    row(tr("深色样式", "Dark style"), Some(if dark_look {
                        tr("纯黑：页面全黑。OLED 屏幕上省一点电。", "Black turns the page fully black. On an OLED screen that saves a little power.").into()
                    } else {
                        tr("浅色外观时不用。", "Used when the look is dark.").into()
                    }),
                        swatched(
                            swatch(crate::delu_theme::dark(crate::delu_theme::Token::Paper), crate::delu_theme::dark(crate::delu_theme::Token::Ink), crate::delu_theme::dark(crate::delu_theme::Token::Paper3)),
                            swatch(crate::delu_theme::black(crate::delu_theme::Token::Paper), crate::delu_theme::dark(crate::delu_theme::Token::Ink), crate::delu_theme::dark(crate::delu_theme::Token::Paper3)),
                            segmented_off("dark-style", &[tr("暖色", "Warm"), tr("纯黑", "Black")], if pr.dark_style == "black" { 1 } else { 0 },
                            !dark_look, false, None,
                            |w, i, cx| w.set_pref(|p| p.dark_style = ["", "black"][i].into(), cx), cx))).into_any_element()
                },
                row(tr("动画", "Motion"), Some(if crate::design::paper::still() {
                    tr("纸面模式开启时为关。", "Off while Paper mode is on.").into()
                } else {
                    tr("关闭：界面不动。柔和：短暂淡入淡出，没有弹簧。活泼：有弹簧，Delu 也会有反应。", "Off: nothing moves. Gentle: short fades, no springs. Playful: springs, and Delu reacts.").into()
                }),
                    segmented_off("motion", &[tr("关闭", "Off"), tr("柔和", "Gentle"), tr("活泼", "Playful")], match pr.motion.as_str() { "off" => 0, "low" => 1, _ => 2 },
                        crate::design::paper::still(), false, None,
                        |w, i, cx| w.set_pref(|p| p.motion = ["off", "low", ""][i].into(), cx), cx)).into_any_element(),
                row(tr("纸面模式", "Paper mode"), Some(paper_caption().into()), {
                    let pref = crate::design::paper::PaperPref::from_setting(&pr.paper);
                    let words = paper_setting_words();
                    let sel = words.iter().position(|w| *w == pref.to_setting()).unwrap_or(0);
                    #[cfg(target_family = "wasm")]
                    let control = segmented("paper-mode", &[tr("关闭", "Off"), tr("开启", "On")], sel,
                        |w, i, cx| w.set_pref(|p| p.paper = words[i].into(), cx), cx);
                    #[cfg(not(target_family = "wasm"))]
                    let control = segmented("paper-mode", &[tr("关闭", "Off"), tr("自动", "Auto"), tr("开启", "On")], sel,
                        |w, i, cx| w.set_pref(|p| p.paper = words[i].into(), cx), cx);
                    swatched(
                        swatch(crate::delu_theme::paper(crate::delu_theme::Token::Paper), crate::delu_theme::paper(crate::delu_theme::Token::Ink), crate::delu_theme::paper(crate::delu_theme::Token::Paper3)),
                        swatch(if crate::theme::dark() { crate::delu_theme::dark(crate::delu_theme::Token::Paper) } else { crate::delu_theme::light(crate::delu_theme::Token::Paper) }, if crate::theme::dark() { crate::delu_theme::dark(crate::delu_theme::Token::Ink) } else { crate::delu_theme::light(crate::delu_theme::Token::Ink) }, if crate::theme::dark() { crate::delu_theme::dark(crate::delu_theme::Token::Paper3) } else { crate::delu_theme::light(crate::delu_theme::Token::Paper3) }),
                        control)
                }).into_any_element(),
                row(tr("标题滑入", "Title glides in"), Some(tr(if crate::design::motion::level() == crate::design::motion::Level::Playful {
                    "打开笔记时，标题会从列表滑到页面上。"
                } else {
                    "需要把动画设为活泼。"
                }, if crate::design::motion::level() == crate::design::motion::Level::Playful {
                    "When you open a note, its title slides from the list to the page."
                } else {
                    "Needs Motion set to Playful."
                }).into()), {
                    let on = title_travel_on();
                    let enabled = crate::design::motion::level() == crate::design::motion::Level::Playful;
                    let mini_color = if enabled {
                        crate::delu_theme::color(crate::delu_theme::Token::Ink2)
                    } else {
                        crate::delu_theme::color(crate::delu_theme::Token::Ink4)
                    };
                    let mini = |label: &'static str, bold: bool| {
                        div()
                            .flex_none()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
                            .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
                            .px(px(6.))
                            .py(px(2.))
                            .text_size(px(11.))
                            .when(bold, |d| d.font_weight(FontWeight(700.)))
                            .text_color(mini_color)
                            .child(label)
                    };
                    div().flex().items_center().gap(px(12.))
                        .child(
                            div()
                                .debug_selector(|| "pref-title-travel-preview".into())
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(mini(tr("标题", "Title"), false))
                                .child(div().text_size(px(12.)).text_color(mini_color).child("\u{2192}"))
                                .child(mini(tr("标题", "Title"), true)),
                        )
                        .child(
                            switch("pref-title-travel", title_glides_shown(on, enabled))
                                .disabled(!enabled)
                                .when(enabled, |s| s.on_click(cx.listener(|w, _, _, cx| {
                                    let next = if title_travel_on() { "off" } else { "" };
                                    w.set_pref(|p| p.title_travel = next.into(), cx);
                                }))),
                        )
                }).into_any_element(),
            ]))
            // 界面, then 文档: each font before its size, and the document theme last.
            .child(group("group-interface", Some(tr("界面", "Interface")), vec![
                self.font_row(FontTarget::Ui, tr("界面字体", "Interface font"), tr("界面按钮和菜单。你的正文仍用自己的字体。", "Buttons and menus. Your writing keeps its own font."), cx).into_any_element(),
                row(tr("界面字号", "Interface size"), None, {
                    let sel = match pr.ui_font.as_str() { "small" => 0, "large" => 2, _ => 1 };
                    let labels = ui_font_labels();
                    segmented("ui-font", &labels, sel,
                        |w, i, cx| w.set_pref(|p| p.ui_font = ["small", "", "large"][i].into(), cx), cx)
                }).into_any_element(),
            ]))
            .child(group("group-document", Some(tr("文档", "Note")), vec![
                self.font_row(FontTarget::Doc, tr("文档字体", "Note font"),
                    tr("正文和标题用这个字体，代码块仍用主题的等宽字体。", "Body text and headings use it; code keeps the theme's monospace face."), cx).into_any_element(),
                row(tr("其他段落变淡", "Dim other paragraphs"), None,
                    div().flex().items_center().gap(px(12.)).child(dim_preview).child(
                    switch("pref-fog", crate::settings::paragraph_focus()).on_click(cx.listener(|w, _, _, cx| {
                        let on = !crate::settings::paragraph_focus();
                        w.set_paragraph_focus(on, false, cx);
                    })))) .into_any_element(),
                row(tr("文档主题", "Note theme"), None, picker).into_any_element(),
                row_wrapped(tr("正文字号", "Text size"), None, {
                    let body = themes::active().num("page.size");
                    let pref = pr.doc_size.clone();
                    let pt = themes::doc_size_pt(&pref, body);
                    let preset = themes::DOC_PRESETS.iter().position(|n| themes::doc_size_pt(n, body) == pt);
                    let custom = DOC_CUSTOM.with(|c| c.get()) || preset.is_none();
                    let sel = if custom { 4 } else { preset.unwrap_or(1) };
                    let step = move |d: f32| move |w: &mut Workspace, _: &ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
                        let next = (pt + d).clamp(themes::DOC_MIN, themes::DOC_MAX);
                        if next != pt { w.set_doc_size_soon(format!("{next}"), cx) }
                    };
                    // never wider than the row: the presets take a second line on a phone
                    div().max_w_full().min_w_0().flex().flex_col().gap(px(10.))
                        // under its name on a phone, from the left edge; else at the row's end
                        .when(compact, |d| d.items_start())
                        .when(!compact, |d| d.items_end())
                        .child(segmented("doc-size", &[tr("小", "Small"), tr("标准", "Default"), tr("大", "Large"), tr("特大", "Extra large"), tr("自定义", "Custom")], sel,
                            move |w, i, cx| {
                                DOC_CUSTOM.with(|c| c.set(i == 4));
                                w.set_pref(|p| p.doc_size = if i == 4 { format!("{pt}") } else { themes::DOC_PRESETS[i].into() }, cx)
                            }, cx))
                        .when(custom, |d| d.child(div().flex_none().flex().items_center().gap(px(12.))
                            .child(button("doc-size-minus", "−").on_click(cx.listener(step(-1.))))
                            .child(div().w(px(56.)).flex().items_center().justify_center().text_size(px(theme::ui_font())).text_color(Theme::text()).child(format!("{pt} pt")))
                            .child(button("doc-size-plus", "+").on_click(cx.listener(step(1.))))))
                }).into_any_element(),
                row(tr("文档大纲", "Outline"), Some(tr("标题会列在页面旁边。没有标题的笔记没有可列的东西。", "Headings listed beside the page. A note without headings has nothing to list.").into()),
                    div().flex().items_center().gap(px(12.)).child(outline_preview).child(
                    switch("pref-outline", !pr.hide_outline).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.hide_outline = !p.hide_outline, cx))))).into_any_element(),
            ].into_iter().chain(THEME_CSS.then(|| {
                row(tr("主题 CSS", "Theme CSS"), Some(where_),
                    div().flex().items_center().gap(px(8.))
                        .when(customized || own, |d| d.child(link_button("theme-remove", if customized { tr("恢复默认", "Restore") } else { tr("删除", "Delete") })
                            .on_click(cx.listener(move |w, _, _, cx| w.remove_theme(&rm_id, cx)))))
                        .child(button("theme-duplicate", tr("复制为新主题", "Duplicate")).on_click(cx.listener(move |w, _, _, cx| w.duplicate_theme(&dup_id, cx))))
                        .when(!cfg!(target_os = "android"), |d| d.child(button("theme-edit", tr("编辑 CSS", "Edit CSS")).on_click(cx.listener(move |w, _, _, cx| w.edit_theme(&edit_id, cx)))))).into_any_element()
            })).collect()))
            .children(errors.into_iter().chain(warnings.into_iter().take(8).map(|w| format!("{}：{w}", tr("未生效", "Ignored")))).map(|e| div().px(px(4.)).text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 6.)).text_color(Theme::danger()).child(e)));
        // at large text a narrow window leaves the sample too little room beside the rows
        let text = crate::themes::system_text_scale();
        let beside_w = crate::design::menu::room_w()
            - if crate::delu_mobile::metrics::current().docked() {
                nav_w()
            } else {
                0.
            }
            - 460.
            - 48.;
        if compact || (text > 1.15 && beside_w < 280. * text) {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(SECTION_GAP))
                .child(rows)
                .child(sample)
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(48.))
                .child(
                    div()
                        .id("appearance-rows-scroll")
                        .w(px(460.))
                        .flex_none()
                        .h(px(1000.))
                        .overflow_y_scroll()
                        .child(rows),
                )
                .child(div().flex_1().min_w_0().child(sample))
                .into_any_element()
        }
    }

    /// 版本历史: the retention count is stored in the library, so every
    /// window sees it; the cached copy only avoids reading a file per frame.
    pub(crate) fn change_history_limit(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        let next = (self.store.history_limit() as i32 + delta).clamp(1, 30) as u32;
        if self.store.set_history_limit(next).is_err() {
            return;
        }
        self.history_limit = next;
        // Other windows cache the number for their settings page; saving
        // always reads the library, so this is display-only.
        for handle in cx
            .windows()
            .into_iter()
            .filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<Workspace>())
        {
            let _ = handle.update(cx, |ws, _, cx| {
                ws.history_limit = next;
                cx.notify()
            });
        }
        cx.notify();
    }

    /// Vault and files' groups (ux-simplify slice 10: the Library page is
    /// gone; its groups are General's second half, verbatim).
    fn library_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let reveal = crate::local_folders::show_in_files();
        let short = |root: &std::path::Path| {
            if cfg!(target_os = "windows") {
                root.display().to_string()
            } else {
                dirs::home_dir()
                    .and_then(|h| {
                        root.strip_prefix(h)
                            .ok()
                            .map(|r| format!("~/{}", r.display()))
                    })
                    .unwrap_or_else(|| root.display().to_string())
            }
        };
        // Every top-level folder alike, each with its own 回收站 and history.
        let folder_count = self.store.top_folders().len();
        let mut folders: Vec<AnyElement> = self
            .store
            .top_folders()
            .into_iter()
            .map(|(key, name, path, error)| {
                let (k, n, p) = (key.clone(), name.clone(), path.clone());
                // where a path means nothing, the folder's name above is all there is to say
                let at = crate::local_folders::paths_readable().then(|| short(&path));
                let sub: Option<SharedString> = match (at, error) {
                    (Some(at), Some(e)) => Some(format!("{at} · {}", diagnostic(&e)).into()),
                    (Some(at), None) => Some(at.into()),
                    (None, e) => e.map(|e| diagnostic(&e).into()),
                };
                row(
                    name,
                    sub,
                    div()
                        .flex_none()
                        .flex()
                        .gap(px(8.))
                        // no file manager to show it in on a phone or in a browser
                        .when(crate::local_folders::paths_readable(), |d| {
                            d.child(
                                button(SharedString::from(format!("reveal-{key}")), reveal)
                                    .on_click(move |_, _, cx| cx.reveal_path(&p)),
                            )
                        })
                        // A test run's one top-level folder (`DELU_HOME`) is fixed.
                        // and the only folder stays: a library with none is a dead end
                        .when(
                            folder_count > 1
                                && (std::env::var_os("DELU_HOME").is_none()
                                    || std::env::var_os("DELU_FOLDERS").is_some()),
                            |d| {
                                d.child(
                                    button(
                                        SharedString::from(format!("remove-{key}")),
                                        tr("移除", "Remove"),
                                    )
                                    .on_click(cx.listener(
                                        move |w, _, _, cx| {
                                            w.confirm = Some(crate::app::Confirm::RemoveFolder(
                                                k.clone(),
                                                n.clone(),
                                            ));
                                            cx.notify();
                                        },
                                    )),
                                )
                            },
                        ),
                )
                .into_any_element()
            })
            .collect();
        // 快速笔记保存到 (2.8): a choice once there is one to make.
        let open: Vec<(String, String)> = self
            .store
            .top_folders()
            .into_iter()
            .filter(|r| r.3.is_none())
            .map(|r| (r.0, r.1))
            .collect();
        if open.len() > 1 {
            let at = self
                .store
                .quick_note_folder()
                .and_then(|k| open.iter().position(|r| r.0 == k))
                .unwrap_or(0);
            let keys: Vec<String> = open.iter().map(|r| r.0.clone()).collect();
            folders.push(
                row(
                    tr("快速笔记保存到", "Quick notes go to"),
                    None,
                    self.select(
                        "quick-note-folder",
                        open.into_iter().map(|r| r.1).collect(),
                        at,
                        move |w, i, cx| {
                            let k = keys[i].clone();
                            w.set_pref(|p| p.quick_note_folder = k, cx)
                        },
                        cx,
                    ),
                )
                .into_any_element(),
            );
        }
        // A new folder is made in the system's own open panel (its 新建文件夹 button), not here.
        folders.push(row(tr("添加文件夹", "Add a folder"), Some(tr("原位使用电脑上的文件夹。要新建，在选择窗口里新建。", if cfg!(target_os = "android") { "Uses a folder on your phone where it is. New folder: make it in the picker." } else { "Uses a folder on your computer where it is. New folder: make it in the picker." }).into()),
            button("open-folder", tr("添加…", "Add…")).on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx)))).into_any_element());
        let field = |id: &'static str, f: &Entity<TextField>| {
            Field::new(id)
                .sized(FieldSize::Sm)
                .w(px(200.))
                .child(div().flex_1().min_w_0().child(f.clone()))
        };
        let drop_empty = prefs().quick_note_drop_empty;
        let quick = vec![
            row(tr("子文件夹", "Subfolder"), desc(tr("快速笔记文件夹里的文件夹。用 / 表示嵌套文件夹。", "Folder inside the quick notes folder. Use / for nested folders.")),
                field("quick-note-path", &self.quick_path_field)).into_any_element(),
            row(tr("名称格式", "Name format"), desc(tr("新快速笔记的标题：YYYY 年、MM 月、DD 日、HH 时、mm 分、ss 秒，方括号里的文字原样保留。留空则不命名。", "The title a new quick note gets: YYYY year, MM month, DD day, HH hour, mm minute, ss second; text in [brackets] stays as written. Empty: untitled.")),
                field("quick-note-name", &self.quick_name_field)).into_any_element(),
            row(tr("关闭时删除空白笔记", "Remove empty notes on close"), None,
                switch("pref-quick-drop-empty", drop_empty).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.quick_note_drop_empty = !p.quick_note_drop_empty, cx)))).into_any_element(),
        ];
        let mut groups: Vec<AnyElement> = vec![
            group("group-folders", Some(tr("文件夹", "Folders")), folders).into_any_element(),
            group(
                "group-quick-notes",
                Some(tr("快速笔记", "Quick notes")),
                quick,
            )
            .into_any_element(),
        ];
        #[cfg(not(target_family = "wasm"))]
        groups.extend(self.refused_group(cx));
        groups.extend(self.cli_group(cx));
        groups.push(group("group-library", None, vec![
                row(tr("回收站", "Trash"), Some(crate::localized_format!("删除的文档保留 {} 天后自动清除。", "Deleted notes are kept for {} days.", self.store.trash_days()).into()),
                    button("open-trash", tr("打开", "Open")).on_click(cx.listener(|w, _, _, cx| w.show_view(View::Trash, cx)))).into_any_element(),
                // #237: files no document (the Trash included) mentions.
                row(tr("未使用资源", "Unused assets"), Some(tr("没有任何文档引用的图片（回收站和历史版本也算）。确认前不移出任何东西。", "Images no note mentions, Trash and history included. Nothing moves until you confirm.").into()),
                    button("sweep-assets", tr("检查", "Check")).on_click(cx.listener(|w, _, window, cx| {
                        let root = crate::store::Store::active_dir();
                        let (live, outside, others) = w.sweep_inputs(window, cx);
                        cx.spawn(async move |this, cx| {
                            let sweep = cx.background_executor().spawn(async move { crate::store::Store::unused_assets_at(root, live, outside, others) }).await;
                            let _ = this.update(cx, |w, cx| match sweep {
                                Ok(files) if files.is_empty() => w.show_toast_kind(ui::ToastKind::Info, crate::settings::text("资源都在使用中"), cx),
                                Ok(files) => { w.confirm = Some(crate::app::Confirm::RemoveUnused(files)); cx.notify(); }
                                Err(e) => w.sweep_failed(&e, cx),
                            });
                        }).detach();
                    }))).into_any_element(),
                row(tr("版本历史", "Version history"),
                    Some(crate::localized_format!("每篇文档保留的历史版本数（1–30 份）；同步备份已用 {} MB（上限 {} MB）", "Snapshots kept for each note (1–30); sync backups using {} of {} MB", mb_text(self.store.history_pinned_bytes()), mb_text(delu_doc::versions::PINNED_BUDGET)).into()),
                    div().flex_none().flex().items_center().gap(px(12.))
                        .child(button("history-minus", "−").on_click(cx.listener(|w, _, window, cx| w.change_history_limit(-1, window, cx))))
                        .child(div().w(px(40.)).flex().items_center().justify_center().text_size(px(theme::ui_font())).text_color(Theme::text()).child(self.history_limit.to_string()))
                        .child(button("history-plus", "+").on_click(cx.listener(|w, _, window, cx| w.change_history_limit(1, window, cx))))).into_any_element(),
            ]).into_any_element());
        groups
    }

    fn about_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let built = crate::buildinfo::built_at();
        div().w_full().flex().flex_col().gap(px(SECTION_GAP)).child(div().w_full().pt(px(24.)).flex().flex_col().items_center().gap(px(10.))
            .child(img(about_icon()).size(px(88.)))
            .child(div().text_size(px(20.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child("Delupad"))
            // wraps when it must: the version is one long word, broken where the line ends, and
            // the Copy button goes under it
            .child(div().w_full().flex().flex_wrap().items_center().justify_center().gap(px(8.))
                .child(div().debug_selector(|| "about-version-text".into()).min_w_0().max_w_full().text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 5.)).text_color(Theme::text_caption()).child(format!("{} {}", tr("版本", "Version"), crate::buildinfo::display())))
                .child(button("copy-version", tr("复制", "Copy")).on_click(cx.listener(|w, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::buildinfo::display()));
                    w.show_toast(tr("版本号已复制", "Version copied"), cx);
                }))))
            .children(built.map(|time| div().text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 5.)).text_color(Theme::text_caption()).child(format!("{} {}", tr("构建于", "Built"), time))))
            .children(crate::install_source::update_step(crate::install_source::here()).map(|step| {
                // The version row's shape: caption text, then a Copy button when the step is a command.
                div().debug_selector(|| "about-update".into()).w_full().max_w(px(600.)).flex().items_center().justify_center().gap(px(8.))
                    .child(div().min_w_0().flex_shrink(1.).text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 5.)).text_color(Theme::text_caption()).text_center().child(step.line))
                    .children(step.command.map(|command| button("copy-update", tr("复制", "Copy")).debug_name("about-update-copy").on_click(cx.listener(move |w, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.to_owned()));
                        w.show_toast(tr("命令已复制", "Command copied"), cx);
                    }))))
            }))
            .child(div().text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).text_color(Theme::text_caption()).child(tr("本地优先的笔记应用：无需账号，文档就是你电脑上的文件。", "Delupad is a writing app where Delu reads your drafts and asks questions, but never writes a word. Your notes stay plain Markdown files in a folder you own."))))
            // The welcome notes of this version beside the ones there are (an older library's, maybe).
            .child(group("group-guide", None, crate::changelog::about_row(cx).into_iter().chain([
                row(tr("教程", "Tutorial"), desc(tr("「一页编辑器导览」：一页可玩的入门，改坏也没关系。", "“A short tour of the editor”: a one-page playground; nothing there is precious.")),
                    button("open-tutorial", tr("打开教程", "Open the tutorial")).on_click(cx.listener(|w, _, window, cx| w.open_tutorial(window, cx)))).into_any_element(),
                row(tr("开始指南", "Welcome notes"), desc(tr("把这个版本的开始指南放进一个新文件夹，已有的指南和文档不变。", "Puts this version’s welcome notes in a new folder; your existing notes stay as they are.")),
                    button("import-guide", tr("导入最新的开始指南", "Import the welcome notes")).on_click(cx.listener(|w, _, window, cx| w.import_welcome(window, cx)))).into_any_element()]).collect()))
            .child(self.acknowledgements_group(cx))
            .child(self.remove_data_group(cx))
            .into_any_element()
    }

    /// About's Acknowledgements row: shows the bundled third-party notices under the row.
    /// One code path for desktop, phone and web, so the notices are there on every platform;
    /// the text is the repo's THIRD_PARTY_NOTICES.md compiled in, links shown as link text.
    fn acknowledgements_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.about_notices_open;
        let mut body = div().flex().flex_col().child(row(
            tr("Acknowledgements", "Acknowledgements"),
            desc(tr(
                "Licences of the software Delupad is built on.",
                "Licences of the software Delupad is built on.",
            )),
            button(
                "about-acknowledgements",
                if open {
                    tr("Hide", "Hide")
                } else {
                    tr("Show", "Show")
                },
            )
            .debug_name("about-acknowledgements")
            .on_click(cx.listener(|w, _, _, cx| {
                w.about_notices_open = !w.about_notices_open;
                cx.notify();
            })),
        ));
        if open {
            body = body.child(
                div()
                    .debug_selector(|| "about-notices".into())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .pt(px(6.))
                    .text_size(px(theme::ui_font_small()))
                    .line_height(px(theme::ui_font_small() + 6.))
                    .text_color(Theme::text_caption())
                    .children(
                        plain_notices(THIRD_PARTY_NOTICES)
                            .into_iter()
                            .map(|p| ui::ui_para(p).into_any_element()),
                    ),
            );
        }
        group(
            "group-acknowledgements",
            None,
            vec![body.into_any_element()],
        )
        .into_any_element()
    }

    /// 关于's last row: removing this app's data. Desktop and phone share this page, so they
    /// share the row and the sheet. Hidden on the web (the notes themselves are in browser
    /// storage) and on Android (the library is in app storage, where a removal that keeps the
    /// notes cannot work: the system's Clear storage is the way, and it removes notes too).
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    fn remove_data_group(&self, cx: &mut Context<Self>) -> AnyElement {
        group(
            "group-remove-data",
            None,
            vec![
                row(
                    tr("移除 Delupad 的数据…", "Remove Delupad's data…"),
                    Some(
                        tr(
                            "删除这个应用的设置、登录和缓存，然后退出。你的笔记不会删除。",
                            "Deletes this app's settings, sign-ins and caches, then quits. Your notes are not deleted.",
                        )
                        .into(),
                    ),
                    Button::destructive("remove-data")
                        .debug_name("remove-data")
                        .sized(ButtonSize::Sm)
                        .label(tr("移除…", "Remove…"))
                        .on_click(cx.listener(|w, _, _, cx| {
                            let plan = w.remove_data_plan();
                            w.confirm = Some(crate::app::Confirm::RemoveData(
                                crate::remove_data::Ask::new(plan),
                            ));
                            cx.notify();
                        })),
                )
                .into_any_element(),
            ],
        )
        .into_any_element()
    }

    /// The web and Android build draw no row (see the native one).
    #[cfg(any(target_family = "wasm", target_os = "android"))]
    fn remove_data_group(&self, _cx: &mut Context<Self>) -> AnyElement {
        div().into_any_element()
    }

    /// What "Remove Delupad's data…" asks about: every note folder, the app data and caches
    /// this run uses, and what the sheet warns about.
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    pub(crate) fn remove_data_plan(&self) -> crate::remove_data::Plan {
        let notes = self.store.top_folders().into_iter().map(|r| r.2);
        let library = crate::store::Store::legacy_dir();
        let mut data = vec![delu_doc::app_dirs::data_dir()];
        // Tests run against the temp root only: never the real home.
        #[cfg(target_os = "macos")]
        if !cfg!(test)
            && let Some(home) = dirs::home_dir()
        {
            // Builds before the sandbox kept it here, and the sandboxed app's container is
            // another copy of the same data.
            data.push(home.join("Library/Application Support/delu-pad"));
            // The log folder (redacted, but Delupad's data all the same).
            data.push(home.join("Library/Logs/delu-pad"));
            if let Some(container) = delu_doc::app_dirs::macos_container_data_dir(&home) {
                // <container>/Data/Library/Logs/delu-pad (the sandboxed log folder).
                if let Some(data_root) = container
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::parent)
                {
                    data.push(data_root.join("Library/Logs/delu-pad"));
                }
                data.push(container);
            }
        }
        data.push(delu_doc::app_dirs::cache_dir());
        crate::remove_data::Plan::build(notes.chain(std::iter::once(library)), data)
    }

    /// Confirms "Remove Delupad's data": removes the app data and Delupad's own credential
    /// items, then quits. Stays open with the error when something could not go.
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    pub(crate) fn remove_data(&mut self, ask: crate::remove_data::Ask, cx: &mut Context<Self>) {
        if self.remove_data_now(ask, &crate::remove_data::Keychain, cx) {
            cx.quit();
        }
    }

    /// The removal itself, without the quit: flush everything that writes
    /// under the app data folder, set the flag that keeps the quit hooks from
    /// writing it back, then remove. False (and nothing removed, or the flag
    /// cleared again) when a flush or the removal itself failed.
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    pub(crate) fn remove_data_now(
        &mut self,
        ask: crate::remove_data::Ask,
        creds: &dyn crate::remove_data::Credentials,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.store.file_task_busy() {
            self.show_toast_kind(
                crate::ui::ToastKind::Info,
                tr(
                    "正在处理文件，请稍候再试",
                    "Still working on files. Please try again in a moment.",
                ),
                cx,
            );
            return false;
        }
        self.settle_tree_writes(cx);
        // The open note saves beside itself now, while its folder still exists.
        if !self.flush(cx) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                tr(
                    "保存失败，尚未移除任何数据",
                    "Could not save, so nothing was removed",
                ),
                cx,
            );
            return false;
        }
        if !self.flush_view_state(cx) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                tr(
                    "阅读位置保存失败，尚未移除任何数据",
                    "Could not save the reading position, so nothing was removed",
                ),
                cx,
            );
            return false;
        }
        if !self.sync_on_quit(cx) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                tr(
                    "同步提交失败，尚未移除任何数据",
                    "Could not commit the pending sync, so nothing was removed",
                ),
                cx,
            );
            return false;
        }
        // Set before anything is deleted, so no writer runs under the data
        // folder afterwards; cleared again if the removal fails and the app
        // stays open.
        cx.set_global(crate::app::DataRemoved);
        // Rebuilt here, not the sheet's plan: a note folder moved or added
        // while the sheet was open is protected at its new place.
        let plan = self.remove_data_plan();
        let report = crate::remove_data::remove(&plan, ask.sidecars, creds);
        // The keychain was emptied past the sync store: what it read goes too.
        Self::dsync_forget_keys(cx);
        if report.ok() {
            true
        } else {
            cx.remove_global::<crate::app::DataRemoved>();
            let msg = report.errors.join("; ");
            self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
            false
        }
    }
}

/// The third-party notices file from the repo root, shown by About's Acknowledgements row
/// on every platform: the upstream fork's MIT notice, kept verbatim there.
pub(crate) const THIRD_PARTY_NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");

/// `THIRD_PARTY_NOTICES` as display paragraphs: wrapped lines joined into one line each and
/// markdown links shown as their link text, so the notice reads as prose in the app.
pub(crate) fn plain_notices(md: &str) -> Vec<String> {
    md.split("\n\n")
        .filter_map(|para| {
            let joined = para
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let joined = joined.trim();
            if joined.is_empty() {
                None
            } else {
                Some(markdown_link_text(joined))
            }
        })
        .collect()
}

/// `[text](url)` becomes `text`; anything else is kept as it is.
fn markdown_link_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(mid) = after.find("](") else {
            out.push_str(&rest[open..]);
            return out;
        };
        let Some(end) = after[mid + 2..].find(')') else {
            out.push_str(&rest[open..]);
            return out;
        };
        out.push_str(&after[..mid]);
        rest = &after[mid + 2 + end + 1..];
    }
    out.push_str(rest);
    out
}

/// The app icon resampled once to 176px, its size at 88pt on a 2x screen.
/// GPUI samples images bilinearly without mipmaps, so the 1024px file shrunk
/// 5.8× on the GPU skips most of its pixels and the edges come out jagged.
/// On a 1x screen the 2:1 step is still an exact box filter.
pub(crate) fn about_icon() -> ImageSource {
    const PATH: &str = "branding/app-icon.png";
    static ICON: LazyLock<Option<Arc<RenderImage>>> = LazyLock::new(|| {
        let bytes = crate::assets::get(PATH)?;
        let mut buf = image::imageops::resize(
            &image::load_from_memory(bytes).ok()?.into_rgba8(),
            176,
            176,
            image::imageops::FilterType::Lanczos3,
        );
        for px in buf.pixels_mut() {
            px.0.swap(0, 2);
        }
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
    });
    match &*ICON {
        Some(icon) => icon.clone().into(),
        None => PATH.into(),
    }
}

pub fn label(text: impl AsRef<str>) -> String {
    localize(text.as_ref()).to_string()
}

pub fn text(text: &str) -> &str {
    localize(text)
}

/// A UI string keyed by its Chinese original, in the interface's language: the key itself
/// when the locale is Chinese, else its English text; an unknown key is returned as is.
pub(crate) fn localize(text: &str) -> &str {
    if locale_zh() {
        return text;
    }
    match text {
        "我的文档" => "My library",
        "置顶" => "Pinned",
        "收藏" => "Favorites",
        "设置" => "Settings",
        "新建" => "New",
        "新建文档" => "New note",
        "搜索" => "Search",
        "搜索文档…" => "Search notes…",
        "搜索文档..." => "Search notes...",
        "最近访问" => "Recently visited",
        "最近访问时间" => "Last visited",
        "最近修改时间" => "Last modified",
        "创建时间" => "Date created",
        "修改时间" => "Date modified",
        "文档名称" => "Note name",
        "名称" => "Name",
        "回收站" => "Trash",
        "存储管理" => "Storage",
        "更多" => "More",
        "返回" => "Back",
        "取消" => "Cancel",
        "确定" => "OK",
        "删除" => "Delete",
        "移到回收站" => "Move to Trash",
        "恢复" => "Restore",
        "清空回收站" => "Empty Trash",
        "永久删除" => "Delete permanently",
        "彻底删除" => "Delete permanently",
        "重命名" => "Rename",
        "创建副本" => "Duplicate",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "剪切" => "Cut",
        "全选" => "Select all",
        "导入" => "Import",
        "导出" => "Export",
        "下载" => "Download",
        "取消置顶" => "Unpin",
        "文档信息" => "Note information",
        "快捷键" => "Keyboard shortcuts",
        "最近浏览" => "Recently viewed",
        "所有文档" => "All notes",
        "按名称" => "By name",
        "上次浏览" => "Last viewed",
        "创建" => "Created",
        "修改" => "Modified",
        "访问" => "Visited",
        "文档标题" => "Note title",
        "暂无文档" => "No notes yet",
        "没有找到相关文档" => "No notes found",
        "左对齐" => "Align left",
        "居中对齐" => "Align center",
        "右对齐" => "Align right",
        "正文" => "Text",
        "一级标题" => "Heading 1",
        "二级标题" => "Heading 2",
        "三级标题" => "Heading 3",
        "四级标题" => "Heading 4",
        "五级标题" => "Heading 5",
        "六级标题" => "Heading 6",
        "加粗" => "Bold",
        "斜体" => "Italic",
        "下划线" => "Underline",
        "删除线" => "Strikethrough",
        "行内代码" => "Inline code",
        "链接" => "Link",
        "代码块" => "Code block",
        "无序列表" => "Bulleted list",
        "有序列表" => "Numbered list",
        "任务" => "Task",
        "待办事项" => "To-do list",
        "引用" => "Quote",
        "分割线" => "Divider",
        "高亮块" => "Callout",
        "图片" => "Image",
        "表格" => "Table",
        "分栏" => "Columns",
        "基础" => "Basic",
        "常用" => "Common",
        "更多类型" => "More blocks",
        "文字颜色" => "Text color",
        "背景颜色" => "Background color",
        "边框颜色" => "Border color",
        "添加图标" => "Add icon",
        "自动换行" => "Wrap lines",
        "取消换行" => "Unwrap lines",
        "文档库内搜索" => "Search notes",
        "网页搜索" => "Search the web",
        "展开" => "Expand",
        "收起" => "Collapse",
        "选择语言" => "Choose language",
        "视频或文件" => "Video or file",
        "清除格式" => "Clear formatting",
        "转换为" => "Turn into",
        "向上插入" => "Insert above",
        "向下插入" => "Insert below",
        "保存" => "Save",
        "关闭" => "Close",
        "缩进和对齐" => "Indent and align",
        "缩进" => "Indent",
        "颜色" => "Color",
        "在下方添加" => "Add below",
        "分隔线" => "Divider",
        "团队协作" => "Collaboration",
        "小应用" => "Widgets",
        "按钮" => "Button",
        "子页面列表" => "Child pages",
        "日期提醒" => "Date reminder",
        "倒计时" => "Countdown",
        "公式" => "Equation",
        "Craft for macOS 的文档样式：SF Pro 15 / 22，虚点分隔线，蓝色强调。" => {
            "Craft-style typography: SF Pro 15 / 22, dotted dividers and blue accents."
        }
        "飞书文档的正文样式：16 / 26，标题 Medium，蓝色链接。" => {
            "Feishu-style typography: 16 / 26 body text, medium headings and blue links."
        }
        "Notion 的默认浅色页面：暖灰正文、紧凑的块、灰底红字的行内代码、深色引用竖线。" => {
            "Warm gray text, compact blocks, red inline code and dark quote borders."
        }
        "Obsidian 默认主题的浅色模式：紫色强调、浅灰列表符号、更大的标题与段落间距。" => {
            "Purple accents, subtle list markers and generous heading and paragraph spacing."
        }
        "阅读模式切回编辑" => "Switch from reading to editing",
        "复制 / 剪切 / 粘贴" => "Copy / Cut / Paste",
        "逐字扩选" => "Extend selection by character",
        "逐行扩选" => "Extend selection by line",
        "选到行首 / 行尾" => "Select to start / end of line",
        "选到文档开头 / 结尾" => "Select to start / end of note",
        "# 空格" => "# Space",
        "## 空格" => "## Space",
        "### 空格" => "### Space",
        "1. 空格" => "1. Space",
        "- 空格 或 * 空格" => "- Space or * Space",
        "任务列表" => "To-do list",
        "[] 空格" => "[] Space",
        "增加缩进" => "Increase indent",
        "减少缩进" => "Decrease indent",
        "> 空格" => "> Space",
        "代码" => "Code",
        "`代码`" => "`code`",
        "``` 空格 或 ``` 代码语言 空格" => "``` Space or ``` language Space",
        "**文字** 空格" => "**text** Space",
        "*文字* 空格" => "*text* Space",
        "~文字~ 空格" => "~text~ Space",
        "~~文字~~ 空格" => "~~text~~ Space",
        "$$文字$$" => "$$text$$",
        "转为公式" => "Convert to equation",
        "只有同一段里的文字能转为公式" => {
            "Only text within one paragraph can become an equation"
        }
        "--- 或 ***" => "--- or ***",
        "⌥ 点击" => "Alt+click",
        "阅读模式" => "Reading mode",
        "已切换为阅读模式" => "Switched to reading mode",
        "已切换为编辑模式" => "Switched to editing mode",
        "编辑" => "Edit",
        "可编辑文档" => "Edit this note",
        "阅读" => "Read",
        "仅查看或评论文档" => "View this note",
        "键盘快捷键" => "Keyboard shortcuts",
        "Markdown 是一种快速输入带格式文本的方式，让你书写文档时行云流水，一气呵成，例如输入#空格，即可输入一级标题。" => {
            "Markdown lets you format text as you type. For example, type # followed by Space to create a heading."
        }
        "页宽设置" => "Page width",
        "查找和替换" => "Find and replace",
        "从“置顶”移除" => "Unpin",
        "添加到“置顶”" => "Pin",
        "打印" => "Print",
        "复制为 Markdown" => "Copy as Markdown",
        "粘贴为纯文本" => "Paste as plain text",
        "插入链接" => "Insert link",
        "插入" => "Insert",
        "对齐" => "Align",
        "上移块" => "Move block up",
        "下移块" => "Move block down",
        "上移" => "Move up",
        "下移" => "Move down",
        "复制文件地址" => "Copy file path",
        "已复制文件地址" => "File path copied",
        "已复制图片" => "Image copied",
        "已复制为 Markdown" => "Copied as Markdown",
        "为当前窗口选择合适页宽" => "Page width",
        "默认" => "Default",
        "较宽" => "Wide",
        "全宽" => "Full width",
        "几秒前" => "a few seconds ago",
        "今天" => "Today",
        "昨天" => "Yesterday",
        "天" => "d",
        "时" => "h",
        "分" => "min",
        "秒" => "s",
        "无效公式" => "Invalid equation",
        "目录下暂无子页面" => "No child pages yet",
        "切换为宫格视图" => "Switch to grid view",
        "切换为列表视图" => "Switch to list view",
        "当前列表暂无内容" => "Nothing here yet",
        "标题" => "Title",
        "类型" => "Kind",
        "退出" => "Exit",
        "退出批量操作" => "Exit selection mode",
        "点击展开" => "Click to expand",
        "点击折叠" => "Click to collapse",
        "批量操作" => "Select notes",
        "批量管理" => "Select several",
        "无法选中，选择的页面数已到达上限" => "Selection limit reached",
        "在新窗口中打开" => "Open in new window",
        "搜索目标位置" => "Search destinations",
        "移动成功" => "Moved",
        "无搜索结果" => "No results",
        "移动到…" => "Move to…",
        "信息与数据" => "Information and data",
        "概览" => "Overview",
        "最近修改" => "Last modified",
        "文档统计" => "Note statistics",
        "总字数" => "Words",
        "总字符数" => "Characters",
        "大小" => "Size",
        "打印超时，请稍后重试" => "Printing timed out. Please try again.",
        "打印失败，请重试" => "Printing failed. Please try again.",
        "需要 Microsoft Edge WebView2 运行时" => {
            "Requires the Microsoft Edge WebView2 Runtime"
        }
        "没有找到匹配的结果，尝试其他关键词进行搜索" => {
            "No results. Try another search term."
        }
        "请先关闭正在编辑这些文档的其他窗口，再删除" => {
            "Close other windows editing these notes before deleting them."
        }
        "删除成功" => "Deleted",
        "资源都在使用中" => "All assets are in use",
        "已添加到“置顶”" => "Pinned",
        "已从“置顶”移除" => "Unpinned",
        "保存失败" => "Save failed",
        "搜索(⌘ + J)" => "Search (⌘ + J)",
        "导出失败，请重试" => "Export failed. Please try again.",
        "正在导出文档" => "Exporting note",
        "文档打印中" => "Printing note",
        "文件格式不支持" => "Unsupported file format",
        "导入失败，请检查文件格式" => "Import failed. Check the file format.",
        "导出 Markdown 设置" => "Export Markdown",
        "内容范围" => "Content",
        "仅文本（不含图片和附件）" => "Text only (no images or attachments)",
        "所有内容" => "All content",
        "即将彻底删除" => "Deleting soon",
        "回收站暂无内容" => "Trash is empty",
        "位置" => "Location",
        "剩余时间" => "Time remaining",
        "恢复成功" => "Restored",
        "已彻底删除" => "Permanently deleted",
        "清空" => "Empty",
        "已清空回收站" => "Trash emptied",
        "清理未使用资源" => "Remove unused assets",
        "移出" => "Remove",
        "确认清空回收站？" => "Empty the Trash?",
        "确认恢复？" => "Restore this note?",
        "确认后将恢复至原位置" => "The note will be restored to its original location.",
        "确认彻底删除？" => "Delete this note for good?",
        "彻底删除后，该页面及其子页面将无法恢复" => {
            "This note and the notes inside it cannot be recovered after you delete them for good."
        }
        "文档保存失败" => "Could not save note",
        "重试" => "Retry",
        "放弃修改" => "Discard changes",
        "Delupad · 快速笔记" => "Delupad · Quick note",
        "没有匹配结果，换个关键词试试吧" => "No results. Try another search term.",
        "此文档已被删除" => "This note was deleted",
        "表情符号" => "Emoji",
        "动物" => "Animals",
        "食物" => "Food",
        "活动" => "Activities",
        "地点" => "Places",
        "物件" => "Objects",
        "符号" => "Symbols",
        "最近" => "Recent",
        "随机" => "Random",
        "移除" => "Remove",
        "输入“/”快速插入内容" => "Type / to insert content",
        "点击更换图标" => "Click to change icon",
        "请输入标题" => "Enter a title",
        "确认" => "Confirm",
        "文本" => "Text",
        "复制原始网页链接" => "Copy original link",
        "链接已复制到剪贴板" => "Link copied to clipboard",
        "编辑链接" => "Edit link",
        "移除链接" => "Remove link",
        "展示文档信息" => "Show note information",
        "更换图标" => "Change icon",
        "新增分栏" => "Add column",
        "图片格式仅支持 jpeg、jpg、png、gif、webp、bmp" => {
            "Supported image formats: JPEG, JPG, PNG, GIF, WebP and BMP"
        }
        "识别图片宽高失败" => "Could not read image dimensions",
        "上传图片大小不能超过 20 MB" => "Images must be 20 MB or smaller",
        "文件不存在" => "File not found",
        "文件夹不存在" => "Folder not found",
        "这个文件夹在文档库里，它的内容已经在我的文档中" => {
            "This folder is inside the library; its notes are already in My library"
        }
        "加载失败，" => "Could not load. ",
        "点击重试" => "Retry",
        "图片过小，请放大后重试" => "Image too small. Enlarge it and try again.",
        "保存裁剪" => "Save crop",
        "裁剪" => "Crop",
        "重置图片" => "Reset image",
        "编辑描述" => "Edit caption",
        "添加描述" => "Add caption",
        "上一张" => "Previous image",
        "下一张" => "Next image",
        "缩小" => "Zoom out",
        "放大" => "Zoom in",
        "适应页面" => "Fit to page",
        "原始尺寸" => "Actual size",
        "旋转" => "Rotate",
        "红色" => "Red",
        "橙色" => "Orange",
        "黄色" => "Yellow",
        "绿色" => "Green",
        "蓝色" => "Blue",
        "紫色" => "Purple",
        "灰色" => "Gray",
        "倒计时已结束" => "Countdown finished",
        "设置的倒计时时间必须晚于当前 GMT+8 的时间" => "Choose a future time.",
        "输入倒计时时长" => "Enter duration",
        "选择具体日期" => "Choose date and time",
        "倒计时结束时显示气泡提醒" => "Show a notification when the countdown ends",
        "倒计时设置" => "Countdown settings",
        "一" => "Mon",
        "二" => "Tue",
        "三" => "Wed",
        "四" => "Thu",
        "五" => "Fri",
        "六" => "Sat",
        "日" => "Sun",
        "周一" => "Mon",
        "周二" => "Tue",
        "周三" => "Wed",
        "周四" => "Thu",
        "周五" => "Fri",
        "周六" => "Sat",
        "周日" => "Sun",
        "事件发生时" => "At time of event",
        "提前 5 分钟" => "5 minutes before",
        "提前 15 分钟" => "15 minutes before",
        "提前 30 分钟" => "30 minutes before",
        "提前 1 小时" => "1 hour before",
        "提前 2 小时" => "2 hours before",
        "提前 1 天" => "1 day before",
        "提前 2 天" => "2 days before",
        "提前 1 周" => "1 week before",
        "当天 (09:00)" => "Same day (09:00)",
        "提前 1 天 (09:00)" => "1 day before (09:00)",
        "提前 2 天 (09:00)" => "2 days before (09:00)",
        "提前 1 周 (09:00)" => "1 week before (09:00)",
        "当天 (18:00)" => "Same day (18:00)",
        "明天" => "Tomorrow",
        "设置时间" => "Set time",
        "提醒" => "Reminder",
        "收起目录" => "Hide table of contents",
        "展开目录" => "Show table of contents",
        "#### 空格" => "#### Space",
        "##### 空格" => "##### Space",
        "列" => "columns",
        "行" => "rows",
        "插入列" => "Insert column",
        "插入行" => "Insert row",
        "添加 LaTeX 公式" => "Add LaTeX equation",
        "上一处" => "Previous match",
        "下一处" => "Next match",
        "查找" => "Find",
        "替换为" => "Replace with",
        "全部替换" => "Replace all",
        "正则表达式" => "Regular expression",
        "正则有误" => "Invalid regex",
        "替换" => "Replace",
        "请输入代码块名称" => "Enter code block name",
        "输入图片描述" => "Enter image caption",
        "新编号为" => "Start at",
        "继续之前的编号" => "Continue numbering",
        "开始新列表" => "Start new list",
        "修改编号值" => "Change list number",
        "未能找到相关结果" => "No results found",
        "插入支持富文本的表格" => "Insert a rich text table",
        "选择栏数" => "Choose number of columns",
        "字体颜色" => "Text color",
        "恢复默认" => "Reset to default",
        "填充颜色" => "Fill color",
        "按 ESC 完成输入" => "Press Esc to finish",
        "无匹配结果" => "No matches",
        "粗体" => "Bold",
        "**文本** 空格" => "**text** Space",
        "~~文本~~ 空格" => "~~text~~ Space",
        "*文本* 空格" => "*text* Space",
        "~文本~ 空格" => "~text~ Space",
        "拆分单元格" => "Split cells",
        "合并单元格" => "Merge cells",
        "单元格背景颜色" => "Cell background",
        "删除列" => "Delete columns",
        "删除行" => "Delete rows",
        "上方插入行" => "Insert row above",
        "下方插入行" => "Insert row below",
        "左侧插入列" => "Insert column left",
        "右侧插入列" => "Insert column right",
        "清空内容" => "Clear contents",
        "删除表格" => "Delete table",
        "顶部对齐" => "Align top",
        "垂直居中" => "Align middle",
        "底部对齐" => "Align bottom",
        "标题行" => "Header row",
        "标题列" => "Header column",
        "均分列宽" => "Distribute columns evenly",
        "粘贴或输入链接" => "Paste or enter a link",
        "输入文本" => "Enter text",
        "在文档内查找" => "Find in note",
        "请输入文字" => "Enter text",
        "编号" => "Number",
        "请输入公式" => "Enter an equation",
        "插入图片" => "Insert image",
        "请输入按钮" => "Enter button text",
        "请输入链接地址" => "Enter link URL",
        "按钮不能为空" => "Button text is required",
        "按钮文字不能超过 200 个字" => "Button text must be 200 characters or fewer",
        "超链接不合法，请重新输入" => "Enter a valid URL.",
        "当前位置暂不支持该功能" => "This action is not available here.",
        "按钮文字" => "Button text",
        "按钮颜色" => "Button color",
        "执行操作" => "Action",
        "超链接地址" => "Link URL",
        "选择按钮类型" => "Choose button type",
        "无法播放" => "Cannot play",
        "暂停" => "Pause",
        "播放" => "Play",
        "取消静音" => "Unmute",
        "静音" => "Mute",
        "预览" => "Preview",
        "全屏" => "Full screen",
        "文本视图" => "Text view",
        "卡片视图" => "Card view",
        "预览视图" => "Preview view",
        "插入视频或文件" => "Insert video or file",
        "文件读取失败" => "Could not read file",
        "未命名文档" => "Untitled",
        // 数据库
        "查看" => "Open",
        "退出全屏" => "Exit full screen",
        "上周" => "Last week",
        "上月" => "Last month",
        "下周" => "Next week",
        "下月" => "Next month",
        "不为空" => "Is not empty",
        "不包含" => "Does not contain",
        "不展示" => "None",
        "不等于" => "Is not",
        "业务" => "Business",
        "中等" => "Medium",
        "为空" => "Is empty",
        "人员" => "Person",
        "人民币" => "Chinese yuan",
        "任一" => "any",
        "位" => "places",
        "低" => "Short",
        "俄罗斯卢布" => "Russian ruble",
        "修改字段/列" => "Edit field",
        "倒序" => "Descending",
        "允许关联多条记录" => "Allow linking to multiple records",
        "全部展开" => "Expand all",
        "全部折叠" => "Collapse all",
        "全部显示" => "Show all",
        "全部隐藏" => "Hide all",
        "公式内容" => "Formula",
        "公式有效" => "Formula is valid",
        "关联" => "Link",
        "关联到" => "Link to",
        "关联字段" => "Link field",
        "关联的数据库" => "Linked database",
        "具体日期" => "Exact date",
        "冻结至此字段/列" => "Freeze up to this field",
        "函数" => "Functions",
        "分组" => "Group",
        "创建于" => "Created",
        "删除字段/列" => "Delete field",
        "主字段作为记录标题保留" => "Kept as each record’s title",
        "撤销可以恢复。" => "Undo brings it back.",
        "删除数据库" => "Delete database",
        "删除视图" => "Delete view",
        "删除记录" => "Delete record",
        "删除选项" => "Delete option",
        "加拿大元" => "Canadian dollar",
        "包含" => "Contains",
        "千分位" => "Thousands separator",
        "千分位（小数点）" => "Thousands separator (decimal)",
        "单选" => "Single select",
        "印度卢比" => "Indian rupee",
        "原样引用" => "Original values",
        "去重" => "Unique values",
        "双向关联" => "Two-way link",
        "取消冻结" => "Unfreeze",
        "取消选择" => "Deselect",
        "合并文本" => "Join text",
        "向上插入 1 行" => "Insert row above",
        "向下插入 1 行" => "Insert row below",
        "向右插入字段/列" => "Insert field right",
        "向左插入字段/列" => "Insert field left",
        "唯一值" => "Unique",
        "地理位置" => "Location",
        "填色" => "Color",
        "复制为 Markdown 表格" => "Copy as Markdown table",
        "复制字段/列" => "Duplicate field",
        "复制视图" => "Duplicate view",
        "复选框" => "Checkbox",
        "多维表格" => "Base",
        "多选" => "Multiple select",
        "大于" => "Greater than",
        "大于或等于" => "Greater than or equal",
        "字段与函数" => "Fields and functions",
        "字段引用" => "Field references",
        "字段格式" => "Format",
        "字段类型" => "Field type",
        "字段配置" => "Fields",
        "导入 CSV 为新数据库" => "Import CSV as new database",
        "导出为 CSV" => "Export as CSV",
        "小于" => "Less than",
        "小于或等于" => "Less than or equal",
        "小数位数" => "Decimal places",
        "已勾选" => "Checked",
        "已填写" => "Filled",
        "已填写占比" => "Percent filled",
        "巴西雷亚尔" => "Brazilian real",
        "常规" => "General",
        "平均值" => "Average",
        "成员" => "Members",
        "所有" => "all",
        "按 A 到 Z 排序" => "Sort A to Z",
        "按 Z 到 A 排序" => "Sort Z to A",
        "按此字段分组" => "Group by this field",
        "按此字段筛选" => "Filter by this field",
        "排序" => "Sort",
        "搜索记录" => "Search records",
        "数字" => "Number",
        "数字格式" => "Number format",
        "数据库" => "Database",
        "整数" => "Integer",
        "新增字段" => "Add field",
        "新增记录" => "Add record",
        "新建数据库" => "New database",
        "新建视图" => "New view",
        "新建选项" => "Create option",
        "新记录默认填入创建日期" => "Default to the creation date",
        "无法读取数据库" => "Could not read the database",
        "无结果" => "No results",
        "日历" => "Calendar",
        "日历视图" => "Calendar view",
        "日期格式" => "Date format",
        "早于" => "Is before",
        "显示时间" => "Include time",
        "晚于" => "Is after",
        "最后更新于" => "Last modified",
        "最后更新时间" => "Last modified time",
        "最大值" => "Max",
        "最大分值" => "Maximum",
        "最小值" => "Min",
        "最早" => "Earliest",
        "最晚" => "Latest",
        "未分类" => "Uncategorized",
        "未勾选" => "Unchecked",
        "未命名数据库" => "Untitled database",
        "未命名记录" => "Untitled record",
        "未填写" => "Empty",
        "未填写占比" => "Percent empty",
        "未来 30 天内" => "Next 30 days",
        "未来 7 天内" => "Next 7 days",
        "本周" => "This week",
        "本月" => "This month",
        "条码" => "Barcode",
        "查找引用" => "Lookup",
        "查找或创建选项" => "Find or create an option",
        "查看详情" => "Open record",
        "打开链接" => "Open link",
        "⌘ + 点击" => "⌘ + click",
        "一起删除" => "Delete both",
        "保留笔记" => "Keep the notes",
        "找不到笔记" => "Note not found",
        "指向已有笔记" => "Point to an existing note",
        "搜索笔记" => "Search notes",
        "整页打开" => "Open as a page",
        "新建笔记" => "New note",
        "没有笔记" => "No notes",
        "独立的数据库才能加笔记列" => {
            "Only a database of its own can have a note column"
        }
        "空笔记" => "Empty",
        "笔记" => "Note",
        "欧元" => "Euro",
        "求和" => "Sum",
        "没有符合筛选条件的记录" => "No records match the filter",
        "没有记录" => "No records",
        "没有选项" => "No options",
        "添加人员" => "Add person",
        "添加成员" => "Add member",
        "添加条件" => "Add condition",
        "添加记录" => "Add record",
        "添加选项" => "Add option",
        "添加附件" => "Add attachment",
        "港元" => "Hong Kong dollar",
        "澳大利亚元" => "Australian dollar",
        "瑞士法郎" => "Swiss franc",
        "甘特图" => "Gantt",
        "甘特视图" => "Gantt view",
        "电话号码" => "Phone",
        "百分比" => "Percent",
        "百分比（小数点）" => "Percent (decimal)",
        "看板" => "Kanban",
        "看板视图" => "Kanban view",
        "看板需要按单选字段分组，请先添加一个单选字段" => {
            "A kanban is grouped by a single select field: add one first"
        }
        "空" => "Empty",
        "等于" => "Is",
        "筛选" => "Filter",
        "统计" => "Summary",
        "编号前缀" => "Prefix",
        "编号前缀，例如 NO." => "Prefix, e.g. NO.",
        "美元" => "US dollar",
        "自动编号" => "Auto number",
        "英镑" => "Pound sterling",
        "行高" => "Row height",
        "表单" => "Form",
        "表单视图" => "Form view",
        "表格视图" => "Grid view",
        "要引用的字段" => "Field to look up",
        "计数" => "Count",
        "计数（非空）" => "Count (non-empty)",
        "计算方式" => "Calculation",
        "记录总数" => "Count",
        "设置分组条件" => "Group by",
        "设置填色条件" => "Color rows",
        "设置排序条件" => "Sort by",
        "设置筛选条件" => "Filter",
        "设置行高" => "Row height",
        "评分" => "Rating",
        "请先添加关联字段" => "Add a link field first",
        "已删除的数据库" => "Deleted database",
        "是" => "Yes",
        "否" => "No",
        "已删除的字段" => "Deleted field",
        "这个字段来自有多张表的旧文件：它照常显示，设置不能再修改。" => {
            "This field comes from an older file with several tables. It still shows its values, but its settings can no longer be changed."
        }
        "请输入" => "Enter",
        "请输入字段标题" => "Field name",
        "请输入选项" => "Option name",
        "请输入默认值" => "Default value",
        "请选择人员" => "Choose people",
        "请选择关联字段" => "Choose a link field",
        "请选择关联字段和要引用的字段" => {
            "Choose a link field and the field to look up"
        }
        "请选择日期" => "Choose a date",
        "请选择要引用的字段" => "Choose the field to look up",
        "请选择记录" => "Choose records",
        "请选择选项" => "Choose options",
        "货币" => "Currency",
        "超链接" => "URL",
        "超高" => "Extra tall",
        "适应内容" => "Fit to content",
        "输入名字后回车添加" => "Type a name and press Enter",
        "输入名称后回车新建选项" => "Type a name and press Enter to create an option",
        "过去 30 天内" => "Past 30 days",
        "过去 7 天内" => "Past 7 days",
        "还没有附件" => "No attachments yet",
        "进度" => "Progress",
        "选择一个单选或人员字段作为看板的分组依据" => {
            "Choose a single select or person field to stack the kanban by"
        }
        "选择字段" => "Choose a field",
        "选择条件" => "Add",
        "选项倒序" => "Options, last first",
        "选项内容" => "Options",
        "选项名称" => "Option name",
        "选项顺序" => "Options, first to last",
        "阿联酋迪拉姆" => "UAE dirham",
        "附件" => "Attachment",
        "隐藏字段/列" => "Hide field",
        "韩元" => "South Korean won",
        "顺序" => "Ascending",
        "高" => "Tall",
        "高级" => "Advanced",
        "默认值" => "Default value",
        "日期" => "Date",
        "添加" => "Add",
        "清除" => "Clear",
        "重置缩放" => "Reset zoom",
        "缩放到全部内容" => "Zoom to fit all elements",
        "打开超链接" => "Open link",
        "关注文档更新" => "Follow note updates",
        "刚刚" => "just now",
        "文档不存在" => "Note not found",
        "这个文档库由更新版本的 Delupad 创建，部分内容可能无法正确显示，请升级后再编辑" => {
            "These notes were created by a newer version of Delupad. Update the app before editing them."
        }
        _ => text,
    }
}

/// A formatted UI string in the interface's language: the Chinese template, or the
/// English one, formatted with the same arguments.
#[macro_export]
macro_rules! localized_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {{
        if $crate::settings::locale_zh() {
            format!($zh $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    }};
}

/// `localized_format!` for a count `n`: in Chinese the one template serves both numbers;
/// in English `one` when `n` is 1, else `other`.
#[macro_export]
macro_rules! localized_count {
    ($n:expr, $zh:literal, $one:literal, $other:literal $(, $arg:expr)* $(,)?) => {{
        if $crate::settings::locale_zh() {
            format!($zh $(, $arg)*)
        } else if $n == 1 {
            format!($one $(, $arg)*)
        } else {
            format!($other $(, $arg)*)
        }
    }};
}

/// User titles are content, not translation keys.
pub fn display_title(title: &str) -> String {
    crate::model::display_title(title)
}

/// std io errors carry their code ("Permission denied (os error 13)"): people
/// read words, not numbers, and the detail belongs in the log.
pub(crate) fn strip_os_error(message: &str) -> String {
    let mut out = message.to_string();
    while let Some(start) = out.find(" (os error ") {
        let rest = &out[start + " (os error ".len()..];
        let Some(end) = rest.find(')') else {
            break;
        };
        let num = &rest[..end];
        if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
            break;
        }
        out.replace_range(start..start + " (os error ".len() + end + 1, "");
    }
    out
}

/// Core diagnostics stay independent of UI language. Only known message templates
/// are translated here; captured paths and document IDs are preserved, and OS
/// error codes are stripped (see `strip_os_error`).
pub fn diagnostic(message: &str) -> String {
    const TEMPLATES: &[(&str, &str)] = &[
        (
            "上次未完成的格式升级留下的记录无效，没有按它清理（记录保留为 {}）",
            "The record left by an unfinished format upgrade is invalid and was not used for cleanup (kept as {})",
        ),
        // 移到另一个顶层文件夹（core across.rs）
        ("已在这个文件夹里", "Already in this folder"),
        (
            "不能移动到自身或后代文件夹中",
            "A folder can't move into itself or a folder inside it",
        ),
        (
            "已存在同名文件：{}",
            "A file with this name is already there: {}",
        ),
        (
            "文档或文件夹不存在",
            "This page or folder is no longer here",
        ),
        (
            "旧格式的文档库没有真实文件夹",
            "Move the library to real folders first",
        ),
        (
            "单独打开的文件只能复制进文件夹",
            "A file opened on its own is copied into a folder, not moved",
        ),
        ("目标位置已改变，请重试", "The folder changed. Try again."),
    ];
    // In Chinese the core already speaks it (its strings go through its own tr()); the
    // templates below only translate the messages it still words in Chinese.
    if locale_zh() {
        return strip_os_error(message);
    }
    for (source, target) in TEMPLATES {
        let parts: Vec<_> = source.split("{}").collect();
        let Some(mut rest) = message.strip_prefix(parts[0]) else {
            continue;
        };
        let mut values = Vec::new();
        let mut matched = true;
        for (i, suffix) in parts.iter().enumerate().skip(1) {
            let split = if i == parts.len() - 1 {
                rest.strip_suffix(suffix).map(|v| (v, ""))
            } else {
                rest.split_once(suffix)
            };
            let Some((value, next)) = split else {
                matched = false;
                break;
            };
            values.push(value);
            rest = next;
        }
        if matched && rest.is_empty() {
            let mut result = String::new();
            let mut fragments = target.split("{}");
            result.push_str(fragments.next().unwrap_or_default());
            for (value, fragment) in values.iter().zip(fragments) {
                result.push_str(value);
                result.push_str(fragment);
            }
            return strip_os_error(&result);
        }
    }
    strip_os_error(localize(message))
}

/// A file failure in plain words (PO-FINDINGS 101): what happened and
/// what to do, never an OS error number. The core's own sentences come
/// through [`diagnostic`] first; the common OS failures (permission,
/// missing, exists, a folder where a file was expected) become one
/// plain sentence each, and anything else loses its "(os error N)".
pub(crate) fn plain_file_error(message: &str) -> String {
    let msg = diagnostic(message);
    let lower = msg.to_ascii_lowercase();
    if lower.contains("permission denied")
        || lower.contains("read-only")
        || lower.contains("readonly")
    {
        return "Delupad could not write there. Check that nothing else is using the folder and that you have permission to write in it, then try again.".to_owned();
    }
    if lower.contains("no such file") || lower.contains("no longer here") {
        return "That note or folder is no longer there. It may have been moved or deleted. Open the list again, then try again.".to_owned();
    }
    if lower.contains("file exists") || lower.contains("already exists") {
        return "A file with this name is already there. Pick another name, then try again."
            .to_owned();
    }
    if lower.contains("is a directory") || lower.contains("not a directory") {
        return "That is a folder, not a note file. Pick a note name, then try again.".to_owned();
    }
    strip_os_error(&msg)
}

/// [`plain_file_error`] for a background job whose details go to the log
/// where they happen: a message no template knows becomes one plain sentence
/// with no path and no OS number. The sweep and the trash's emptying show it
/// in a toast, where a raw path is noise (PO-FINDINGS 101).
pub(crate) fn plain_file_error_brief(message: &str) -> String {
    let plain = plain_file_error(message);
    if plain != strip_os_error(&diagnostic(message)) {
        // a template answered: its sentence is already plain
        return plain;
    }
    "Something went wrong with that file; nothing was changed, so try again.".to_owned()
}

/// [`plain_file_error_brief`] for a purge, which may already have deleted some entries
/// before it failed: it never says nothing changed, only what is true either way.
pub(crate) fn plain_purge_error_brief(message: &str) -> String {
    let plain = plain_file_error(message);
    if plain != strip_os_error(&diagnostic(message)) {
        return plain;
    }
    "Something went wrong while deleting. Open the Trash to see what is left.".to_owned()
}

/// A purge failure for the log: the trash entries by id and the reason's kind. Never
/// the message itself, which can carry a path, and no cutting of a path is safe once
/// folder names have spaces.
pub(crate) fn purge_log_line(ids: &[String], error: &anyhow::Error) -> String {
    let reason = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<std::io::Error>())
        .map_or_else(|| "failed".to_owned(), |io| io.kind().to_string());
    format!("{}: {reason}", ids.join(", "))
}

#[cfg(test)]
mod localization_tests {
    use super::{diagnostic, display_title, localize, strip_os_error};
    use delu_doc::vfs::PathExt as _;

    /// Every Chinese key a `settings::text` / `label` call passes has an English text, and the
    /// editor's menu tables are English already (no Chinese in them, nothing to look up).
    #[test]
    fn ui_keys_and_menu_tables_have_english_translations() {
        fn has_cjk(s: &str) -> bool {
            s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        }
        fn check(key: &str) {
            if has_cjk(key) {
                assert_ne!(localize(key), key, "Missing English UI translation: {key}");
            }
        }
        fn english(s: &str) {
            assert!(!has_cjk(s), "the menu tables are English: {s}");
        }
        fn walk(dir: &std::path::Path, pattern: &regex::Regex) {
            for entry in delu_doc::vfs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.fs_is_dir() {
                    walk(&path, pattern);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = delu_doc::vfs::read_to_string(path).unwrap();
                    for hit in pattern.captures_iter(source.split("#[cfg(test)]").next().unwrap()) {
                        check(&hit[1]);
                    }
                }
            }
        }
        let pattern = regex::Regex::new(r#"settings::(?:text|label)\("([^"\\]*)""#).unwrap();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &pattern,
        );
        for item in crate::editor::menus::SLASH_ITEMS {
            english(item.label);
            item.keywords.iter().for_each(|k| english(k));
        }
        for item in crate::editor::menus::TURN_ITEMS {
            english(item.label);
            english(item.tip);
            if let Some(md) = item.md {
                english(md);
            }
        }
        for group in crate::editor::menus::GROUPS {
            english(group.title);
            group.keywords.iter().for_each(|k| english(k));
        }
    }
    /// N3: raw CJK in a UI sink or a log macro is a launch-language bug. Source keys in `tr` /
    /// `text` / `label` / `localized_*` maps, comments, tests and the developer gallery are not.
    #[test]
    fn no_raw_cjk_in_ui_sinks_or_logs() {
        fn has_cjk(s: &str) -> bool {
            s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        }
        fn literals(line: &str) -> Vec<&str> {
            let mut out = Vec::new();
            let bytes = line.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    let start = i + 1;
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += if bytes[i] == b'\\' { 2 } else { 1 };
                    }
                    if i <= bytes.len() && start < i {
                        out.push(&line[start..i]);
                    }
                }
                i += 1;
            }
            out
        }
        fn wrapped(line: &str, lit: &str) -> bool {
            let at = line.find(lit).unwrap_or(0);
            let before = &line[..at];
            [
                "tr(",
                "text(",
                "label(",
                "localized_format!(",
                "localized_count!(",
            ]
            .iter()
            .any(|w| before.ends_with(w))
        }
        fn scan(dir: &std::path::Path) {
            for entry in delu_doc::vfs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.fs_is_dir() {
                    if !path.ends_with("gallery") {
                        scan(&path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let source = delu_doc::vfs::read_to_string(&path).unwrap();
                    for line in source.split("#[cfg(test)]").next().unwrap().lines() {
                        let code = line.split("//").next().unwrap_or("");
                        let raw = literals(code)
                            .into_iter()
                            .any(|lit| has_cjk(lit) && !wrapped(code, lit));
                        if !raw {
                            continue;
                        }
                        let ui = [
                            "page_header(",
                            ".child(\"",
                            ".label(\"",
                            ".title(\"",
                            "Toast::new(",
                            "Button::new(",
                        ]
                        .iter()
                        .any(|sink| code.contains(sink));
                        let log = [
                            "eprintln!(",
                            "println!(",
                            "log::error!(",
                            "log::warn!(",
                            "log::info!(",
                            "log::debug!(",
                            "error!(",
                            "warn!(",
                            "info!(",
                        ]
                        .iter()
                        .any(|sink| code.contains(sink));
                        assert!(
                            !(ui || log),
                            "raw CJK in a UI or log sink: {}: {code}",
                            path.display()
                        );
                    }
                }
            }
        }
        scan(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        assert_eq!(crate::settings::text("回收站"), "Trash");
    }

    #[test]
    fn file_errors_read_plain_without_os_numbers() {
        use super::plain_file_error;
        // PO-FINDINGS 101, verbatim from the VM report.
        let moved = plain_file_error("Permission denied (os error 13)");
        assert!(!moved.contains("os error"), "no error number: {moved}");
        assert!(
            moved.contains("could not write") && moved.contains("try again"),
            "what happened and what to do: {moved}"
        );
        let missing = plain_file_error("No such file or directory (os error 2)");
        assert!(!missing.contains("os error"), "{missing}");
        assert!(missing.contains("no longer there"), "{missing}");
        let busy = plain_file_error("Device or resource busy (os error 16)");
        assert!(!busy.contains("os error"), "numbers stripped: {busy}");
        assert_eq!(busy, "Device or resource busy");
        // The core's own sentences still come through the templates.
        let exists = plain_file_error("已存在同名文件：Parking.md");
        assert_eq!(exists, "A file with this name is already there: Parking.md");
    }

    #[test]
    fn unknown_file_errors_lose_their_path() {
        use super::plain_file_error_brief;
        let path = "/Users/someone/Notes/Essays/Parking.md";
        let line = plain_file_error_brief(&format!("a folder under {path} could not be read"));
        assert!(!line.contains(path), "no path: {line}");
        assert!(!line.contains("os error"), "no code: {line}");
        assert!(line.contains("try again"), "what to do: {line}");
        // A known template still answers with its own plain sentence.
        let denied = plain_file_error_brief("Permission denied (os error 13)");
        assert!(denied.contains("could not write"), "{denied}");
    }

    #[test]
    fn a_purge_never_says_nothing_changed_and_its_log_keeps_no_path() {
        use super::plain_purge_error_brief;
        let path = "/Users/someone/Notes/.delu/trash/Parking.md";
        let brief = plain_purge_error_brief(&format!("replacing {path}: Permission denied"));
        assert!(!brief.contains(path), "no path: {brief}");
        assert!(!brief.contains("nothing was changed"), "{brief}");
        // The unknown case says only what is true either way, never that all is well.
        let unknown = plain_purge_error_brief(&format!("replacing {path} failed"));
        assert!(!unknown.contains(path), "no path: {unknown}");
        assert!(!unknown.contains("nothing was changed"), "{unknown}");
        assert!(
            unknown.contains("Open the Trash"),
            "where to look: {unknown}"
        );
    }

    #[test]
    fn a_purge_log_line_keeps_no_folder_words_whatever_the_path() {
        use super::purge_log_line;
        let path = "/Users/a b/Library/Mobile Documents/Acme Layoffs Plan/.delu/trash/index.json";
        let ids = ["00000000000009515GDCKH559V".to_owned()];
        let denied =
            anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                .context(format!("replacing {path}"));
        let odd = anyhow::anyhow!("a folder under {path} could not be read");
        for error in [denied, odd] {
            let line = purge_log_line(&ids, &error);
            for word in [
                "Users",
                "Mobile",
                "Documents",
                "Acme",
                "Layoffs",
                "Plan",
                "/",
            ] {
                assert!(!line.contains(word), "{word} in {line}");
            }
            assert!(line.contains(&ids[0]), "the entry is named: {line}");
        }
        let denied =
            anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(purge_log_line(&ids, &denied).ends_with(": permission denied"));
    }

    #[test]
    fn diagnostics_preserve_paths_and_identifiers() {
        let source = "Could not remove expired Trash note 我的笔记.xml: Permission denied";
        assert_eq!(
            diagnostic(source),
            "Could not remove expired Trash note 我的笔记.xml: Permission denied"
        );
        assert_eq!(
            diagnostic(
                "Note index was damaged and restored from backup (original retained as index.json.bad)."
            ),
            "Note index was damaged and restored from backup (original retained as index.json.bad)."
        );
        assert_eq!(
            diagnostic("已存在同名文件：项目/甲.xml"),
            "A file with this name is already there: 项目/甲.xml"
        );
        assert_eq!(
            diagnostic("目标位置已改变，请重试"),
            "The folder changed. Try again."
        );
        assert_eq!(diagnostic("unknown OS error"), "unknown OS error");
        assert_eq!(
            diagnostic("Moving the note failed: Permission denied (os error 13)"),
            "Moving the note failed: Permission denied"
        );
        assert_eq!(
            strip_os_error("No space left on device (os error 28)"),
            "No space left on device"
        );
    }

    #[test]
    fn user_titles_are_never_translation_keys() {
        for title in ["收藏", "未命名文档", "My notes", "我的中文笔记"] {
            assert_eq!(display_title(title), title);
        }
    }
}

#[cfg(test)]
mod preference_tests {
    use super::{PREFS_SCHEMA, Preferences, migrate_prefs};

    #[test]
    fn new_preferences_use_feishu_without_overriding_saved_themes() {
        assert_eq!(Preferences::default().theme_id(), "feishu");
        for (json, expected) in [
            (r#"{}"#, "feishu"),
            (r#"{"feishu":false}"#, "craft"),
            (r#"{"feishu":true}"#, "feishu"),
            (r#"{"theme":"notion","feishu":false}"#, "notion"),
            (r#"{"theme":"craft","feishu":true}"#, "craft"),
            (r#"{"theme":"my-theme"}"#, "my-theme"),
        ] {
            let saved: Preferences = serde_json::from_str(json).unwrap();
            assert_eq!(saved.theme_id(), expected);
            let round_trip: Preferences =
                serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
            assert_eq!(round_trip.theme_id(), expected);
        }
    }

    /// Every GPU UI idea ships on by default (owner, 6 Dec 2026): the heading outline is
    /// shown, W3's paragraph fog is on, typewriter mode is on, and the default motion level is
    /// Playful — what W2's glide, W5's hint, A3's pulse, D1's breath, D2's lean, D3's drift,
    /// G5's depth planes and T3's bent edge play at.
    #[test]
    fn gpu_ui_ideas_are_on_by_default() {
        use crate::design::motion::{Level, level_of_setting};
        let p = Preferences::default();
        assert_eq!(p.prefs_schema, PREFS_SCHEMA, "a new file is current");
        assert!(!p.hide_outline, "the note outline is shown");
        assert!(p.paragraph_focus, "W3 paragraph fog is on");
        assert!(p.typewriter, "typewriter mode is on");
        assert_eq!(
            level_of_setting(&p.motion),
            Level::Playful,
            "the default level plays W2, W5, A3, D1, D2, D3, G5 and T3"
        );
        // A file that never stored these keys reads with the same defaults, and reads as old…
        let old: Preferences = serde_json::from_str("{}").expect("reads");
        assert_eq!(old.prefs_schema, 0, "no schema means schema 0");
        assert!(!old.hide_outline && old.paragraph_focus && old.typewriter);
        assert_eq!(level_of_setting(&old.motion), Level::Playful);
        // …and at the current schema a stored choice wins, so a person who turned one off keeps it off.
        let chosen: Preferences = serde_json::from_str(
            r#"{"prefs_schema":1,"hide_outline":true,"paragraph_focus":false,"typewriter":false,"motion":"low"}"#,
        )
        .expect("reads");
        assert!(chosen.hide_outline && !chosen.paragraph_focus && !chosen.typewriter);
        assert_eq!(level_of_setting(&chosen.motion), Level::Gentle);
    }

    /// A file written before schemas has no `prefs_schema` (0) where `Preferences::default()` is
    /// current; the field's own `#[serde(default)]` is what keeps them apart.
    #[test]
    fn a_file_without_a_schema_reads_as_old() {
        assert_eq!(Preferences::default().prefs_schema, PREFS_SCHEMA);
        let old: Preferences = serde_json::from_str("{}").expect("reads");
        assert_eq!(old.prefs_schema, 0);
    }

    /// Schema 0 wrote the old defaults out; at schema 1 those values move to the new defaults and
    /// the schema is stamped. A second pass is a no-op.
    #[test]
    fn the_schema_0_defaults_move_to_the_new_ones() {
        let mut p: Preferences = serde_json::from_str(
            r#"{"hide_outline":true,"paragraph_focus":false,"typewriter":false}"#,
        )
        .expect("reads");
        assert_eq!(p.prefs_schema, 0);
        assert!(migrate_prefs(&mut p), "a schema-0 file is written back");
        assert_eq!(
            (p.hide_outline, p.paragraph_focus, p.typewriter),
            (false, true, true)
        );
        assert_eq!(p.prefs_schema, PREFS_SCHEMA);
        // Migrating twice equals migrating once, and asks for no second write.
        assert!(!migrate_prefs(&mut p));
        assert_eq!(
            (
                p.hide_outline,
                p.paragraph_focus,
                p.typewriter,
                p.prefs_schema
            ),
            (false, true, true, PREFS_SCHEMA)
        );
    }

    /// A value that differed from the schema-0 default was a choice; the rule keeps it rather than
    /// writing a constant. (For these three the choice is already the new default.)
    #[test]
    fn a_choice_that_differed_from_the_old_default_survives() {
        let mut p: Preferences = serde_json::from_str(
            r#"{"hide_outline":false,"paragraph_focus":true,"typewriter":true}"#,
        )
        .expect("reads");
        assert!(migrate_prefs(&mut p));
        assert_eq!(
            (p.hide_outline, p.paragraph_focus, p.typewriter),
            (false, true, true)
        );
        assert_eq!(p.prefs_schema, PREFS_SCHEMA);
    }

    /// A file already at the current schema never runs the old rule: there, an old-default value is
    /// a choice and is left alone.
    #[test]
    fn a_current_schema_file_keeps_its_values() {
        let mut p: Preferences = serde_json::from_str(
            r#"{"prefs_schema":1,"hide_outline":true,"paragraph_focus":false,"typewriter":false}"#,
        )
        .expect("reads");
        assert!(!migrate_prefs(&mut p));
        assert!(p.hide_outline && !p.paragraph_focus && !p.typewriter);
        assert_eq!(p.prefs_schema, PREFS_SCHEMA);
    }

    /// A downgrade does not lower a newer file's schema or touch its values.
    #[test]
    fn a_newer_schema_file_is_left_alone() {
        let mut p: Preferences = serde_json::from_str(
            r#"{"prefs_schema":9,"hide_outline":true,"paragraph_focus":false,"typewriter":false}"#,
        )
        .expect("reads");
        assert!(!migrate_prefs(&mut p));
        assert_eq!(p.prefs_schema, 9);
        assert!(p.hide_outline && !p.paragraph_focus && !p.typewriter);
    }

    /// A save writes every key, the schema included (there is no `skip_serializing_if`), so the
    /// next launch knows which defaults the file was written with.
    #[test]
    fn a_save_writes_the_schema_and_the_three_keys() {
        let json = serde_json::to_value(Preferences::default()).expect("serializes");
        let obj = json.as_object().expect("an object");
        assert_eq!(obj["prefs_schema"].as_u64(), Some(u64::from(PREFS_SCHEMA)));
        for (key, value) in [
            ("hide_outline", false),
            ("paragraph_focus", true),
            ("typewriter", true),
        ] {
            assert_eq!(
                obj.get(key).and_then(serde_json::Value::as_bool),
                Some(value),
                "{key} is written even at its default"
            );
        }
    }

    /// `load` migrates an old file and writes the stamp once; a file already at the current schema
    /// is a choice and is not rewritten.
    #[gpui::test]
    fn load_migrates_an_old_file_once_and_leaves_a_current_one(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let file = crate::store::Store::settings_dir().join("preferences.json");

        std::fs::write(
            &file,
            r#"{"hide_outline":true,"paragraph_focus":false,"typewriter":false}"#,
        )
        .expect("writes the old fixture");
        crate::settings::load();
        let p = crate::settings::prefs();
        assert_eq!(
            (p.hide_outline, p.paragraph_focus, p.typewriter),
            (false, true, true),
            "the written-out old defaults moved"
        );
        assert_eq!(p.prefs_schema, PREFS_SCHEMA);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).expect("the migrated file"))
                .expect("json");
        assert_eq!(
            saved["prefs_schema"].as_u64(),
            Some(u64::from(PREFS_SCHEMA))
        );
        assert_eq!(saved["hide_outline"].as_bool(), Some(false));
        assert_eq!(saved["paragraph_focus"].as_bool(), Some(true));
        assert_eq!(saved["typewriter"].as_bool(), Some(true));

        let current =
            br#"{"prefs_schema":1,"hide_outline":true,"paragraph_focus":false,"typewriter":true}"#;
        std::fs::write(&file, current).expect("writes the current fixture");
        crate::settings::load();
        let p = crate::settings::prefs();
        assert!(
            p.hide_outline && !p.paragraph_focus && p.typewriter,
            "the current schema is a choice and keeps it"
        );
        assert_eq!(
            std::fs::read(&file).expect("the current file"),
            current,
            "a current file is not rewritten"
        );
    }

    /// Rest 1: a switch a person turned off stays off after an older build, which drops the new
    /// keys, has saved in between; turned on again it stays on.
    #[gpui::test]
    fn a_switch_turned_off_stays_off_after_an_older_build_saves(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        let older_build_saves = || {
            let mut saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).expect("saved")).expect("json");
            let reader = saved["reader"].as_object_mut().expect("reader");
            reader.remove("questions_enabled");
            reader.remove("tensions_row");
            std::fs::write(&file, serde_json::to_vec(&saved).expect("json")).expect("rewritten");
        };
        for on in [false, true] {
            let mut p = crate::settings::prefs();
            p.reader.questions_enabled = on;
            p.reader.tensions_row = on;
            crate::settings::save(&p).expect("saved");
            older_build_saves();
            crate::settings::load();
            let p = crate::settings::prefs();
            assert_eq!(
                (p.reader.questions_enabled, p.reader.tensions_row),
                (on, on)
            );
        }
    }

    /// A beta.2-era preferences file (seen_version stamped, no tour key yet)
    /// counts as tour-seen on update, stamped back once; a current file
    /// carrying the key keeps its value untouched.
    #[gpui::test]
    fn pre_tour_preferences_stamp_the_tour_seen(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        std::fs::write(
            &file,
            r#"{"seen_version":"0.2.0-beta.2","hide_outline":true}"#,
        )
        .expect("writes the old fixture");
        crate::settings::load();
        assert!(
            crate::settings::prefs().getting_started_seen,
            "an updating user is not re-offered the first run"
        );
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).expect("the stamped file")).expect("json");
        assert_eq!(
            saved["getting_started_seen"].as_bool(),
            Some(true),
            "stamped back to the file"
        );

        let current =
            br#"{"prefs_schema":1,"seen_version":"0.2.0-beta.2","getting_started_seen":false}"#;
        std::fs::write(&file, current).expect("writes the current fixture");
        crate::settings::load();
        assert!(
            !crate::settings::prefs().getting_started_seen,
            "an explicit false stays false"
        );
        assert_eq!(
            std::fs::read(&file).expect("the current file"),
            current,
            "a current file is not rewritten for the tour"
        );
    }

    /// Provider and model live in the one app-wide preferences file; a
    /// library's own (old-style) preferences file carries only its look.
    /// Two libraries in turn: the look follows the library, the reader
    /// choice never does, so what Settings shows is what a read uses.
    #[gpui::test]
    fn reader_choice_is_app_wide_while_the_look_follows_the_library(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let base = crate::store::Store::active_dir();
        let mut app = crate::settings::Preferences::default();
        app.reader.provider = crate::delu_settings::Provider::OnThisComputer;
        app.reader.model = "gemma3:4b".to_owned();
        let file = crate::store::Store::settings_dir().join("preferences.json");
        std::fs::write(&file, serde_json::to_vec_pretty(&app).expect("app prefs"))
            .expect("writes the app file");

        let library = |name: &str, model: &str, theme: &str| {
            let lib = base.join(name);
            let internal = lib.join(crate::store::INTERNAL);
            std::fs::create_dir_all(&internal).expect("library dirs");
            let body = format!(
                "{{\"theme\":\"{theme}\",\"reader\":{{\"provider\":\"anthropic\",\"model\":\"{model}\"}}}}"
            );
            // Both layouts' homes for the file: whichever `look_at` reads,
            // its reader fields must be ignored either way.
            std::fs::write(internal.join("preferences.json"), &body).expect("library file");
            std::fs::write(lib.join("preferences.json"), &body).expect("library file");
            lib
        };
        let lib_a = library("lib-a", "qwen3:4b", "lib-a-theme");
        let lib_b = library("lib-b", "llama3.2", "lib-b-theme");

        crate::settings::set_has_folders(true);
        for (lib, theme) in [(&lib_a, "lib-a-theme"), (&lib_b, "lib-b-theme")] {
            crate::store::Store::set_active_dir(lib);
            crate::settings::load();
            let p = crate::settings::prefs();
            assert_eq!(
                p.reader.provider,
                crate::delu_settings::Provider::OnThisComputer,
                "provider counts from the app file ({theme})"
            );
            assert_eq!(
                p.reader.model, "gemma3:4b",
                "model counts from the app file, not the library's ({theme})"
            );
            assert_eq!(p.theme, theme, "the look follows the library");
        }
    }

    /// Files from the days of an interface-language setting (`english`, `language`) still load.
    #[test]
    fn old_language_fields_are_ignored() {
        for json in [
            r#"{"english":false,"theme":"craft"}"#,
            r#"{"english":true,"language":"ko","theme":"craft"}"#,
        ] {
            let saved: Preferences = serde_json::from_str(json).unwrap();
            assert_eq!(saved.theme_id(), "craft", "{json}");
            let json = serde_json::to_value(&saved).unwrap();
            assert!(
                json.get("language").is_none() && json.get("english").is_none(),
                "the language fields are no longer written"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Preferences, arrange};

    #[test]
    fn backspace_does_not_join_the_title_by_default() {
        assert!(!Preferences::default().backspace_to_title);
    }

    #[test]
    fn mb_text_formats_pinned_usage() {
        assert_eq!(super::mb_text(0), "0.0");
        assert_eq!(super::mb_text(1_500_000), "1.5");
        assert_eq!(super::mb_text(delu_doc::versions::PINNED_BUDGET), "52");
    }

    fn fonts(list: &[Choice]) -> Vec<String> {
        list.iter()
            .filter_map(|c| match c {
                Choice::Font { .. } => c.key(),
                _ => None,
            })
            .collect()
    }
    fn headers(list: &[Choice]) -> Vec<String> {
        list.iter()
            .filter_map(|c| {
                if let Choice::Header(h) = c {
                    Some(h.to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Sections by class in the interface language's order, the downloads in
    /// theirs (not listed twice), symbols folded, 收藏 / 最近使用 on top, and
    /// a search flat and without the reset.
    #[test]
    fn font_list_is_grouped_and_searched() {
        let all: Vec<String> = [
            "Georgia",
            "Helvetica",
            "Menlo",
            "PingFang SC",
            "Songti SC",
            "Kaiti SC",
            "Webdings",
            "LXGW WenKai",
        ]
        .map(String::from)
        .to_vec();
        // The shipped catalog is empty (nothing is downloaded); the grouping is tested on a made-up one.
        let catalog: &'static [crate::font_downloads::Entry] = Box::leak(crate::font_downloads::parse(r#"{"fonts":[
            {"id":"lxgw-wenkai","family":"LXGW WenKai","zh":"霞鹜文楷","en":"LXGW WenKai","class":"kai","files":[]},
            {"id":"zhuque-fangsong","family":"Zhuque Fangsong","zh":"朱雀仿宋","en":"Zhuque Fangsong","class":"song","files":[]}]}"#).unwrap().into_boxed_slice());
        let dl: Vec<_> = ["lxgw-wenkai", "zhuque-fangsong"]
            .iter()
            .filter_map(|id| catalog.iter().find(|e| e.id == *id))
            .collect();
        let list = arrange("", false, &all, &dl, &[], &[]);
        assert_eq!(list[0], Choice::Reset);
        assert_eq!(
            headers(&list),
            [
                "Sans serif",
                "Serif",
                "Monospace",
                "Chinese sans",
                "Chinese serif",
                "Kai & handwriting"
            ]
        );
        assert_eq!(
            fonts(&list),
            [
                "Helvetica",
                "Georgia",
                "Menlo",
                "PingFang SC",
                "Songti SC",
                "\u{1}zhuque-fangsong",
                "Kaiti SC",
                "\u{1}lxgw-wenkai"
            ]
        );
        assert!(
            matches!(list.last(), Some(Choice::Others(1, false))),
            "Webdings folded"
        );
        assert!(fonts(&arrange("", true, &all, &dl, &[], &[])).contains(&"Webdings".to_string()));
        let top = arrange(
            "",
            false,
            &all,
            &dl,
            &["Georgia".into()],
            &["Menlo".into(), "Gone".into()],
        );
        assert_eq!(&headers(&top)[..2], ["Favorites", "Recent"]);
        assert_eq!(&fonts(&top)[..2], ["Georgia", "Menlo"]);
        let hits = arrange("song", false, &all, &dl, &[], &[]);
        assert_eq!(
            fonts(&hits),
            ["Songti SC", "\u{1}zhuque-fangsong"],
            "Zhuque Fangsong matches by its English name too"
        );
        assert!(!hits.contains(&Choice::Reset) && headers(&hits).is_empty());
        assert_eq!(
            fonts(&arrange("zhuque", false, &all, &dl, &[], &[])),
            ["\u{1}zhuque-fangsong"],
            "a download is found by its English name"
        );
    }

    /// A preferences.json from before the font settings reads with both
    /// empty: the theme's and the platform's faces.
    #[test]
    fn old_preferences_have_no_fonts() {
        let p: Preferences =
            serde_json::from_str(r#"{"theme":"craft","ui_font":"large"}"#).unwrap();
        assert_eq!(
            (
                p.ui_family.as_str(),
                p.doc_family.as_str(),
                p.ui_font.as_str()
            ),
            ("", "", "large")
        );
        // …and 正文字号 follows the theme.
        assert_eq!(p.doc_size, "");
    }
}

#[cfg(test)]
mod prefs_tests {
    use super::Preferences;

    /// The quick new choice is gone: a value an older build saved is read past, not written back.
    #[test]
    fn an_old_quick_new_choice_is_ignored() {
        let p: Preferences = serde_json::from_str(
            r#"{"new_default":"doc","last_new":"doc","search_engine":"bing"}"#,
        )
        .expect("an old file loads");
        assert_eq!(p.search_engine, "bing");
        let saved = serde_json::to_string(&p).expect("preferences serialize");
        assert!(
            !saved.contains("new_default") && !saved.contains("last_new"),
            "{saved}"
        );
    }

    /// #510: preferences from before the sidebar was remembered open it; a hidden one is read back.
    #[test]
    fn sidebar_closed_is_remembered() {
        let old: Preferences = serde_json::from_str("{\"theme\":\"craft\"}").unwrap();
        assert!(!old.sidebar_closed);
        let mut p = old.clone();
        p.sidebar_closed = true;
        let back: Preferences = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(back.sidebar_closed);
    }

    /// Slice 13 at the load boundary: an old file's per-provider answers become the
    /// once-ever answer, and no legacy list reaches the next save.
    #[test]
    fn a_stored_per_provider_answer_migrates_to_once_ever() {
        let mut p: Preferences = serde_json::from_str(
            r#"{"reader":{"provider":"anthropic","confirmed":["anthropic","google"]}}"#,
        )
        .unwrap();
        assert!(p.reader.migrate_consent());
        assert!(p.reader.consent_once);
        assert!(p.reader.confirmed.is_empty());
        let saved = serde_json::to_string(&p).unwrap();
        assert!(
            !saved.contains("\"confirmed\""),
            "the legacy list is dropped on save"
        );
        assert!(saved.contains("\"consent_once\":true"), "{saved}");
    }
}

/// Whether macOS has "Reduce motion" on (System Settings, Accessibility, Display).
#[cfg(target_os = "macos")]
pub(crate) fn mac_reduce_motion() -> bool {
    use objc::{class, msg_send, sel, sel_impl};
    // SAFETY: NSWorkspace.sharedWorkspace is a process-wide singleton, checked for nil, and
    // accessibilityDisplayShouldReduceMotion is a plain BOOL getter (macOS 10.12 and later).
    unsafe {
        let ws: *mut objc::runtime::Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        if ws.is_null() {
            return false;
        }
        let on: objc::runtime::BOOL = msg_send![ws, accessibilityDisplayShouldReduceMotion];
        on != objc::runtime::NO
    }
}

#[cfg(test)]
mod file_url_tests {
    #[test]
    fn a_path_with_spaces_is_encoded() {
        assert_eq!(
            super::file_url(std::path::Path::new("/a b/c#d/é.css")),
            "file:///a%20b/c%23d/%C3%A9.css"
        );
    }
}

#[cfg(test)]
mod set_aside_tests {
    use super::read_json_or_set_aside;
    use std::collections::BTreeMap;

    /// A06-02: a file that does not parse is kept as `.bad`, not left to be overwritten.
    #[test]
    fn a_file_that_does_not_parse_is_set_aside() {
        let dir = delu_doc::test_dir::test_dir("delu-set-aside");
        let p = dir.join("shortcuts.json");
        let bad = dir.join("shortcuts.json.bad");
        let _ = std::fs::remove_file(&bad);
        assert_eq!(read_json_or_set_aside::<BTreeMap<String, String>>(&p), None);
        assert!(!bad.exists(), "a missing file is not set aside");
        std::fs::write(&p, br#"{"a":"cmd-k"}"#).unwrap();
        let m = read_json_or_set_aside::<BTreeMap<String, String>>(&p).unwrap();
        assert_eq!(m.get("a").map(String::as_str), Some("cmd-k"));
        std::fs::write(&p, br#"{"a":"cmd-k""#).unwrap();
        assert_eq!(read_json_or_set_aside::<BTreeMap<String, String>>(&p), None);
        assert!(!p.exists(), "the broken file moved");
        assert_eq!(std::fs::read(&bad).unwrap(), br#"{"a":"cmd-k""#);
    }

    /// A06-02: a provider this build does not know (a newer build's) keeps the rest of the file.
    #[test]
    fn an_unknown_provider_keeps_the_other_preferences() {
        let p: super::Preferences = serde_json::from_str(
            r#"{"prefs_schema":1,"reader":{"provider":"martian","max_notes":3}}"#,
        )
        .unwrap();
        assert_eq!(
            p.reader.provider,
            crate::delu_settings::Provider::NotConnected
        );
        assert_eq!(p.reader.max_notes, 3);
    }
}

#[cfg(test)]
mod look_tests {
    use super::{
        Preferences, app_look, paper_caption, resolved_look, title_glides_shown, ui_font_labels,
    };

    /// Item 3: the Paper mode caption explains only choices the row offers on this
    /// platform (the web build offers Off and On, never Auto).
    #[test]
    fn the_paper_caption_matches_the_choices_offered() {
        let offered_auto = super::paper_setting_words().contains(&"");
        let caption = paper_caption();
        assert_eq!(
            caption.contains("Auto"),
            offered_auto,
            "caption {caption:?} vs offered auto={offered_auto}"
        );
    }

    /// Item 4: the middle Interface size choice reads Default, like Text size.
    #[test]
    fn interface_size_says_default() {
        assert_eq!(ui_font_labels(), ["Small", "Default", "Large"]);
    }

    /// Item 22: with Motion off (Title glides in unavailable), the switch shows
    /// off instead of staying on.
    #[test]
    fn title_glides_shows_off_when_unavailable() {
        assert!(title_glides_shown(true, true));
        assert!(!title_glides_shown(true, false));
        assert!(!title_glides_shown(false, true));
        assert!(!title_glides_shown(false, false));
    }

    /// Item 39: on the web the look is the app's, stored apart from any library:
    /// a stored app look wins over one library file's copy, and with none stored
    /// the file's own choice stands.
    #[test]
    fn the_app_look_wins_over_a_library_copy() {
        let mut p = Preferences::default();
        p.appearance = "light".into();
        p.dark_style = "black".into();
        assert_eq!(
            app_look(Some(("dark", "")), &p),
            ("dark".to_string(), String::new()),
            "the stored app look replaces the library copy"
        );
        assert_eq!(
            app_look(Some(("", "black")), &p),
            (String::new(), "black".to_string()),
            "an explicitly stored empty (System) still wins"
        );
        assert_eq!(
            app_look(None, &p),
            ("light".to_string(), "black".to_string()),
            "nothing stored yet: the file's choice stands"
        );
    }

    #[test]
    fn the_look_follows_the_preference_then_the_system() {
        assert!(!resolved_look("light", true));
        assert!(resolved_look("dark", false));
        assert!(resolved_look("", true));
        assert!(!resolved_look("", false));
        assert!(resolved_look("system", true));
        assert!(!resolved_look("system", false));
    }

    /// Slice 1 (owner decision): a first run has no stored look, so the system wins
    /// either way — the default and a file that never stored the key read the same.
    #[test]
    fn a_first_run_follows_the_system() {
        let fresh = Preferences::default();
        assert_eq!(fresh.appearance, "", "no stored look on a first run");
        assert!(resolved_look(&fresh.appearance, true));
        assert!(!resolved_look(&fresh.appearance, false));
        let unstated: Preferences = serde_json::from_str("{}").expect("reads");
        assert_eq!(unstated.appearance, "");
        assert!(resolved_look(&unstated.appearance, true));
        assert!(!resolved_look(&unstated.appearance, false));
    }

    /// The load path itself: no preferences file on disk means the default look, so
    /// nothing overrides the system before the person picks Light or Dark.
    #[gpui::test]
    fn a_missing_preferences_file_follows_the_system(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        assert!(!file.exists(), "a fresh test root has no preferences file");
        crate::settings::load();
        let p = crate::settings::prefs();
        assert_eq!(
            p.appearance, "",
            "no file: no stored look to beat the system"
        );
        assert!(resolved_look(&p.appearance, true));
        assert!(!resolved_look(&p.appearance, false));
    }
}
