//! 版本历史: a drawer on the right while the page itself shows the chosen
//! snapshot in place, read-only — the Google Docs / 飞书 shape. The drawer is
//! the index (grouped by day, with the size of each change); the page is the
//! preview; 显示改动 tints the blocks that version added or rewrote.
//!
//! Nothing here writes the previewed text back: the editor is put in reading
//! mode (`Editor::set_preview`) and `flush` refuses while a preview is up.

use crate::app::{HEADER_H, Workspace};
use crate::delu_mobile::insets;
use crate::design::{
    Button, ButtonSize, Popover, SCRUBBER_H, ScrubTick, Scrubber, Segment, Segmented,
    fraction_for_index, menu as dmenu, nearest_tick,
};
use crate::editor::core::Core;
use crate::input::{TextField, TextFieldEvent};
use crate::theme::{self, Theme};
use crate::ui::{format_date, format_time};
use delu_doc::changes::Change;
use delu_doc::model::BlockId;
use delu_doc::versions::Version;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The drawer sits inside the note, flush with its right edge.
pub const DRAWER_W: f32 = 300.;
pub const BANNER_H: f32 = 40.;
/// Room the bar's four buttons need in their full words. With less, the lesser
/// ones shorten theirs; Restore this version keeps its own.
const FULL_BUTTONS_W: f32 = 500.;
/// The drawer head's side padding: where its title and timeline start and end.
const HEADER_PAD: f32 = 14.;
/// The compact (phone-width) banner stacks the title over its buttons and the
/// drawer starts below it, so Restore this version is not buried under the
/// drawer (the wide banner ends where the drawer begins; at phone width that
/// would leave the buttons no room).
pub const COMPACT_BANNER_H: f32 = 66.;

pub struct HistoryView {
    pub id: String,
    pub versions: Vec<Version>,
    pub selected: Option<String>,
    /// 显示改动: tint the blocks this version added or rewrote.
    pub marks: bool,
    /// 仅看命名版本.
    pub named_only: bool,
    /// `+lines −lines` per snapshot, against the one before it.
    pub delta: HashMap<String, (usize, usize)>,
    pub error: Option<String>,
    pub list_scroll: ScrollHandle,
    /// The track handle's fraction (0 oldest .. 1 Now); 1.0 at rest.
    pub scrub_pos: f32,
    /// A pointer is on the track: the label shows and selection syncs do
    /// not snap the handle back to a tick.
    pub scrub_dragging: bool,
    /// The pointer's fraction over the desktop track (hover label), if any.
    pub scrub_hover: Option<f32>,
    /// The neighbouring pair currently blended in the page: (older version,
    /// newer version — `None` is the live note). `None` when no blend runs.
    pub scrub_pair: Option<(String, Option<String>)>,
    /// Pick changes (slice 5): the in-progress picks from the previewed
    /// version, while the pick view replaces the page.
    pub pick: Option<crate::pick_view::PickState>,
    /// The drawer face is up (it hides while the pick view replaces the
    /// page, so the pick toolbar is not under it).
    pub drawer_open: bool,
    /// The live note holds a clash pair or a legacy callout (set when the drawer opens).
    pub clash_here: bool,
    /// Snapshot name → sidecar caption ("This device · laptop" /
    /// "Other device · phone") for clash-pair snapshots (slice 5 polish).
    /// Caption only: no named-version semantics, pruning unchanged.
    pub clash_captions: HashMap<String, String>,
    /// Snapshots that failed to parse: dimmed ticks, never chosen.
    pub unreadable: HashSet<String>,
}

/// The editor state before the preview began — document, caret, selection and
/// undo stack — so 返回当前 is exact.
pub struct Preview {
    pub core: Core,
    pub reading: bool,
    pub name: String,
}

pub struct VersionRename {
    pub name: String,
    pub field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

/// The drawer's gap from the window's right edge.
fn drawer_right() -> f32 {
    insets::room(insets::safe().right, 8.)
}

/// What the drawer takes from the right of the note while it is open.
fn drawer_reserve(open: bool) -> f32 {
    if open { DRAWER_W + drawer_right() } else { 0. }
}

fn restored_message() -> &'static str {
    crate::settings::tr("已恢复到所选版本", "Restored that version")
}

fn day_key(secs: u64) -> (i64, u32, u32) {
    let (y, m, d, _, _) = crate::time::civil(secs);
    (y, m, d)
}

fn day_label(secs: u64) -> SharedString {
    let now = crate::time::now();
    let day = day_key(secs);
    if day == day_key(now) {
        crate::settings::tr("今天", "Today").into()
    } else if day == day_key(now.saturating_sub(86_400)) {
        crate::settings::tr("昨天", "Yesterday").into()
    } else {
        format_date(secs).into()
    }
}

fn hhmm(secs: u64) -> String {
    let (_, _, _, h, mi) = crate::time::civil(secs);
    format!("{h:02}:{mi:02}")
}

/// `+12 行 −3 行`, or the note that this is the earliest snapshot.
fn delta_text(name: &str, delta: &HashMap<String, (usize, usize)>) -> String {
    match delta.get(name).copied() {
        None => crate::settings::tr("最早的一份", "Earliest").to_string(),
        // Same line count, different text (a rewrite inside one line): the
        // version exists, it just cannot be summarised in lines.
        Some((0, 0)) => crate::settings::tr("与上一份同行数", "Same length").to_string(),
        Some((a, 0)) => crate::localized_format!("+{} 行", "+{} lines", a),
        Some((0, r)) => crate::localized_format!("−{} 行", "−{} lines", r),
        Some((a, r)) => crate::localized_format!("+{} 行 −{} 行", "+{} −{} lines", a, r),
    }
}

impl HistoryView {
    /// The versions the track and list show, oldest first (`versions` is
    /// stored newest first).
    fn visible_oldest_first(&self) -> Vec<&Version> {
        self.versions
            .iter()
            .rev()
            .filter(|v| !self.named_only || v.label.is_some())
            .collect()
    }

    /// One tick per visible version, oldest first, plus Now at the right end.
    fn scrub_ticks(&self) -> Vec<ScrubTick> {
        let mut ticks: Vec<ScrubTick> = self
            .visible_oldest_first()
            .iter()
            .map(|v| ScrubTick {
                named: v.label.is_some(),
                dim: self.unreadable.contains(&v.name),
                now: false,
                label: tick_label(v),
            })
            .collect();
        ticks.push(ScrubTick {
            named: false,
            dim: false,
            now: true,
            label: "Now".to_string(),
        });
        ticks
    }

    /// The track shows when there is at least one version beside Now.
    fn shows_track(&self) -> bool {
        self.scrub_ticks().len() >= 2
    }

    /// The fraction of the tick naming `name`, if it is on the track.
    fn fraction_of(&self, name: &str) -> Option<f32> {
        let vis = self.visible_oldest_first();
        vis.iter()
            .position(|v| v.name == name)
            .map(|i| fraction_for_index(i, vis.len() + 1))
    }

    /// Snap the handle to the selected version's tick (or Now when none
    /// is selected or it is filtered out). No-op while dragging.
    fn sync_scrub_pos(&mut self) {
        if self.scrub_dragging {
            return;
        }
        self.scrub_pos = self
            .selected
            .as_deref()
            .and_then(|n| self.fraction_of(n))
            .unwrap_or(1.);
    }
}

fn tick_label(v: &Version) -> String {
    let mut s = format!("{}, {}", format_date(v.ms / 1000), hhmm(v.ms / 1000));
    if let Some(l) = &v.label {
        s.push_str(&format!(" · {l}"));
    }
    s
}

/// The compact banner's height, with or without the track row.
fn compact_banner_h(show_track: bool) -> f32 {
    COMPACT_BANNER_H + if show_track { SCRUBBER_H } else { 0. }
}

/// Each version's line delta against the next older one, by version name: the one
/// loop the drawer and its refresh share (A12-07).
fn version_line_deltas(
    store: &crate::shared_store::SharedStore,
    id: &str,
    versions: &[Version],
) -> HashMap<String, (usize, usize)> {
    let mut delta = HashMap::new();
    for (i, v) in versions.iter().enumerate() {
        let Some(older) = versions.get(i + 1) else {
            continue;
        };
        if let Ok(lines) = store.version_diff(&store.key(id), &v.name, Some(&older.name)) {
            delta.insert(v.name.clone(), delu_doc::diff::counts(&lines));
        }
    }
    delta
}

/// Whether a block kind blends word by word (Playful), crossfades whole
/// (code), or does not blend here at all (tables, images, equations and
/// other whole-block kinds switch with the union doc). Inline objects on
/// either side also stay out: their second shaping cannot be mirrored.
fn morph_words(kind: &delu_doc::model::BlockKind) -> Option<bool> {
    use delu_doc::model::BlockKind as K;
    match kind {
        K::Text | K::Heading { .. } | K::Bullet | K::Ordered { .. } | K::Todo { .. } | K::Quote => {
            Some(true)
        }
        K::Code { .. } => Some(false),
        _ => None,
    }
}

fn has_inline_object(text: &delu_doc::model::RichText) -> bool {
    text.spans().any(|(_, m)| m.inline.is_some())
}

/// Every block of a document by id, children included (the pairs walk the
/// same flattening).
fn blocks_by_id<'a>(
    blocks: &'a [delu_doc::model::Block],
    out: &mut HashMap<BlockId, &'a delu_doc::model::Block>,
) {
    for b in blocks {
        out.insert(b.id, b);
        blocks_by_id(&b.children, out);
    }
}

/// The top-level index of the ancestor of `id` in `blocks`, for placing a
/// cut block in the union near its old neighbours.
fn top_level_index(blocks: &[delu_doc::model::Block], id: BlockId) -> Option<usize> {
    fn contains(b: &delu_doc::model::Block, id: BlockId) -> bool {
        b.id == id || b.children.iter().any(|c| contains(c, id))
    }
    blocks.iter().position(|b| contains(b, id))
}

/// The union document of two versions (spec section 3.3): the newer doc's
/// structure, with each cut block of the older doc placed at the top level
/// near where it stood, plus the morph entry of every block that blends.
/// `words_ok` is false under Motion Gentle (everything crossfades).
/// `None` past the pair cap, when scrubbing steps instead.
fn scrub_union(
    old: &delu_doc::model::Document,
    new: &delu_doc::model::Document,
    words_ok: bool,
) -> Option<(
    delu_doc::model::Document,
    HashMap<BlockId, (crate::editor::text::MorphSide, bool)>,
    HashMap<BlockId, crate::editor::view::WholeScrub>,
)> {
    use delu_doc::changes::BlockPair;
    let pairs = delu_doc::changes::block_pairs(old, new)?;
    let (mut old_by_id, mut new_by_id) = (HashMap::new(), HashMap::new());
    blocks_by_id(&old.blocks, &mut old_by_id);
    blocks_by_id(&new.blocks, &mut new_by_id);
    let mut entries: HashMap<BlockId, (crate::editor::text::MorphSide, bool)> = HashMap::new();
    let mut whole: HashMap<BlockId, crate::editor::view::WholeScrub> = HashMap::new();
    let mut blocks: Vec<delu_doc::model::Block> = new.blocks.clone();
    let mut inserted: HashSet<BlockId> = HashSet::new();
    for (pi, pair) in pairs.iter().enumerate() {
        match pair {
            BlockPair::Same { .. } => {}
            BlockPair::Changed { old: oid, new: nid } => {
                let (Some(ob), Some(nb)) = (old_by_id.get(oid), new_by_id.get(nid)) else {
                    continue;
                };
                let inline = has_inline_object(&ob.text) || has_inline_object(&nb.text);
                match (!inline).then(|| morph_words(&nb.kind)).flatten() {
                    Some(words) => {
                        entries.insert(
                            *nid,
                            (
                                crate::editor::text::MorphSide::Changed(ob.text.clone()),
                                words_ok && words,
                            ),
                        );
                    }
                    None => {
                        whole.insert(
                            *nid,
                            crate::editor::view::WholeScrub::Crossfade((*ob).clone()),
                        );
                    }
                }
            }
            BlockPair::Added { new: nid } => {
                let Some(nb) = new_by_id.get(nid) else {
                    continue;
                };
                match (!has_inline_object(&nb.text))
                    .then(|| morph_words(&nb.kind))
                    .flatten()
                {
                    Some(words) => {
                        entries.insert(
                            *nid,
                            (crate::editor::text::MorphSide::Opens, words_ok && words),
                        );
                    }
                    None => {
                        whole.insert(*nid, crate::editor::view::WholeScrub::FadeIn);
                    }
                }
            }
            BlockPair::Cut { old: oid } => {
                let Some(ob) = old_by_id.get(oid) else {
                    continue;
                };
                match (!has_inline_object(&ob.text))
                    .then(|| morph_words(&ob.kind))
                    .flatten()
                {
                    Some(words) => {
                        entries.insert(
                            *oid,
                            (crate::editor::text::MorphSide::Closes, words_ok && words),
                        );
                    }
                    None => {
                        whole.insert(*oid, crate::editor::view::WholeScrub::FadeOut);
                    }
                }
                // Place the cut block after the nearest preceding pair's
                // top-level block (or before the next one's, else at ends).
                let mut at: Option<usize> = None;
                for prev in pairs[..pi].iter().rev() {
                    let nid = match prev {
                        BlockPair::Same { new, .. }
                        | BlockPair::Changed { new, .. }
                        | BlockPair::Added { new } => Some(*new),
                        BlockPair::Cut { .. } => None,
                        _ => None,
                    };
                    if let Some(nid) = nid
                        && let Some(ix) = top_level_index(&new.blocks, nid)
                    {
                        at = Some(ix + 1);
                        break;
                    }
                }
                if at.is_none() {
                    for next in pairs[pi + 1..].iter() {
                        let nid = match next {
                            BlockPair::Same { new, .. }
                            | BlockPair::Changed { new, .. }
                            | BlockPair::Added { new } => Some(*new),
                            BlockPair::Cut { .. } => None,
                            _ => None,
                        };
                        if let Some(nid) = nid
                            && let Some(ix) = top_level_index(&new.blocks, nid)
                        {
                            at = Some(ix);
                            break;
                        }
                    }
                }
                // `blocks` starts as the new top level; previously inserted
                // cuts shift later anchors, so walk past them.
                let mut ix = at.unwrap_or(0).min(blocks.len());
                if at.is_some()
                    && pairs[..pi]
                        .iter()
                        .any(|p| matches!(p, BlockPair::Cut { .. }))
                {
                    while ix < blocks.len() && inserted.contains(&blocks[ix].id) {
                        ix += 1;
                    }
                }
                blocks.insert(ix, (*ob).clone());
                inserted.insert(*oid);
            }
            _ => {}
        }
    }
    // Whole blocks the pairs never see (a table's own text is empty; its
    // cells are not rows): match by kind in order, comparing content with
    // ids stripped. Equal content crossfades nothing; a changed match
    // crossfades whole, one-sided ones fade.
    {
        use delu_doc::changes::BlockPair as BP;
        let paired: HashSet<BlockId> = pairs
            .iter()
            .flat_map(|p| match p {
                BP::Same { old, new } | BP::Changed { old, new } => vec![*old, *new],
                BP::Added { new } => vec![*new],
                BP::Cut { old } => vec![*old],
                _ => vec![],
            })
            .collect();
        fn collect_whole<'a>(
            blocks: &'a [delu_doc::model::Block],
            paired: &HashSet<BlockId>,
            out: &mut Vec<&'a delu_doc::model::Block>,
        ) {
            for b in blocks {
                if morph_words(&b.kind).is_none() && !paired.contains(&b.id) {
                    out.push(b);
                }
                collect_whole(&b.children, paired, out);
                if let delu_doc::model::BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            collect_whole(&cell.blocks, paired, out);
                        }
                    }
                }
            }
        }
        fn content_key(b: &delu_doc::model::Block) -> String {
            let mut s = format!(
                "{:?}|{}",
                std::mem::discriminant(&b.kind),
                b.text.plain_text()
            );
            if let delu_doc::model::BlockKind::Table(t) = &b.kind {
                for row in &t.rows {
                    for cell in row {
                        for cb in &cell.blocks {
                            s.push_str(&content_key(cb));
                            s.push(';');
                        }
                    }
                }
            }
            for c in &b.children {
                s.push_str(&content_key(c));
                s.push(';');
            }
            s
        }
        let (mut olds, mut news) = (Vec::new(), Vec::new());
        collect_whole(&old.blocks, &paired, &mut olds);
        collect_whole(&new.blocks, &paired, &mut news);
        let mut used_old: HashSet<BlockId> = HashSet::new();
        for nb in &news {
            let matched = olds.iter().find(|ob| {
                !used_old.contains(&ob.id)
                    && std::mem::discriminant(&ob.kind) == std::mem::discriminant(&nb.kind)
            });
            match matched {
                Some(ob) => {
                    used_old.insert(ob.id);
                    if content_key(ob) != content_key(nb) {
                        whole.insert(
                            nb.id,
                            crate::editor::view::WholeScrub::Crossfade((*ob).clone()),
                        );
                    }
                }
                None => {
                    whole.insert(nb.id, crate::editor::view::WholeScrub::FadeIn);
                }
            }
        }
        for ob in olds.iter().filter(|ob| !used_old.contains(&ob.id)) {
            whole.insert(ob.id, crate::editor::view::WholeScrub::FadeOut);
            let at = top_level_index(&old.blocks, ob.id)
                .unwrap_or(0)
                .min(blocks.len());
            blocks.insert(at, (*ob).clone());
        }
    }
    Some((
        delu_doc::model::Document {
            front: None,
            title: new.title.clone(),
            icon: new.icon.clone(),
            cover: new.cover.clone(),
            blocks,
        },
        entries,
        whole,
    ))
}

/// Whether `text` holds a clash pair or a legacy conflict callout.
pub(crate) fn note_has_clash(text: &str) -> bool {
    !delu_sync::find_clashes(text).is_empty() || !delu_sync::find_conflicts(text).is_empty()
}
/// The newest recorded clash pair for `id`: (local snapshot name, other
/// snapshot name, other device name) from the sidecar under `history/<id>/`.
pub(crate) fn clash_pair_names(
    internal: &std::path::Path,
    id: &str,
) -> Option<(String, String, String)> {
    let text =
        delu_doc::vfs::read_to_string(internal.join("history").join(id).join("clash-pairs.jsonl"))
            .ok()?;
    let last = text.lines().rev().find(|l| !l.trim().is_empty())?;
    let v: serde_json::Value = serde_json::from_str(last).ok()?;
    Some((
        v.get("local")?.as_str()?.to_string(),
        v.get("other")?.as_str()?.to_string(),
        v.get("other_device")?.as_str()?.to_string(),
    ))
}

/// One sidecar entry: a clash pair's two snapshots and devices, recorded at
/// sync time (`clash-pairs.jsonl`, one line per recorded pair).
#[derive(Clone)]
pub(crate) struct ClashEntry {
    pub local: String,
    pub local_device: String,
    pub other: String,
    pub other_device: String,
    pub ts: u64,
}

/// Every recorded clash-pair sidecar entry for `id`, in file order.
pub(crate) fn clash_pair_entries(internal: &std::path::Path, id: &str) -> Vec<ClashEntry> {
    let Ok(text) =
        delu_doc::vfs::read_to_string(internal.join("history").join(id).join("clash-pairs.jsonl"))
    else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(ClashEntry {
                local: v.get("local")?.as_str()?.to_string(),
                local_device: v.get("local_device")?.as_str()?.to_string(),
                other: v.get("other")?.as_str()?.to_string(),
                other_device: v.get("other_device")?.as_str()?.to_string(),
                ts: v.get("ts")?.as_u64()?,
            })
        })
        .collect()
}

/// Drawer captions for clash-pair snapshots, from the sidecar entries:
/// each pair's local snapshot reads "This device · {local device}", its
/// other snapshot "Other device · {other device}". Later entries win.
pub(crate) fn clash_captions(entries: &[ClashEntry]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for e in entries {
        out.insert(
            e.local.clone(),
            format!("This device \u{b7} {}", e.local_device),
        );
        out.insert(
            e.other.clone(),
            format!("Other device \u{b7} {}", e.other_device),
        );
    }
    out
}

/// The frontmatter head entry line for `key` in `text` (with its byte range,
/// excluding the terminator), when the key sits in the head.
pub(crate) fn head_entry_line(text: &str, key: &str) -> Option<(String, std::ops::Range<usize>)> {
    let mut at = 0usize;
    let mut seen_open = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        if !seen_open {
            seen_open = body.trim_end() == "---";
            at += line.len();
            continue;
        }
        if body.trim_end() == "---" || body.trim_end() == "..." {
            break;
        }
        if body
            .split_once(':')
            .is_some_and(|(k, _)| k.trim_end() == key)
        {
            return Some((body.to_string(), at..at + body.len()));
        }
        at += line.len();
    }
    None
}

/// The spoken form of a relative time ("2 min ago" → "2 minutes ago").
fn spoken_rel(rel: &str) -> String {
    rel.replace(
        " min ago",
        if rel.starts_with("1 ") {
            " minute ago"
        } else {
            " minutes ago"
        },
    )
    .replace(
        " h ago",
        if rel.starts_with("1 ") {
            " hour ago"
        } else {
            " hours ago"
        },
    )
}

/// The other side's snapshot name from the newest clash-pair sidecar entry
/// for `id` under `internal` (the versions root), if one was recorded.
pub(crate) fn clash_other_snapshot(internal: &std::path::Path, id: &str) -> Option<String> {
    clash_pair_names(internal, id).map(|(_, other, _)| other)
}

impl Workspace {
    pub fn open_history(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_restore_undo(cx);
        // Old versions take the page: the note is left, and its comment field with it.
        self.reader_submit_editing(cx);
        self.finish_title(cx);
        self.flush(cx);
        let versions = self.store.versions(&self.store.key(id));
        let delta = version_line_deltas(&self.store, id, &versions);
        // One parse per version marks the ticks that cannot be chosen.
        let unreadable: HashSet<String> = versions
            .iter()
            .filter(|v| {
                self.store
                    .version_document(&self.store.key(id), &v.name)
                    .is_err()
            })
            .map(|v| v.name.clone())
            .collect();
        let first = versions.first().map(|v| v.name.clone());
        let clash_here = self
            .store
            .current_text(&self.store.key(id))
            .is_ok_and(|t| note_has_clash(&t));
        let clash_captions = self
            .sync_library_root()
            .map(|root| {
                clash_captions(&clash_pair_entries(
                    &root.join(delu_doc::store::INTERNAL),
                    id,
                ))
            })
            .unwrap_or_default();
        self.history = Some(HistoryView {
            id: id.to_string(),
            versions,
            selected: None,
            marks: true,
            named_only: false,
            delta,
            error: None,
            list_scroll: ScrollHandle::new(),
            scrub_pos: 1.,
            scrub_hover: None,
            scrub_pair: None,
            pick: None,
            drawer_open: true,
            clash_here,
            scrub_dragging: false,
            unreadable,
            clash_captions,
        });
        self.doc_menu = false;
        self.doc_sub = None;
        self.mark_history_drawer(true, cx);
        match first {
            Some(name) => self.preview_version(&name, window, cx),
            None => {
                self.preview = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    /// Show a snapshot in the page, read-only. The first call remembers what
    /// the editor held so 返回当前 can put it back untouched.
    pub fn preview_version(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let id = h.id.clone();
        let marks_on = h.marks;
        let Some(index) = h.versions.iter().position(|v| v.name == name) else {
            return;
        };
        let previous = h.versions.get(index + 1).map(|v| v.name.clone());
        let doc = match self.store.version_document(&self.store.key(&id), name) {
            Ok(d) => d,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        // Marks must come from *this* parse: block ids are minted per parse,
        // so a separately parsed copy would tint nothing.
        let marks: HashMap<BlockId, Change> = match previous.filter(|_| marks_on) {
            Some(prev) => self
                .store
                .version_document(&self.store.key(&id), &prev)
                .ok()
                .map(|older| delu_doc::changes::block_changes(&older, &doc))
                .unwrap_or_default()
                .into_iter()
                .collect(),
            None => HashMap::new(),
        };
        if self.preview.is_none()
            && let Some(ed) = &self.editor
        {
            let e = ed.read(cx);
            self.preview = Some(Preview {
                core: e.core.clone(),
                reading: e.read_only,
                name: name.to_string(),
            });
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.receive_document(&Core::new(doc), cx);
                e.set_read_only(true, cx);
                e.set_preview(true, cx);
                e.diff_marks = (!marks.is_empty()).then_some(marks);
                e.scrub_morph = None;
                // A much older version is often shorter: start at its top
                // instead of leaving the view past the end.
                e.page.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
                cx.notify();
            });
        }
        if let Some(p) = self.preview.as_mut() {
            p.name = name.to_string()
        }
        if let Some(h) = self.history.as_mut() {
            h.selected = Some(name.to_string());
            h.error = None;
            h.scrub_pair = None;
            h.sync_scrub_pos();
        }
        cx.notify();
    }

    /// Back to the live document: the exact editor state from before.
    pub fn exit_preview(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.preview.take() else { return };
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.receive_document(&p.core, cx);
                e.diff_marks = None;
                e.scrub_morph = None;
                e.set_preview(false, cx);
                e.set_read_only(p.reading, cx);
                cx.notify();
            });
        }
        if let Some(h) = self.history.as_mut() {
            h.selected = None;
            h.scrub_pair = None;
            h.sync_scrub_pos()
        }
        cx.notify();
    }

    /// Dragging the track: the handle follows the pointer. With Motion
    /// Playful or Gentle the page blends the two neighbouring versions
    /// (slice 2); with Off — or a pair that will not blend — it steps to
    /// the nearer version, as it always has.
    pub fn scrub_to(&mut self, value: f32, window: &mut Window, cx: &mut Context<Self>) {
        let plan = {
            let Some(h) = self.history.as_mut() else {
                return;
            };
            h.scrub_pos = value.clamp(0., 1.);
            h.scrub_dragging = true;
            let vis: Vec<String> = h
                .visible_oldest_first()
                .iter()
                .map(|v| v.name.clone())
                .collect();
            if vis.is_empty() {
                return;
            }
            let span = vis.len() as f32;
            let f = (h.scrub_pos * span).min(span - 1e-4);
            let i = f.floor() as usize;
            let t = f - i as f32;
            let older = vis[i].clone();
            let newer = vis.get(i + 1).cloned();
            let nearer = if t < 0.5 {
                Some(older.clone())
            } else {
                newer.clone()
            };
            (i, t, older, newer, nearer)
        };
        let (_i, t, older, newer, nearer) = plan;
        let level = crate::design::motion::level();
        let mut blended = false;
        if level != crate::design::motion::Level::Off {
            let pair = (older.clone(), newer.clone());
            let current = self.history.as_ref().and_then(|h| h.scrub_pair.clone());
            if current.as_ref() != Some(&pair) {
                blended = self.show_scrub_pair(&older, newer.as_deref(), t, level, cx);
            } else if let Some(ed) = &self.editor {
                ed.update(cx, |e, cx| {
                    if let Some(sm) = e.scrub_morph.as_mut() {
                        sm.t = t;
                        sm.settle = None;
                    }
                    cx.notify();
                });
                blended = true;
            }
        }
        if blended {
            // The list row and the banner follow the nearer tick.
            let shown = nearer.clone().unwrap_or_else(|| older.clone());
            if let Some(p) = self.preview.as_mut() {
                p.name = shown.clone();
            }
            if let Some(h) = self.history.as_mut() {
                h.selected = nearer;
            }
        } else if let Some(name) = nearer
            && self.history.as_ref().and_then(|h| h.selected.as_deref()) != Some(name.as_str())
        {
            self.preview_version(&name, window, cx);
        }
        cx.notify();
    }

    /// Put the blend of one neighbouring pair in the page: the union
    /// document in the preview editor, morph entries per changed block.
    /// Returns false when the pair cannot blend (then `scrub_to` steps).
    fn show_scrub_pair(
        &mut self,
        older_name: &str,
        newer_name: Option<&str>,
        t: f32,
        level: crate::design::motion::Level,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(h) = self.history.as_ref() else {
            return false;
        };
        let id = h.id.clone();
        let Ok(old_doc) = self
            .store
            .version_document(&self.store.key(&id), older_name)
        else {
            return false;
        };
        let new_doc = match newer_name {
            Some(name) => match self.store.version_document(&self.store.key(&id), name) {
                Ok(d) => d,
                Err(_) => return false,
            },
            None => match self.preview.as_ref() {
                // The live note, exactly as the editor held it.
                Some(p) => p.core.doc.clone(),
                None => match self.editor.as_ref() {
                    Some(ed) => ed.read(cx).core.doc.clone(),
                    None => return false,
                },
            },
        };
        let words_ok = level == crate::design::motion::Level::Playful;
        let Some((union, entries, whole)) = scrub_union(&old_doc, &new_doc, words_ok) else {
            return false;
        };
        if self.preview.is_none()
            && let Some(ed) = &self.editor
        {
            let e = ed.read(cx);
            self.preview = Some(Preview {
                core: e.core.clone(),
                reading: e.read_only,
                name: older_name.to_string(),
            });
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.receive_document(&Core::new(union), cx);
                e.set_read_only(true, cx);
                e.set_preview(true, cx);
                e.diff_marks = None;
                e.scrub_morph = Some(crate::editor::view::ScrubMorph {
                    t,
                    entries,
                    whole,
                    anchor_ix: e.page.logical_scroll_top().item_ix,
                    above_px: px(0.),
                    measured: false,
                    settle: None,
                });
                cx.notify();
            });
        }
        if let Some(h) = self.history.as_mut() {
            h.scrub_pair = Some((older_name.to_string(), newer_name.map(str::to_string)));
        }
        true
    }

    /// Releasing the track: settle on the nearest tick over at most 160 ms
    /// (the editor advances it and lands by event); the right-hand tick
    /// returns to Now. Without a blend, settle at once as before.
    pub fn scrub_release(&mut self, value: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (target, settle) = {
            let Some(h) = self.history.as_mut() else {
                return;
            };
            h.scrub_dragging = false;
            let ticks = h.scrub_ticks();
            let idx = nearest_tick(value, &ticks);
            h.scrub_pos = fraction_for_index(idx, ticks.len());
            let vis: Vec<String> = h
                .visible_oldest_first()
                .iter()
                .map(|v| v.name.clone())
                .collect();
            let target = if idx + 1 >= ticks.len() {
                None
            } else {
                vis.get(idx).cloned()
            };
            // A blend settles only onto one of its own two ticks.
            let settle = match &h.scrub_pair {
                Some((older, newer)) => {
                    let older_ix = vis.iter().position(|v| v == older);
                    match older_ix {
                        Some(oi) if idx == oi => Some((0.0f32, Some(older.clone()))),
                        Some(oi) if idx == oi + 1 => Some((1.0f32, newer.clone())),
                        _ => None,
                    }
                }
                None => None,
            };
            (target, settle)
        };
        if let Some((to_t, settle_target)) = settle
            && let Some(ed) = &self.editor
        {
            let started_t = ed.read(cx).scrub_morph.as_ref().map(|sm| sm.t);
            match started_t {
                Some(t) if (t - to_t).abs() > f32::EPSILON => {
                    let settle_target = settle_target.clone();
                    ed.update(cx, |e, cx| {
                        if let Some(sm) = e.scrub_morph.as_mut() {
                            sm.settle = Some((t, to_t, crate::clock::now(), settle_target));
                        }
                        cx.notify();
                    });
                    return;
                }
                _ => {
                    self.scrub_settled(settle_target, window, cx);
                    return;
                }
            }
        }
        match target {
            None => self.exit_preview(cx),
            Some(name) => self.preview_version(&name, window, cx),
        }
    }

    /// A scrub settle landed (the editor's event): show that version plain.
    pub fn scrub_settled(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.scrub_morph = None;
                cx.notify();
            });
        }
        if let Some(h) = self.history.as_mut() {
            h.scrub_pair = None;
        }
        match target {
            None => self.exit_preview(cx),
            Some(name) => self.preview_version(&name, window, cx),
        }
    }

    /// Left/Right keys with the drawer open: step one tick (skipping the
    /// versions that cannot be read), landing plain on that version.
    pub fn scrub_step(&mut self, dir: i32, window: &mut Window, cx: &mut Context<Self>) {
        let target = {
            let Some(h) = self.history.as_ref() else {
                return;
            };
            let vis: Vec<(String, bool)> = h
                .visible_oldest_first()
                .iter()
                .map(|v| (v.name.clone(), h.unreadable.contains(&v.name)))
                .collect();
            // Index among ticks: 0..vis.len() are versions, vis.len() is Now.
            let cur = h
                .selected
                .as_ref()
                .and_then(|s| vis.iter().position(|(n, _)| n == s))
                .unwrap_or(vis.len());
            let mut ix = cur as i32 + dir;
            let mut found: Option<Option<String>> = None;
            while ix >= 0 && ix <= vis.len() as i32 {
                let ixu = ix as usize;
                if ixu == vis.len() {
                    found = Some(None);
                    break;
                }
                if !vis[ixu].1 {
                    found = Some(Some(vis[ixu].0.clone()));
                    break;
                }
                ix += dir;
            }
            match found {
                Some(t) => t,
                None => return,
            }
        };
        if let Some(h) = self.history.as_mut() {
            h.scrub_dragging = false;
        }
        match target {
            None => self.exit_preview(cx),
            Some(name) => self.preview_version(&name, window, cx),
        }
    }

    // ── Pick changes (slice 5) ──────────────────────────────────────────

    /// 选择改动: line the previewed version up against the note now. Only
    /// for Markdown notes; the XML format has no pick in this version.
    pub fn open_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let Some(p) = self.preview.as_ref() else {
            return;
        };
        if self.editor.as_ref().is_none_or(|e| !e.read(cx).markdown) {
            return;
        }
        let (id, version_name) = (h.id.clone(), p.name.clone());
        let a_raw = match self.store.version_text(&self.store.key(&id), &version_name) {
            Ok(t) => t,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        let b_text = match self.store.current_text(&self.store.key(&id)) {
            Ok(t) => t,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        let label = h
            .versions
            .iter()
            .find(|v| v.name == version_name)
            .map(tick_label)
            .unwrap_or_else(|| version_name.clone());
        if let Some(h) = self.history.as_mut() {
            h.pick = Some(crate::pick_view::PickState::new(
                version_name,
                label,
                a_raw,
                b_text,
            ));
            h.drawer_open = false;
        }
        cx.notify();
    }

    fn restore_pick(&mut self, pick: crate::pick_view::PickState) {
        if let Some(h) = self.history.as_mut() {
            h.pick = Some(pick);
        }
    }

    /// Drop the picks and put the version back in the page.
    pub fn close_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.history.as_mut().and_then(|h| h.pick.take()) else {
            return;
        };
        if let Some(h) = self.history.as_mut() {
            h.drawer_open = true;
        }
        if pick.previewed_result {
            self.preview_version(&pick.version_name, window, cx);
        }
        cx.notify();
    }

    pub fn keep_picking(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
        }
        cx.notify();
    }

    /// Esc/Cancel in the pick view: Preview → back to the picks; picks →
    /// ask first; nothing taken → back to the version.
    pub fn pick_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        enum Step {
            BackToList,
            Close,
            Confirm,
            None,
        }
        let step = match self.history.as_ref().and_then(|h| h.pick.as_ref()) {
            Some(p) if p.preview => Step::BackToList,
            Some(p) if p.confirm_drop => Step::Close,
            Some(p) if p.take_a.is_empty() => Step::Close,
            Some(_) => Step::Confirm,
            None => Step::None,
        };
        match step {
            Step::BackToList => self.back_to_picks(cx),
            Step::Close => self.close_pick(window, cx),
            Step::Confirm => {
                if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
                    p.confirm_drop = true;
                }
                cx.notify();
            }
            Step::None => {}
        }
    }

    pub fn back_to_picks(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.preview = false;
        }
        cx.notify();
    }

    pub fn toggle_pick_hunk(&mut self, id: delu_sync::HunkId, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
            p.toggle_hunk(id);
        }
        cx.notify();
    }

    pub fn toggle_pick_block(&mut self, block: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
            p.toggle_block(block);
        }
        cx.notify();
    }

    pub fn toggle_pick_sentence(&mut self, block: usize, sentence: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
            p.menu_sentence = None;
            p.toggle_sentence(block, sentence);
        }
        cx.notify();
    }

    pub fn pick_take_all(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
            p.take_a = p.hunks.as_slice().iter().map(|h| h.id).collect();
        }
        cx.notify();
    }

    pub fn pick_clear_all(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.confirm_drop = false;
            p.take_a.clear();
        }
        cx.notify();
    }

    pub fn open_pick_sentence_menu(
        &mut self,
        block: usize,
        sentence: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.menu_sentence = Some((block, sentence));
        }
        cx.notify();
    }

    /// A click on a change: once takes the run, twice in the same sentence
    /// (within 400 ms) takes the sentence instead.
    pub fn pick_span_clicked(
        &mut self,
        hid: delu_sync::HunkId,
        block: usize,
        sentence: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = crate::clock::now();
        let double = matches!(
            self.history.as_ref().and_then(|h| h.pick.as_ref()).and_then(|p| p.last_click),
            Some((b, s, t)) if b == block && s == sentence
                && now.duration_since(t) < std::time::Duration::from_millis(400)
        );
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.last_click = Some((block, sentence, now));
            p.confirm_drop = false;
            if double {
                p.menu_sentence = None;
                p.toggle_sentence(block, sentence);
            } else {
                p.toggle_hunk(hid);
            }
        }
        cx.notify();
    }

    /// Preview: the composed result rendered read-only in the page.
    pub fn preview_pick(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.history.as_ref().and_then(|h| h.pick.as_ref()) else {
            return;
        };
        let result = match pick.result_text() {
            Ok(r) => r,
            Err(_) => {
                if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
                    p.error = Some((
                        crate::settings::tr("预览失败", "Preview failed").to_string(),
                        crate::settings::tr("什么都没有改动", "Nothing was changed").to_string(),
                    ));
                }
                cx.notify();
                return;
            }
        };
        let title = self
            .preview
            .as_ref()
            .map_or_else(String::new, |p| p.core.doc.title.plain_text());
        let doc = crate::markdown::parse_file(&result, &title, None);
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.receive_document(&Core::new(doc), cx);
                e.set_read_only(true, cx);
                e.set_preview(true, cx);
                e.diff_marks = None;
                e.scrub_morph = None;
                cx.notify();
            });
        }
        if let Some(p) = self.history.as_mut().and_then(|h| h.pick.as_mut()) {
            p.preview = true;
            p.previewed_result = true;
            p.menu_sentence = None;
        }
        cx.notify();
    }

    /// The library folder on the screen: the open note's, else the one in front, whose page
    /// (or empty state) is shown with no note open. The open note's is the library it is read
    /// from and saved to, not its row's: two folders that hold one name give it one id, and
    /// the rows then carry both.
    pub(crate) fn sync_library_root(&self) -> Option<PathBuf> {
        let top = self
            .current
            .as_ref()
            .and_then(|id| self.store.top_of(id))
            .or_else(|| self.store.active_top())?;
        self.store.top_path(&top)
    }

    /// Review for one clash pair: the History pick view over the two
    /// snapshots taken at sync time; saving splices the composed span into
    /// the live note (snapshot first, through the normal pick save).
    pub fn open_clash_pick(
        &mut self,
        pair: delu_sync::ClashConflict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(root) = self.sync_library_root() else {
            return;
        };
        let internal = root.join(delu_doc::store::INTERNAL);
        let Some((local_name, other_name, other_device)) = clash_pair_names(&internal, &id) else {
            self.show_toast(
                "No snapshots to review this merge from yet; both versions are in the note text.",
                cx,
            );
            return;
        };
        let read = |name: &str| {
            delu_doc::versions::read_bytes(&internal, &id, name, false)
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
        };
        let (Some(a_raw), Some(b_local)) = (read(&other_name), read(&local_name)) else {
            self.show_toast(
                "No snapshots to review this merge from yet; both versions are in the note text.",
                cx,
            );
            return;
        };
        let Ok(live) = self.store.current_text(&self.store.key(&id)) else {
            return;
        };
        self.open_history(&id, window, cx);
        let when = self
            .history
            .as_ref()
            .and_then(|h| h.versions.iter().find(|v| v.name == other_name))
            .map_or_else(String::new, |v| {
                format!("{}, {}", format_date(v.ms / 1000), hhmm(v.ms / 1000))
            });
        let clash_segs = {
            let prop = delu_sync::is_property_pair(&live, &pair);
            if prop {
                let key = pair
                    .first
                    .lines()
                    .next()
                    .and_then(|line| line.split_once(':'))
                    .map_or("", |(k, _)| k.trim_end());
                head_entry_line(&b_local, key)
                    .map(|(line, range)| (pair.first.clone(), line, range))
            } else if b_local.contains(&pair.first) && !b_local.contains(&pair.second) {
                b_local.find(&pair.first).map(|i| {
                    (
                        pair.second.clone(),
                        pair.first.clone(),
                        i..i + pair.first.len(),
                    )
                })
            } else if b_local.contains(&pair.second) && !b_local.contains(&pair.first) {
                b_local.find(&pair.second).map(|i| {
                    (
                        pair.first.clone(),
                        pair.second.clone(),
                        i..i + pair.second.len(),
                    )
                })
            } else {
                b_local.find(&pair.first).map(|i| {
                    (
                        pair.second.clone(),
                        pair.first.clone(),
                        i..i + pair.first.len(),
                    )
                })
            }
        };
        let mut pick = crate::pick_view::PickState::new(
            other_name.clone(),
            format!("This device · {other_device} · {when}"),
            a_raw,
            b_local,
        );
        pick.title = crate::settings::tr("复查此次合并", "Review this merge").to_string();
        pick.clash = Some(crate::pick_view::ClashPick {
            live_text: live,
            span: pair.range.clone(),
            segs: clash_segs,
        });
        if let Some(h) = self.history.as_mut() {
            h.pick = Some(pick);
        }
        cx.notify();
    }

    /// Whether the open note currently holds a clash pair or a legacy callout.
    /// One code path on desktop, Android and web (the sidecar reads go
    /// through `delu_doc::vfs`, so the browser's OPFS store works too).
    pub(crate) fn current_has_clash(&self) -> bool {
        let Some(id) = self.current.as_ref() else {
            return false;
        };
        self.store
            .current_text(&self.store.key(id))
            .is_ok_and(|t| note_has_clash(&t))
    }

    /// The conflicts to show: from the last scan and the last report, minus
    /// what was set aside. Shared: both builds keep the same fields.
    pub(crate) fn sync_items(&self) -> Vec<crate::delu_sync::model::Item> {
        crate::delu_sync::model::visible_items(
            &self.sync.items,
            &self.sync.notices,
            &self.sync.ignored,
        )
    }

    /// The other side's clash snapshot of `id` from the newest sidecar pair entry.
    fn clash_other_snapshot_for(&self, id: &str) -> Option<String> {
        let root = self.sync_library_root()?;
        clash_other_snapshot(&root.join(delu_doc::store::INTERNAL), id)
    }

    /// Review entry (§7): open the clash pick view over the two snapshots
    /// taken at sync time; without snapshots (a clash from another path),
    /// fall back to History previewing the other side's snapshot.
    pub(crate) fn sync_review_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else {
            return;
        };
        if !self.flush(cx) {
            return;
        }
        if !self.current_has_clash() {
            self.show_toast("No clash to review in this note.", cx);
            return;
        }
        if self.clash_other_snapshot_for(&id).is_some()
            && let Ok(live) = self.store.current_text(&self.store.key(&id))
            && let Some(pair) = delu_sync::find_whole_clashes(&live).into_iter().next()
        {
            self.open_clash_pick(pair, window, cx);
            return;
        }
        self.open_history(&id, window, cx);
        if let Some(name) = self.clash_other_snapshot_for(&id) {
            self.preview_version(&name, window, cx);
        }
    }

    /// Top-bar / Settings entry: review the open note's clash, else open the
    /// first clashed note from the last round, else the first item's note,
    /// else sync now. Never runs a sync while a reviewable item exists.
    #[cfg_attr(
        target_family = "wasm",
        allow(
            dead_code,
            reason = "its Settings/top-bar callers are native-only; the web reaches clash review via the palette, History banner and label menu"
        )
    )]
    pub(crate) fn sync_review_first_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) {
            return;
        }
        if self.current_has_clash() {
            self.sync_review_merge(window, cx);
            return;
        }
        if let Some(path) = self.sync.last_clash_paths.first().cloned()
            && self.open_sync_path(&path, window, cx)
        {
            self.sync_review_merge(window, cx);
            return;
        }
        if let Some(item) = self.sync_items().into_iter().next() {
            let is_copy = matches!(item.kind, crate::delu_sync::model::ItemKind::Copy { .. });
            if self.open_sync_path(&item.path, window, cx) {
                if is_copy {
                    self.show_toast(
                        "A copy from another device sits beside this note. Compare them here, or dismiss it from Settings sync.",
                        cx,
                    );
                }
                return;
            }
        }
        // Git sync exists only natively; the browser's sync-now is Delu Sync.
        #[cfg(not(target_family = "wasm"))]
        self.sync_run(cx);
        #[cfg(target_family = "wasm")]
        self.dsync_run(cx);
    }

    /// Opens the note at library-relative `path` by store id; false if unknown.
    #[cfg_attr(
        target_family = "wasm",
        allow(
            dead_code,
            reason = "only sync_review_first_item calls this, and it is native-only in practice (see there)"
        )
    )]
    fn open_sync_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(root) = self.sync_library_root() else {
            return false;
        };
        let Some(row) = self
            .entries
            .iter()
            .find(|e| {
                self.store
                    .file_path(&e.key())
                    .and_then(|p| {
                        p.strip_prefix(&root)
                            .ok()
                            .map(|r| r.to_string_lossy() == path)
                    })
                    .unwrap_or(false)
            })
            .map(crate::store::Entry::key)
        else {
            return false;
        };
        self.open_key(&row, window, cx);
        true
    }

    /// Hands the editor its clash label data (mockup-sync-clash frames 1/7),
    /// per pair (round-1 review B1/M6): orientation and device/time come
    /// from the sidecar entry whose local snapshot holds this pair's local
    /// version, falling back to the newest entry and name order. Cached on
    /// the live-text hash + sidecar stat so autosaves do not re-read
    /// snapshots (round-1 review M9).
    pub(crate) fn refresh_clash_info(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let live = self
            .store
            .current_text(&self.store.key(&id))
            .unwrap_or_default();
        let internal = self
            .sync_library_root()
            .map(|root| root.join(delu_doc::store::INTERNAL));
        let sidecar_stat = internal.as_ref().map_or((0u64, 0u64), |root| {
            let p = root.join("history").join(&id).join("clash-pairs.jsonl");
            delu_doc::vfs::metadata(&p).map_or((0, 0), |m| {
                (
                    m.len(),
                    m.modified()
                        .ok()
                        .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos() as u64),
                )
            })
        });
        let src_key = {
            use std::hash::{Hash, Hasher};
            let mut h = rustc_hash::FxHasher::default();
            live.hash(&mut h);
            sidecar_stat.0.hash(&mut h);
            sidecar_stat.1.hash(&mut h);
            h.finish()
        };
        if src_key != 0 && ed.read(cx).clash_info.src_key == src_key {
            return;
        }
        let pairs = delu_sync::find_whole_clashes(&live);
        let entries: Vec<ClashEntry> = internal
            .as_ref()
            .map_or_else(Vec::new, |root| clash_pair_entries(root, &id));
        let mut snap_cache: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut info = crate::editor::view::ClashInfo {
            src_key,
            dir: self
                .store
                .file_path(&self.store.key(&id))
                .and_then(|p| p.parent().map(std::path::Path::to_path_buf)),
            ..Default::default()
        };
        for (i, pair) in pairs.iter().enumerate() {
            let prop = delu_sync::is_property_pair(&live, pair);
            fn snap_contains_plain(snap: &str, seg: &str) -> bool {
                if seg.is_empty() {
                    return false;
                }
                let snap_pairs = delu_sync::find_clashes(snap);
                let mut from = 0;
                while let Some(rel) = snap[from..].find(seg) {
                    let at = from + rel;
                    if !snap_pairs
                        .iter()
                        .any(|p| at >= p.range.start && at < p.range.end)
                    {
                        return true;
                    }
                    from = at + 1;
                }
                false
            }
            let key = pair
                .first
                .lines()
                .next()
                .and_then(|line| line.split_once(':'))
                .map_or("", |(k, _)| k.trim_end())
                .to_string();
            let head_line = if prop {
                head_entry_line(&live, &key).map(|(line, _)| line)
            } else {
                None
            };
            let (first_seg, second_seg) = if prop {
                (head_line.clone().unwrap_or_default(), pair.first.clone())
            } else {
                (pair.first.clone(), pair.second.clone())
            };
            let mut chosen: Option<(usize, bool)> = None;
            if let Some(root) = &internal {
                // Newest entry first; a segment counts only where it stands
                // as plain text in the snapshot, not inside a carried pair.
                for (ei, entry) in entries.iter().enumerate().rev() {
                    let snap = snap_cache.entry(entry.local.clone()).or_insert_with(|| {
                        delu_doc::versions::read_bytes(root, &id, &entry.local, false)
                            .map(|b| String::from_utf8_lossy(&b).into_owned())
                            .unwrap_or_default()
                    });
                    let has_first = !first_seg.is_empty() && snap_contains_plain(snap, &first_seg);
                    let has_second =
                        !second_seg.is_empty() && snap_contains_plain(snap, &second_seg);
                    if has_first ^ has_second {
                        chosen = Some((ei, has_first));
                        break;
                    }
                }
            }
            let proven = chosen.is_some();
            let (device, rel, mine_first) = match chosen {
                Some((ei, mf)) => {
                    let e = &entries[ei];
                    (e.other_device.clone(), crate::ui::when(e.ts), mf)
                }
                None => match entries.last() {
                    Some(e) => (e.other_device.clone(), String::new(), true),
                    None => ("another device".to_string(), String::new(), true),
                },
            };
            let neutral_pair = match chosen
                .map(|(ei, _)| &entries[ei])
                .or_else(|| entries.last())
            {
                Some(e) => {
                    if e.local_device.as_bytes() <= e.other_device.as_bytes() {
                        (e.local_device.clone(), e.other_device.clone())
                    } else {
                        (e.other_device.clone(), e.local_device.clone())
                    }
                }
                None => ("another device".to_string(), "another device".to_string()),
            };
            let spoken = if rel.is_empty() {
                format!("Also from {device}. Choose what to keep.")
            } else {
                format!(
                    "Also from {device}, {}. Choose what to keep.",
                    spoken_rel(&rel)
                )
            };
            info.devices.push(device);
            info.rels.push(rel);
            info.spokents.push(spoken);
            info.mine_first.push(mine_first);
            info.proven.push(proven);
            let (mine, theirs) = if mine_first {
                (&first_seg, &second_seg)
            } else {
                (&second_seg, &first_seg)
            };
            info.deleted
                .push(match (proven, mine.trim(), theirs.trim()) {
                    (true, "", _) => Some(crate::editor::view::Deleted::Here),
                    (true, _, "") => Some(crate::editor::view::Deleted::There),
                    _ => None,
                });
            info.neutral_devices.push(neutral_pair);
            info.other_texts.push(if mine_first {
                second_seg.clone()
            } else {
                first_seg.clone()
            });
            if prop && info.property.is_none() {
                let other_entry = if mine_first {
                    pair.first.clone()
                } else {
                    head_line.clone().unwrap_or_default()
                };
                let own_entry = if mine_first {
                    head_line.clone().unwrap_or_default()
                } else {
                    pair.first.clone()
                };
                info.property = Some(crate::editor::view::ClashProperty {
                    ordinal: i,
                    key: key.clone(),
                    value: other_entry,
                    own: own_entry,
                });
            }
        }
        ed.update(cx, |e, cx| {
            if e.clash_info != info {
                e.clash_info = info;
                e.invalidate_clashes();
                cx.notify();
            }
        });
    }

    /// Review… for pair `ordinal`: the History pick view (existing flow).
    pub(crate) fn open_clash_review(
        &mut self,
        ordinal: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush(cx) {
            return;
        }
        let Some(id) = self.current.clone() else {
            return;
        };
        let Ok(live) = self.store.current_text(&self.store.key(&id)) else {
            return;
        };
        match delu_sync::find_whole_clashes(&live).get(ordinal).cloned() {
            Some(pair) => self.open_clash_pick(pair, window, cx),
            None => self.refresh_clash_info(cx),
        }
    }

    /// One label-menu choice for pair `ordinal` (mockup-sync-clash frames
    /// 2/5): snapshot-then-write through `replace_text` (History snapshots
    /// the live bytes first), then a toast offering Undo.
    pub(crate) fn resolve_clash(
        &mut self,
        ordinal: usize,
        choice: crate::editor::view::ClashChoice,
        first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        use crate::editor::view::{ClashChoice, Deleted};
        if matches!(choice, ClashChoice::Review) {
            return self.open_clash_review(ordinal, window, cx);
        }
        let (mine_first, deleted) = self.editor.as_ref().map_or((true, None), |e| {
            let info = &e.read(cx).clash_info;
            (info.mine_first_at(ordinal), info.deleted_at(ordinal))
        });
        if !self.flush(cx) {
            return;
        }
        let Some(id) = self.current.clone() else {
            return;
        };
        let Ok(live) = self.store.current_text(&self.store.key(&id)) else {
            return;
        };
        let pairs = delu_sync::find_whole_clashes(&live);
        let Some(pair) = pairs.get(ordinal) else {
            self.refresh_clash_info(cx);
            return;
        };
        let (action, toast_msg, mine_first) = match choice {
            ClashChoice::KeepMine => (
                delu_sync::ClashAction::KeepMine,
                if deleted == Some(Deleted::Here) {
                    "Left it out · the other is in History"
                } else {
                    "Kept yours · the other is in History"
                },
                mine_first,
            ),
            ClashChoice::UseThisOne => (
                delu_sync::ClashAction::UseOther,
                match deleted {
                    Some(Deleted::Here) => "Brought it back",
                    Some(Deleted::There) => "Deleted · yours is in History",
                    None => "Used that one · yours is in History",
                },
                mine_first,
            ),
            ClashChoice::KeepBoth => (
                delu_sync::ClashAction::KeepBoth,
                "Kept both versions",
                mine_first,
            ),
            ClashChoice::KeepThisOne => {
                (delu_sync::ClashAction::KeepMine, "Kept this version", first)
            }
            ClashChoice::Review => (
                delu_sync::ClashAction::KeepBoth,
                "Kept both versions",
                mine_first,
            ),
        };
        let new_text = delu_sync::apply_clash_action(&live, pair, action, mine_first);
        // Nothing to write, and nothing to say was done.
        if new_text == live {
            return self.refresh_clash_info(cx);
        }
        match self
            .store
            .replace_text(&self.store.key(&id), &new_text, &live)
        {
            Ok(doc) => {
                if let Some(ed) = &self.editor {
                    ed.update(cx, |e, cx| e.replace_document_undoable(doc, cx));
                }
                self.unsaved = false;
                self.status = crate::app::SaveStatus::Saved;
                self.refresh_clash_info(cx);
                let ws = cx.entity().downgrade();
                let undo_id = id.clone();
                let undo_text = live;
                self.show_toast_with(
                    crate::design::Toast::new(crate::editor_ui::ToastKind::Success, toast_msg)
                        .action("Undo", move |window, cx| {
                            let _ = ws.update(cx, |w, cx| {
                                w.undo_clash_text(&undo_id, &undo_text, window, cx)
                            });
                        }),
                    cx,
                );
            }
            Err(_) => {
                self.show_toast(
                    crate::settings::tr("无法解决此次合并", "Could not resolve this merge"),
                    cx,
                );
                self.refresh_clash_info(cx);
            }
        }
        cx.notify();
    }

    /// The clash toast's Undo: put the pre-action bytes back (snapshotting
    /// the action's result first, like every write).
    pub(crate) fn undo_clash_text(
        &mut self,
        id: &str,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush(cx) {
            return;
        }
        let Ok(current) = self.store.current_text(&self.store.key(id)) else {
            return;
        };
        if let Ok(doc) = self.store.replace_text(&self.store.key(id), text, &current) {
            if self.current.as_deref() == Some(id)
                && let Some(ed) = &self.editor
            {
                ed.update(cx, |e, cx| e.replace_document_undoable(doc, cx));
            }
            self.refresh_clash_info(cx);
            cx.notify();
        }
    }

    /// Save as new version: compose, snapshot-then-write through
    /// `replace_text`, land the result as one undo step, close History.
    /// A note changed on disk writes nothing and re-lines the picks up
    /// against the new text.
    pub fn save_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some(mut pick) = self.history.as_mut().and_then(|h| h.pick.take()) else {
            return;
        };
        if pick.take_a.is_empty() && pick.clash.is_none() {
            self.restore_pick(pick);
            return;
        }
        let id = self
            .history
            .as_ref()
            .map_or_else(String::new, |h| h.id.clone());
        let fail = (
            crate::settings::tr("保存失败", "Save failed").to_string(),
            crate::settings::tr("当前版本保持原样", "The note stays as it was").to_string(),
        );
        let result = match pick.result_text() {
            Ok(r) => r,
            Err(_) => {
                pick.error = Some(fail);
                self.restore_pick(pick);
                cx.notify();
                return;
            }
        };
        // Clash picks splice the composed span into the live note instead of
        // replacing it wholesale with the snapshot compose. The span composes
        // only the two clash versions (round-1 review H3): hunks outside the
        // clash never leak into it.
        let (result, expect) = if let Some(clash) = &pick.clash {
            let span_text: String = match &clash.segs {
                Some((other_seg, local_seg, b_range)) => {
                    let seg_hunks = delu_sync::hunks(other_seg, local_seg);
                    let mut take: std::collections::BTreeSet<delu_sync::HunkId> =
                        Default::default();
                    for h in seg_hunks.as_slice() {
                        let lo = b_range.start + h.b.start;
                        let hi = b_range.start + h.b.end;
                        let hit = pick.hunks.as_slice().iter().any(|wh| {
                            pick.take_a.contains(&wh.id)
                                && crate::pick_view::ranges_overlap(&wh.b, &(lo..hi))
                        });
                        if hit {
                            take.insert(h.id);
                        }
                    }
                    let pieces = delu_sync::compose(&seg_hunks, &take);
                    delu_sync::render(other_seg, local_seg, &pieces)
                        .unwrap_or_else(|_| local_seg.clone())
                }
                None => crate::pick_view::splice_region(&result, &pick.b_text).to_string(),
            };
            let live = &clash.live_text;
            (
                format!(
                    "{}{}{}",
                    &live[..clash.span.start],
                    span_text,
                    &live[clash.span.end..]
                ),
                clash.live_text.clone(),
            )
        } else {
            (result, pick.b_text.clone())
        };
        match self
            .store
            .replace_text(&self.store.key(&id), &result, &expect)
        {
            Ok(doc) => {
                let taken = pick.take_a.len();
                let when = self
                    .history
                    .as_ref()
                    .and_then(|h| h.versions.iter().find(|v| v.name == pick.version_name))
                    .map_or_else(String::new, |v| {
                        format!("{}, {}", format_date(v.ms / 1000), hhmm(v.ms / 1000))
                    });
                self.exit_preview(cx);
                if let Some(ed) = &self.editor {
                    ed.update(cx, |e, cx| e.replace_document_undoable(doc, cx));
                }
                self.history = None;
                self.mark_history_drawer(false, cx);
                self.unsaved = false;
                self.status = crate::app::SaveStatus::Saved;
                self.sync_document(window, cx);
                self.refresh_clash_info(cx);
                self.entries.set(self.store.list());
                self.sort();
                self.show_toast_with(
                    crate::design::Toast::new(
                        crate::editor_ui::ToastKind::Success,
                        crate::settings::tr("已保存一个新版本", "Saved a new version"),
                    )
                    .description(if taken == 1 {
                        format!("1 change taken from {when}. The text before is in History.")
                    } else {
                        format!("{taken} changes taken from {when}. The text before is in History.")
                    }),
                    cx,
                );
                cx.notify();
            }
            Err(e) if e.downcast_ref::<delu_doc::store::ChangedOnDisk>().is_some() => {
                match self.store.current_text(&self.store.key(&id)) {
                    Ok(new_b) => {
                        pick.b_text = new_b;
                        let a_raw = pick.a_raw.clone();
                        let b_text = pick.b_text.clone();
                        pick.hunks = delu_sync::hunks(&a_raw, &b_text);
                        pick.take_a.clear();
                        pick.confirm_drop = false;
                        pick.menu_sentence = None;
                        pick.preview = false;
                        if pick.previewed_result {
                            let name = pick.version_name.clone();
                            self.preview_version(&name, window, cx);
                        }
                        pick.error = Some((
                            crate::settings::tr("此笔记在磁盘上已更改", "This note changed on disk")
                                .to_string(),
                            crate::settings::tr(
                                "什么都没有保存。你的选择已清空；请对着新文本重新选择。",
                                "Nothing was saved. Your picks were cleared; pick again against the new text.",
                            )
                            .to_string(),
                        ));
                    }
                    Err(_) => pick.error = Some(fail),
                }
                self.restore_pick(pick);
                cx.notify();
            }
            Err(_) => {
                pick.error = Some(fail);
                self.restore_pick(pick);
                cx.notify();
            }
        }
    }

    pub fn close_history(&mut self, cx: &mut Context<Self>) {
        self.exit_preview(cx);
        self.history = None;
        self.version_rename = None;
        self.mark_history_drawer(false, cx);
        cx.notify();
    }

    /// Tell the editor whether Esc belongs to the drawer.
    fn mark_history_drawer(&self, on: bool, cx: &mut Context<Self>) {
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.history_drawer = on;
                cx.notify();
            });
        }
    }

    /// Flip 显示改动 without reloading the page: only the tints change.
    pub fn toggle_history_marks(&mut self, cx: &mut Context<Self>) {
        let Some(h) = self.history.as_mut() else {
            return;
        };
        h.marks = !h.marks;
        let on = h.marks;
        // While a scrub blend is up the page is the union doc: the flip is
        // remembered and the tints come back with the settled preview.
        if h.scrub_pair.is_some() {
            cx.notify();
            return;
        }
        let Some(name) = h.selected.clone() else {
            return;
        };
        let (id, versions) = (h.id.clone(), h.versions.clone());
        let previous = versions
            .iter()
            .position(|v| v.name == name)
            .and_then(|i| versions.get(i + 1).map(|v| v.name.clone()));
        // The snapshot on screen is the one the ids must match, so compare
        // against the editor's own document rather than a fresh parse.
        let shown = self.editor.as_ref().map(|ed| ed.read(cx).core.doc.clone());
        let marks: HashMap<BlockId, Change> = match (previous.filter(|_| on), shown) {
            (Some(prev), Some(shown)) => self
                .store
                .version_document(&self.store.key(&id), &prev)
                .ok()
                .map(|older| delu_doc::changes::block_changes(&older, &shown))
                .unwrap_or_default()
                .into_iter()
                .collect(),
            _ => HashMap::new(),
        };
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.diff_marks = (!marks.is_empty()).then_some(marks);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn toggle_history_named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_blending = self
            .history
            .as_ref()
            .is_some_and(|h| h.scrub_pair.is_some());
        if let Some(h) = self.history.as_mut() {
            h.named_only = !h.named_only;
            h.sync_scrub_pos();
        }
        if was_blending {
            // The filtered track may no longer hold the blended pair:
            // land plain on the selected version.
            let selected = self.history.as_ref().and_then(|h| h.selected.clone());
            self.scrub_settled(selected, window, cx);
            return;
        }
        cx.notify();
    }

    /// 保存当前版本: bypasses the interval; identical text still adds nothing.
    pub fn save_version_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        if !self.flush(cx) {
            return;
        }
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let id = h.id.clone();
        match self.store.save_version_now(&self.store.key(&id)) {
            Ok(true) => self.show_toast_kind(
                crate::editor_ui::ToastKind::Success,
                crate::settings::tr("已保存当前版本", "Saved a version"),
                cx,
            ),
            // Identical text never adds a snapshot; say so rather than let the
            // click look broken.
            Ok(false) => self.show_toast_kind(
                crate::editor_ui::ToastKind::Info,
                crate::settings::tr("与最新版本相同", "Same as the newest version"),
                cx,
            ),
            Err(e) => return self.set_history_error(e.to_string(), cx),
        }
        self.refresh_history(window, cx);
    }

    /// Re-read the list, keeping the preview where it is (or on the newest).
    fn refresh_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let id = h.id.clone();
        let keep = h.selected.clone();
        // The list moved under the picks: drop them rather than compose
        // against a version the preview no longer shows.
        if let Some(h) = self.history.as_mut() {
            h.pick = None;
        }
        let versions = self.store.versions(&self.store.key(&id));
        let delta = version_line_deltas(&self.store, &id, &versions);
        let unreadable: HashSet<String> = versions
            .iter()
            .filter(|v| {
                self.store
                    .version_document(&self.store.key(&id), &v.name)
                    .is_err()
            })
            .map(|v| v.name.clone())
            .collect();
        // Only follow a version if the page was already showing one: 保存当前
        // 版本 from the live document must leave the user on the live document.
        let was_previewing = self.preview.is_some();
        let target = keep
            .filter(|k| versions.iter().any(|v| &v.name == k))
            .or_else(|| {
                was_previewing
                    .then(|| versions.first().map(|v| v.name.clone()))
                    .flatten()
            });
        if let Some(h) = self.history.as_mut() {
            h.versions = versions;
            h.delta = delta;
            h.error = None;
            h.unreadable = unreadable;
        }
        match target {
            Some(name) => self.preview_version(&name, window, cx),
            None => {
                // The last version went away: the page must not stay on it.
                if was_previewing {
                    self.exit_preview(cx)
                }
                if let Some(h) = self.history.as_mut() {
                    h.selected = None;
                    h.sync_scrub_pos()
                }
                cx.notify();
            }
        }
    }

    pub fn restore_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some((id, name)) = self
            .history
            .as_ref()
            .and_then(|h| h.selected.clone().map(|n| (h.id.clone(), n)))
        else {
            return;
        };
        let before = delu_doc::store::own_front(&self.store.front_matter_of(&self.store.key(&id)));
        let doc = match self.store.restore_version(&self.store.key(&id), &name) {
            Ok(d) => d,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        // The preview holds the live editor state from before it began: its
        // unsaved tail (a flush that failed before the drawer opened never
        // reached disk or 版本历史) is kept there before the restore replaces
        // it, never silently dropped (A07-02).
        if self.unsaved
            && let Some(p) = &self.preview
        {
            let live = p.core.doc.clone();
            let _ = self.store.with(Some(&self.store.key(&id)), |s| {
                s.keep_unsaved(&id, &live);
                Ok(())
            });
        }
        // Leave the preview first: from here on the editor holds the live
        // document again, undo history and all, and `flush` must work.
        self.close_history(cx);
        if self.store.save(&self.store.key(&id), &doc).is_err() {
            self.show_toast_with(
                crate::design::Toast::new(
                    crate::editor_ui::ToastKind::Error,
                    crate::settings::tr("恢复失败", "Restore failed"),
                )
                .description(crate::settings::tr(
                    "当前版本保持原样",
                    "The current version stays as it was",
                )),
                cx,
            );
            return;
        }
        let after = delu_doc::store::own_front(&self.store.front_matter_of(&self.store.key(&id)));
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| e.restore_document(doc, before, after, cx));
        }
        self.unsaved = false;
        self.status = crate::app::SaveStatus::Saved;
        self.sync_document(window, cx);
        self.entries.set(self.store.list());
        self.sort();
        self.offer_restore_undo(window, cx);
    }

    /// "Restored that version · Undo", up until the person next edits: its
    /// Undo is ⌘Z, so after an edit it would take back that edit instead.
    fn offer_restore_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        // ⌘Z is the editor's. A phone would raise its keyboard for it.
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            let focus = ed.read(cx).focus.clone();
            window.focus(&focus, cx);
        }
        ed.update(cx, |e, cx| e.undo_toast(restored_message(), cx));
        self.restore_undo_up = true;
    }

    /// Takes the restore's message away: the person edited, or left the note.
    pub(crate) fn drop_restore_undo(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.restore_undo_up) {
            crate::design::toast::dismiss_where(
                self.window,
                |_, title| title == restored_message(),
                cx,
            );
        }
    }

    pub fn version_as_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some((id, name)) = self
            .history
            .as_ref()
            .and_then(|h| h.selected.clone().map(|n| (h.id.clone(), n)))
        else {
            return;
        };
        let meta = self
            .history
            .as_ref()
            .and_then(|h| h.versions.iter().find(|v| v.name == name))
            .map(|v| (v.label.clone(), v.ms));
        match self.store.version_document(&self.store.key(&id), &name) {
            Ok(mut doc) => {
                // Name the copy after *which* snapshot it is: a bare "副本" or
                // "的历史版本" says nothing when several exist side by side.
                let (label, ms) = meta.unwrap_or_default();
                let tag = label.unwrap_or_else(|| match ms {
                    0 => String::new(),
                    ms => hhmm(ms / 1000),
                });
                let base = crate::settings::display_title(&doc.title.text);
                let title = if tag.is_empty() {
                    base.to_string()
                } else {
                    crate::localized_format!("{}（{}）", "{} ({})", base, tag)
                };
                doc.title = crate::model::RichText::plain(title);
                let from_markdown = self.store.is_markdown(&self.store.key(&id));
                match self.store.create_copy(&doc, from_markdown) {
                    Ok(new) => {
                        self.entries.set(self.store.list());
                        self.sort();
                        self.close_history(cx);
                        self.open(&new, window, cx);
                    }
                    Err(e) => self.set_history_error(e.to_string(), cx),
                }
            }
            Err(e) => self.set_history_error(e.to_string(), cx),
        }
    }

    pub fn delete_selected_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some((id, name)) = self
            .history
            .as_ref()
            .and_then(|h| h.selected.clone().map(|n| (h.id.clone(), n)))
        else {
            return;
        };
        if let Err(e) = self.store.delete_version(&self.store.key(&id), &name) {
            return self.set_history_error(e.to_string(), cx);
        }
        self.refresh_history(window, cx);
    }

    /// 命名版本: the row turns into an input; Enter or clicking away saves.
    pub fn start_version_rename(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(label) = self
            .history
            .as_ref()
            .and_then(|h| h.versions.iter().find(|v| v.name == name))
            .map(|v| v.label.clone().unwrap_or_default())
        else {
            return;
        };
        let field = cx.new(|cx| {
            let mut f = TextField::new(
                crate::settings::tr("给这个版本起个名字", "Name this version"),
                cx,
            );
            f.ends_outside = true;
            f.set_text(&label, cx);
            f.select_all_text(cx);
            f
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        let subs = vec![
            cx.subscribe_in(
                &field,
                window,
                |w, _, ev: &TextFieldEvent, window, cx| match ev {
                    TextFieldEvent::Submit | TextFieldEvent::PressedOut => {
                        w.finish_version_rename(true, window, cx)
                    }
                    TextFieldEvent::Cancel => w.finish_version_rename(false, window, cx),
                    _ => {}
                },
            ),
            cx.on_blur(&focus, window, {
                let field = focus.clone();
                move |w, window, cx| {
                    if window.is_window_active()
                        && crate::design::focus::holder(window, cx).as_ref() != Some(&field)
                    {
                        w.finish_version_rename(true, window, cx)
                    }
                }
            }),
        ];
        self.version_rename = Some(VersionRename {
            name: name.to_string(),
            field,
            _subs: subs,
        });
        cx.notify();
    }

    fn finish_version_rename(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.version_rename.take() else {
            return;
        };
        if save && self.tab_refuses(cx) {
            return;
        }
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let id = h.id.clone();
        let text = if save {
            r.field.read(cx).text.clone()
        } else {
            String::new()
        };
        let label = (!text.trim().is_empty()).then(|| text.trim().to_string());
        if self
            .store
            .set_version_label(&self.store.key(&id), &r.name, label.as_deref())
            .is_err()
        {
            return self.set_history_error(
                crate::settings::tr("重命名失败", "Could not rename").to_string(),
                cx,
            );
        }
        if let Some(v) = self
            .history
            .as_mut()
            .and_then(|h| h.versions.iter_mut().find(|v| v.name == r.name))
        {
            v.label = label;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn set_history_error(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(h) = self.history.as_mut() {
            h.error = Some(msg)
        }
        cx.notify();
    }

    /// The mode bar above the page while a snapshot is on screen.
    pub(crate) fn render_history_banner(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let h = self.history.as_ref()?;
        let p = self.preview.as_ref()?;
        // Pick view: the list carries its own header; its Preview shows a
        // plain bar with the way back to the picks.
        if let Some(pick) = &h.pick {
            if !pick.preview {
                return None;
            }
            let compact_pre = f32::from(crate::window_frame::content(window).size.width)
                < crate::delu_mobile::size_class::PHONE_MAX;
            return Some(
                div()
                    .id("history-banner")
                    .debug_selector(|| "history-banner".to_owned())
                    .flex_none()
                    .h(px(if compact_pre {
                        COMPACT_BANNER_H
                    } else {
                        BANNER_H
                    }))
                    .px(px(16.))
                    .when(!compact_pre, |d| d.mr(px(drawer_reserve(h.drawer_open))))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .bg(theme::ca(crate::theme::craft::O50, 0.6))
                    .border_b_1()
                    .border_color(Theme::line_divider())
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(Theme::text())
                            .child(crate::settings::tr(
                                "正在预览你的选择",
                                "Previewing your picks",
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::outline("pick-back")
                            .sized(ButtonSize::Tool)
                            .label(crate::settings::tr("返回选择", "Back to picks"))
                            .on_click(cx.listener(|w, _, _, cx| w.back_to_picks(cx))),
                    )
                    .into_any_element(),
            );
        }
        let v = h.versions.iter().find(|v| v.name == p.name);
        let when = v.map_or_default(|v| format_time(v.ms / 1000));
        let title = match v.and_then(|v| v.label.clone()) {
            Some(label) => crate::localized_format!(
                "正在查看「{}」· {}",
                "Viewing \u{201c}{}\u{201d} · {}",
                label,
                when
            ),
            None => {
                crate::localized_format!("正在查看 {} 的版本", "Viewing the version from {}", when)
            }
        };
        // The same words as the drawer's row: a version with nothing before it says "Earliest"
        // rather than the "+0 −0 lines" a missing diff would otherwise print (QA 55: a one-word
        // change read as "+0 −0" when the note had only its earliest snapshot).
        let delta = delta_text(&p.name, &h.delta);
        let has_marks = h
            .versions
            .iter()
            .position(|x| x.name == p.name)
            .is_some_and(|i| i + 1 < h.versions.len());
        let on = h.marks && has_marks;
        let show_changes = Button::ghost("history-marks")
            .selected(on)
            .disabled(!has_marks)
            .when(has_marks, |d| {
                d.on_click(cx.listener(|w, _, _, cx| w.toggle_history_marks(cx)))
            })
            .label(crate::settings::tr("显示改动", "Show changes"))
            .into_any_element();
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        let sidebar = if self.sidebar_open {
            self.sidebar_w(window)
        } else {
            0.
        };
        // the bar's own width, between the sidebar and the drawer, less its padding
        let room = f32::from(crate::window_frame::content(window).size.width)
            - sidebar
            - drawer_reserve(h.drawer_open)
            - 32.;
        let short = compact || room < FULL_BUTTONS_W;
        let back_now = Button::outline("history-back")
            .sized(ButtonSize::Tool)
            .label(if short {
                crate::settings::tr("返回", "Back")
            } else {
                crate::settings::tr("返回当前", "Back to now")
            })
            .on_click(cx.listener(|w, _, _, cx| w.exit_preview(cx)))
            .into_any_element();
        let restore = Button::primary("history-restore")
            .sized(ButtonSize::Tool)
            .label(if compact {
                crate::settings::tr("恢复", "Restore")
            } else {
                crate::settings::tr("恢复此版本", "Restore this version")
            })
            .on_click(cx.listener(|w, _, window, cx| w.restore_selected(window, cx)))
            .debug_name("history-restore")
            .into_any_element();
        let make_review = || {
            Button::outline("history-review-clash")
                .sized(ButtonSize::Tool)
                .label(crate::settings::tr("复查此次合并", "Review this merge"))
                .on_click(cx.listener(|w, _, window, cx| w.sync_review_merge(window, cx)))
                .into_any_element()
        };
        let title_el = div()
            .flex_none()
            .text_size(px(12.))
            .text_color(Theme::text())
            .child(title);
        let delta_el = div()
            .flex_none()
            .text_size(px(11.))
            .text_color(Theme::text_caption())
            .child(delta);
        let pick_btn = Button::outline("history-pick")
            .sized(ButtonSize::Tool)
            .disabled(!self.editor.as_ref().is_some_and(|e| e.read(cx).markdown))
            .label(if short {
                crate::settings::tr("选改动", "Pick")
            } else {
                crate::settings::tr("选择改动", "Pick changes")
            })
            .on_click(cx.listener(|w, _, window, cx| w.open_pick(window, cx)))
            .debug_name("history-pick")
            .into_any_element();
        if compact {
            // Stacked, full width, and the drawer starts below it (render_history):
            // the wide row's DRAWER_W reserve would squeeze the buttons under the
            // drawer at phone width, leaving Restore unreachable. The track
            // sits between the title row and the buttons (slice 3).
            let show_track = h.shows_track();
            let mut banner = div()
                .id("history-banner")
                .debug_selector(|| "history-banner".to_owned())
                .flex_none()
                .h(px(compact_banner_h(show_track)))
                .px(px(16.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .bg(theme::ca(crate::theme::craft::O50, 0.6))
                .border_b_1()
                .border_color(Theme::line_divider())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(title_el)
                        .child(delta_el),
                );
            if show_track {
                banner = banner.child(
                    Scrubber::new("history-scrub", h.scrub_ticks(), h.scrub_pos)
                        .debug_selector("history-scrub")
                        .label_at(h.scrub_dragging.then_some(h.scrub_pos))
                        .end_labels(
                            h.visible_oldest_first()
                                .first()
                                .map_or_else(String::new, |v| format_date(v.ms / 1000)),
                            "Now",
                        )
                        .on_drag({
                            let l =
                                cx.listener(|w, v: &f32, window, cx| w.scrub_to(*v, window, cx));
                            move |v: f32, window, cx| l(&v, window, cx)
                        })
                        .on_release({
                            let l = cx
                                .listener(|w, v: &f32, window, cx| w.scrub_release(*v, window, cx));
                            move |v: f32, window, cx| l(&v, window, cx)
                        }),
                );
            }
            return Some(
                banner
                    .child(div().flex().items_center().gap(px(10.)).children([
                        show_changes,
                        back_now,
                        pick_btn,
                        restore,
                    ]))
                    .when(h.clash_here, |d| d.child(make_review()))
                    .into_any_element(),
            );
        }
        // The bar ends where the drawer begins. The buttons take a second row
        // when they do not fit beside the title, and wrap there too: none is
        // ever cut or covered.
        Some(
            div()
                .id("history-banner")
                .debug_selector(|| "history-banner".to_owned())
                .flex_none()
                .min_h(px(BANNER_H))
                .mr(px(drawer_reserve(h.drawer_open)))
                .px(px(16.))
                .py(px(6.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .bg(theme::ca(crate::theme::craft::O50, 0.6))
                .border_b_1()
                .border_color(Theme::line_divider())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .max_w_full()
                        .overflow_hidden()
                        .child(title_el)
                        .child(delta_el),
                )
                .child(
                    div()
                        .ml_auto()
                        .max_w_full()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .items_center()
                        .gap(px(10.))
                        .children([show_changes, back_now, pick_btn, restore])
                        .when(h.clash_here, |d| d.child(make_review())),
                )
                .into_any_element(),
        )
    }

    /// The 版本历史 drawer: a floating card like the app's other panels (popover surface, 13pt text,
    /// rows as menu rows). Header: title, count, 全部 / 已命名; then the versions by day; at the foot,
    /// 保存当前版本 and, for the version being previewed, 另存副本 and 删除.
    pub(crate) fn render_history(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let h = self.history.as_ref()?;
        if !h.drawer_open {
            return None;
        }
        let selected = h.selected.clone();
        let renaming = self
            .version_rename
            .as_ref()
            .map(|r| (r.name.clone(), r.field.clone()));
        let visible: Vec<Version> = h
            .versions
            .iter()
            .filter(|v| !h.named_only || v.label.is_some())
            .cloned()
            .collect();
        let mut rows: Vec<AnyElement> = vec![];
        let mut day: Option<(i64, u32, u32)> = None;
        for (i, v) in visible.iter().enumerate() {
            let key = day_key(v.ms / 1000);
            if day != Some(key) {
                day = Some(key);
                rows.push(
                    div()
                        .flex_none()
                        .h(px(30.))
                        .px(px(13.))
                        .flex()
                        .items_end()
                        .pb(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Theme::text_caption())
                        .child(day_label(v.ms / 1000))
                        .into_any_element(),
                );
            }
            let name = v.name.clone();
            let on = selected.as_deref() == Some(name.as_str());
            let group = format!("hrow-{i}");
            let delta = delta_text(&name, &h.delta);
            // A clash-pair snapshot's caption names its device (slice 5);
            // otherwise the line-delta stands.
            let delta = h.clash_captions.get(&name).cloned().unwrap_or(delta);
            let label = v.label.clone();
            let editing = renaming.as_ref().is_some_and(|(n, _)| n == &name);
            let field = renaming
                .as_ref()
                .filter(|(n, _)| n == &name)
                .map(|(_, f)| f.clone());
            let click_name = name.clone();
            rows.push(
                div()
                    .id(("history-row", i))
                    .group(group.clone())
                    .flex_none()
                    .mx(px(dmenu::PAD))
                    .h(px(if label.is_some() { 48. } else { 36. }))
                    .px(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(crate::design::G.menu_row_r))
                    .when(on, |d| d.bg(crate::design::color::accent()))
                    .when(!editing && !on, |d| d.hover(|s| s.bg(Theme::fill_hover())))
                    .when(!editing, |d| {
                        d.cursor_default().on_click(cx.listener(
                            move |w: &mut Workspace, _, window, cx| {
                                w.preview_version(&click_name, window, cx)
                            },
                        ))
                    })
                    .when(editing, |d| d.bg(Theme::fill_hover()))
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.))
                            .text_size(px(13.))
                            .text_color(crate::design::color::foreground())
                            .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(hhmm(v.ms / 1000)),
                    )
                    .child(match field {
                        Some(field) => div().flex_1().min_w_0().child(field).into_any_element(),
                        None => div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .when_some(label.clone(), |d, l| {
                                d.child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(Theme::text())
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(l),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(Theme::text_caption())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(delta.clone()),
                            )
                            .into_any_element(),
                    })
                    .when(!editing, |d| {
                        d.child(
                            Button::ghost(("history-rename", i))
                                .sized(ButtonSize::Xs)
                                .icon("pen-line")
                                .aria_label("Rename version")
                                .invisible()
                                .group_hover(group.clone(), |s| s.visible())
                                .on_click(cx.listener(move |w: &mut Workspace, _, window, cx| {
                                    w.start_version_rename(&name, window, cx)
                                })),
                        )
                    })
                    .into_any_element(),
            );
        }
        let count = h.versions.iter().filter(|v| v.label.is_some()).count();
        let has_sel = selected.is_some();
        // 全部 / 已命名: a segmented control
        let show_track = h.shows_track();
        let track_ticks = h.scrub_ticks();
        let track_pos = h.scrub_pos;
        let track_label = if h.scrub_dragging {
            Some(h.scrub_pos)
        } else {
            h.scrub_hover
        };
        let track_oldest = h
            .visible_oldest_first()
            .first()
            .map_or_else(String::new, |v| format_date(v.ms / 1000));
        let tab = |id: &'static str, text: String, on: bool| Segment::new(id, text).selected(on);
        let header = div()
            .flex_none()
            .pt(px(14.))
            .pb(px(8.))
            .px(px(HEADER_PAD))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(15.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::settings::tr("版本历史", "Version history")),
                    )
                    .child(
                        Button::ghost("history-close")
                            .sized(ButtonSize::Xs)
                            .icon("x")
                            .aria_label("Close version history")
                            .on_click(cx.listener(|w, _, _, cx| w.close_history(cx))),
                    ),
            )
            .when(show_track, |d| {
                // a sideways drag from the thumb must not start in the system's back strip: the
                // drawer's own margin and the header's padding already give the rest
                let edge = insets::room(insets::safe().right, 8.) + HEADER_PAD;
                let clear = (insets::drag_sides().1 - edge).max(0.);
                d.child(
                    div().pr(px(clear)).child(
                        Scrubber::new("history-scrub", track_ticks.clone(), track_pos)
                            .compact()
                            .debug_selector("history-scrub-drawer")
                            .label_at(track_label)
                            .end_labels(track_oldest.clone(), "Now")
                            .on_drag({
                                let l = cx
                                    .listener(|w, v: &f32, window, cx| w.scrub_to(*v, window, cx));
                                move |v: f32, window, cx| l(&v, window, cx)
                            })
                            .on_release({
                                let l = cx.listener(|w, v: &f32, window, cx| {
                                    w.scrub_release(*v, window, cx)
                                });
                                move |v: f32, window, cx| l(&v, window, cx)
                            })
                            .on_hover({
                                let l = cx.listener(|w, v: &Option<f32>, _, cx| {
                                    if let Some(h) = w.history.as_mut() {
                                        h.scrub_hover = *v;
                                    }
                                    cx.notify();
                                });
                                move |v: Option<f32>, window, cx| l(&v, window, cx)
                            }),
                    ),
                )
            })
            .child(
                Segmented::new()
                    .named("history-tabs")
                    .child(
                        tab(
                            "history-all",
                            crate::localized_format!("全部 {}", "All {}", h.versions.len()),
                            !h.named_only,
                        )
                        .on_click(cx.listener(|w, _, window, cx| {
                            if w.history.as_ref().is_some_and(|h| h.named_only) {
                                w.toggle_history_named(window, cx)
                            }
                        })),
                    )
                    .child(
                        tab(
                            "history-named",
                            crate::localized_format!("已命名 {}", "Named {}", count),
                            h.named_only,
                        )
                        .on_click(cx.listener(|w, _, window, cx| {
                            if w.history.as_ref().is_some_and(|h| !h.named_only) {
                                w.toggle_history_named(window, cx)
                            }
                        })),
                    ),
            );
        let empty = |title: &'static str, hint: &'static str| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(28.))
                .pb(px(40.))
                .child(crate::ui::icon("restore", 28., Theme::text_placeholder()))
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Theme::text())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(Theme::text_caption())
                        .text_center()
                        .child(hint),
                )
        };
        let list = if visible.is_empty() {
            if h.versions.is_empty() {
                empty(crate::settings::tr("还没有历史版本", "No versions yet"), crate::settings::tr("编辑时每 5 分钟自动保存一份。保留份数：设置 › 通用 › 版本历史。", "A version is kept every 5 minutes as you edit. How many are kept: Settings › General › Version history."))
            } else {
                empty(crate::settings::tr("还没有命名版本", "No named versions"), crate::settings::tr("点某一版上的铅笔给它起个名字。", "Tap the pencil on a version to name it."))
            }.into_any_element()
        } else {
            crate::design::scroll::make_room(
                div()
                    .id("history-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&h.list_scroll)
                    .flex()
                    .flex_col()
                    .pb(px(6.)),
                "history-list",
                dmenu::PAD,
            )
            .children(rows)
            .child(crate::design::scroll::bar_corners(
                "history-list",
                &h.list_scroll,
                0.,
                crate::design::scroll::window_r(),
            ))
            .into_any_element()
        };
        let act = |id: &'static str, text: &'static str| Button::ghost(id).label(text);
        let footer = div()
            .flex_none()
            .border_t_1()
            .border_color(Theme::line_divider())
            .p(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                Button::outline("history-snapshot")
                    .sized(ButtonSize::Tool)
                    .label(crate::settings::tr("保存当前版本", "Save version"))
                    .debug_selector(|| "history-snapshot".into())
                    .on_click(cx.listener(|w, _, window, cx| w.save_version_now(window, cx))),
            )
            .child(div().flex_1())
            // these act on the version being previewed: shown only while there is one
            .when(has_sel, |d| {
                d.child(
                    act(
                        "history-copy",
                        crate::settings::tr("另存副本", "Save as copy"),
                    )
                    .sized(ButtonSize::Tool)
                    .on_click(cx.listener(|w, _, window, cx| w.version_as_copy(window, cx))),
                )
                .child(
                    Button::destructive("history-delete")
                        .sized(ButtonSize::Tool)
                        .label(crate::settings::tr("删除", "Delete"))
                        .on_click(
                            cx.listener(|w, _, window, cx| w.delete_selected_version(window, cx)),
                        ),
                )
            });
        // At phone width the preview banner stacks (COMPACT_BANNER_H) and keeps
        // its buttons; the drawer starts below it instead of over them. The
        // banner's top is the safe-area inset plus the phone top bar, not
        // HEADER_H (the desktop bar): 51.8 + 48 on an Android phone, measured.
        let top = if self.preview.is_some()
            && f32::from(crate::window_frame::content(window).size.width)
                < crate::delu_mobile::size_class::PHONE_MAX
        {
            crate::shell::chrome::bar_h() + compact_banner_h(h.shows_track()) + 8.
        } else {
            HEADER_H + 8.
        } + insets::safe().top;
        Some(
            Popover::new("history-drawer")
                .debug_selector("history-drawer")
                .absolute()
                .top(px(top))
                .right(px(drawer_right()))
                .bottom(px(insets::foot(8.)))
                .w(px(DRAWER_W))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(header)
                .children(h.error.clone().map(|e| {
                    div()
                        .flex_none()
                        .mx(px(14.))
                        .mb(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(Theme::danger())
                        .child(e)
                }))
                .child(list)
                .child(footer)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod clash_sidecar_tests {
    use super::clash_other_snapshot;

    #[test]
    fn clash_other_snapshot_reads_newest_sidecar_entry() {
        // Review H3: the lookup must find the sidecar under history/<id>/,
        // where the snapshot writer puts it, and return the newest pair's
        // other-side snapshot name.
        let internal = delu_doc::test_dir::test_dir("delu-clash-sidecar");
        let dir = internal.join("history").join("note1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("clash-pairs.jsonl"),
            "{\"ts\":1,\"local_device\":\"phone\",\"local\":\"a.md\",\"other_device\":\"laptop\",\"other\":\"b.md\"}\n{\"ts\":2,\"local_device\":\"phone\",\"local\":\"c.md\",\"other_device\":\"laptop\",\"other\":\"d.md\"}\n",
        )
        .unwrap();
        assert_eq!(
            clash_other_snapshot(&internal, "note1").as_deref(),
            Some("d.md")
        );
        assert_eq!(clash_other_snapshot(&internal, "missing"), None);
    }

    #[test]
    fn clash_captions_name_both_devices() {
        let internal = delu_doc::test_dir::test_dir("delu-clash-captions");
        let dir = internal.join("history").join("note1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("clash-pairs.jsonl"),
            "{\"ts\":1,\"local_device\":\"phone\",\"local\":\"a.md\",\"other_device\":\"laptop\",\"other\":\"b.md\"}\n",
        )
        .unwrap();
        let entries = super::clash_pair_entries(&internal, "note1");
        let captions = super::clash_captions(&entries);
        assert_eq!(
            captions.get("a.md").map(String::as_str),
            Some("This device \u{b7} phone")
        );
        assert_eq!(
            captions.get("b.md").map(String::as_str),
            Some("Other device \u{b7} laptop")
        );
        assert!(!captions.contains_key("c.md"));
    }
}
