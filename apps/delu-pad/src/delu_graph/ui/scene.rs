//! The Graph's scene: notes, merged lines and areas, and the per-frame work of turning them into what
//! is drawn (level of detail, the hairball guard, label placement, hit tests). No GPUI here, so it is
//! unit-tested and timed (spec 6.1, 6.7, 6.10; CONSTITUTION article 4: draw only what is visible).

use std::collections::{BTreeMap, HashMap, HashSet};

use delu_graph::{AreaView, Card, CardWord, Cards, EdgeId, EdgeType, GraphData, NoteKey, Point};

use super::note_cards::Group;

/// The eight line types, in key order 1 to 8 (spec 6.8): first the three homes, which are
/// the Connections list's chips and between them hold every line once; then the kinds, which
/// say what a line is within its home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Filter {
    Links,
    Similar,
    Pulls,
    Backs,
    Expands,
    SameQuestion,
    Cites,
    Tags,
}

impl Filter {
    pub(crate) const ALL: [Filter; 8] = [
        Self::Links,
        Self::Similar,
        Self::Pulls,
        Self::Backs,
        Self::Expands,
        Self::SameQuestion,
        Self::Cites,
        Self::Tags,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Links => "Links",
            Self::Similar => "Similar topic",
            Self::SameQuestion => "Same question",
            Self::Cites => "Cites",
            Self::Tags => "Tags",
            Self::Backs => "Agrees",
            Self::Expands => "Expands on",
            Self::Pulls => "Disagrees",
        }
    }

    /// The word on a filter chip and in the hidden-types lines: the word of the list's chips.
    /// Cards, lines and the table keep [Self::label].
    pub(crate) fn chip(self) -> &'static str {
        match self {
            Self::Similar => "Similar",
            Self::Pulls => "Tensions",
            _ => self.label(),
        }
    }

    pub(crate) fn of(ty: EdgeType) -> Self {
        match ty {
            EdgeType::SimilarTo => Self::Similar,
            EdgeType::SameQuestion => Self::SameQuestion,
            EdgeType::Cites => Self::Cites,
            EdgeType::Tagged => Self::Tags,
            EdgeType::Supports => Self::Backs,
            EdgeType::ExpandsOn => Self::Expands,
            EdgeType::PullsAgainst => Self::Pulls,
            _ => Self::Links,
        }
    }

    pub(crate) fn bit(self) -> u16 {
        1 << (self as u16)
    }

    /// Whether this is a home rather than a kind within one.
    pub(crate) fn is_home(self) -> bool {
        self.bit() & KINDS == 0
    }
}

/// The line type of a card's word.
pub(crate) fn word_filter(word: CardWord) -> Filter {
    match word {
        CardWord::SimilarTopic => Filter::Similar,
        CardWord::Agrees => Filter::Backs,
        CardWord::Disagrees => Filter::Pulls,
        CardWord::ExpandsOn => Filter::Expands,
        CardWord::SameQuestion => Filter::SameQuestion,
        _ => Filter::Links,
    }
}

/// The line types of a card's pair: its one home, and the kinds it is within it.
/// Disagreeing is both the home and the kind, and a line that cites is a citation wherever
/// it lives.
pub(crate) fn card_bits(card: &Card) -> u16 {
    let cites = if card.line().iter().any(|r| r.0 == EdgeType::Cites) {
        Filter::Cites.bit()
    } else {
        0
    };
    let home = match Group::of(card) {
        Group::Tensions => return Filter::Pulls.bit() | cites,
        Group::Similar => Filter::Similar,
        Group::Links => Filter::Links,
    };
    let kind = match word_filter(card.word()) {
        f if f.is_home() => 0,
        f => f.bit(),
    };
    home.bit() | kind | cites
}

/// Whether what is of these types shows under `mask`: its home and every kind it is are on.
pub(crate) fn line_shown(bits: u16, mask: u16) -> bool {
    bits & !mask == 0
}

/// The cards of a graph built by hand, for tests that build a scene from one.
#[cfg(test)]
pub(crate) fn cards_of(data: &GraphData) -> Cards {
    Cards::new(data, &Default::default(), &[], delu_graph::Seen::all())
}

/// Every chip on.
pub(crate) const ALL_ON: u16 = 0xff;

/// The chips that are kinds within a home.
pub(crate) const KINDS: u16 = 0b1111_1000;

/// What the shared set of shown line types hides, in the words of the chips; `None` while
/// nothing is hidden. Whichever list is shorter is named: what is gone, or what is left.
/// While every kind is on, only the three homes are counted.
pub(crate) fn hidden_words(mask: u16) -> Option<String> {
    let kinds_on = mask & KINDS == KINDS;
    let (shown, hidden): (Vec<Filter>, Vec<Filter>) = Filter::ALL
        .into_iter()
        .filter(|f| f.is_home() || !kinds_on)
        .partition(|f| mask & f.bit() != 0);
    let named = |types: &[Filter]| {
        let words: Vec<&str> = types.iter().map(|f| f.chip()).collect();
        match words.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => words.concat(),
        }
    };
    if hidden.is_empty() {
        None
    } else if shown.is_empty() {
        Some("Everything hidden".to_owned())
    } else if hidden.len() <= shown.len() {
        Some(format!("{} hidden", named(&hidden)))
    } else {
        Some(format!("Only {} shown", named(&shown)))
    }
}
/// The Tensions home alone.
pub(crate) const ONLY_TENSIONS: u16 = KINDS | 1 << (Filter::Pulls as u16);

/// Strongest line first (spec 6.1): tension, backs up, expands on, same question, cites, links, similar, tags.
pub(crate) fn rank(ty: EdgeType) -> u8 {
    match ty {
        EdgeType::PullsAgainst => 0,
        EdgeType::Supports => 1,
        EdgeType::ExpandsOn => 2,
        EdgeType::SameQuestion => 3,
        EdgeType::Cites => 4,
        EdgeType::LinksTo | EdgeType::Embeds | EdgeType::RelatesTo => 5,
        EdgeType::SimilarTo => 6,
        _ => 7,
    }
}

/// A note.
#[derive(Debug, Clone)]
pub(crate) struct SNode {
    pub(crate) key: NoteKey,
    pub(crate) title: String,
    pub(crate) p: [f32; 2],
    pub(crate) deg: u16,
    pub(crate) area: Option<u32>,
    pub(crate) loose: bool,
    /// The local day it was last edited (days since the epoch), when the library knows.
    pub(crate) edited: Option<u32>,
    /// The note's ideas in reading order (slice 6; empty when the note has none).
    pub(crate) ideas: Vec<SIdea>,
}

/// One idea inside a note, as the scene holds it (graph-idea-nodes slice 6): its range
/// and whether anything links to it. The label is derived from the note text when drawn.
#[derive(Debug, Clone)]
pub(crate) struct SIdea {
    pub(crate) id: delu_graph::IdeaId,
    pub(crate) bytes: std::ops::Range<u32>,
    pub(crate) heading_block: u32,
    pub(crate) list_item: bool,
    /// No visible edge touches this idea.
    pub(crate) loose: bool,
}

/// One idea-to-idea line: scene note indexes and idea indexes within each note.
#[derive(Debug, Clone)]
pub(crate) struct SIdeaEdge {
    pub(crate) a_note: u32,
    pub(crate) a_ix: usize,
    pub(crate) b_note: u32,
    pub(crate) b_ix: usize,
    pub(crate) ty: delu_graph::EdgeType,
}

/// One line: a pair's card, as the canvas draws it.
#[derive(Debug, Clone)]
pub(crate) struct SEdge {
    pub(crate) a: u32,
    pub(crate) b: u32,
    /// The edges the card's line is drawn from ([`delu_graph::Card::line`]), strongest style first.
    pub(crate) rels: Vec<(EdgeType, EdgeId)>,
    pub(crate) mask: u16,
}

/// An area of notes.
#[derive(Debug, Clone)]
pub(crate) struct SArea {
    pub(crate) id: u32,
    pub(crate) label: String,
    pub(crate) keywords: Vec<String>,
    pub(crate) size: usize,
    pub(crate) c: [f32; 2],
    /// World radius of its notes.
    pub(crate) r: f32,
}

/// The camera: the world point at the centre of the canvas and pixels per world unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Camera {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) zoom: f32,
}

impl Camera {
    pub(crate) const MIN: f32 = 0.02;
    pub(crate) const MAX: f32 = 40.;

    pub(crate) fn to_screen(self, p: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        [
            (p[0] - self.x) * self.zoom + size[0] / 2.,
            (p[1] - self.y) * self.zoom + size[1] / 2.,
        ]
    }

    pub(crate) fn to_world(self, s: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        [
            (s[0] - size[0] / 2.) / self.zoom + self.x,
            (s[1] - size[1] / 2.) / self.zoom + self.y,
        ]
    }

    /// The camera as it is kept in the history: the centre as a share of the layout's size from the
    /// middle of its bounds, and the zoom times that size. The same when the layout is the same, and
    /// the same view of it when a new layout came out larger or smaller.
    pub(crate) fn to_rel(self, bounds: [f32; 4]) -> [f32; 3] {
        let (c, s) = Self::span(bounds);
        [(self.x - c[0]) / s, (self.y - c[1]) / s, self.zoom * s]
    }

    /// The camera of `to_rel`'s reading on the layout with these `bounds`.
    pub(crate) fn from_rel(rel: [f32; 3], bounds: [f32; 4]) -> Self {
        let (c, s) = Self::span(bounds);
        Self {
            x: c[0] + rel[0] * s,
            y: c[1] + rel[1] * s,
            zoom: (rel[2] / s).clamp(Self::MIN, Self::MAX),
        }
    }

    fn span(b: [f32; 4]) -> ([f32; 2], f32) {
        (
            [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.],
            (b[2] - b[0]).max(b[3] - b[1]).max(1.),
        )
    }

    /// The zoom factor of a wheel or two-finger scroll of `dy` pixels (GPUI's sign: positive is a scroll up, which
    /// follows the system's natural-scrolling setting). Scrolling up zooms in, as in Maps and Figma. `fine` (Ctrl,
    /// Cmd, or a browser's pinch, which arrives as Ctrl and wheel) is the faster zoom.
    ///
    /// A mouse notch is `WHEEL_NOTCH` px (a browser's 100, a line scroll counted the same) and zooms by about 1.1, so six
    /// notches take 100 % to about 177 %. A trackpad's small pixel deltas scale by the same exponent, so they zoom
    /// smoothly and in step with how far the fingers move (Figma, Maps). One event never moves more than 3 notches.
    pub(crate) fn wheel_factor(dy: f32, fine: bool) -> f32 {
        if !dy.is_finite() {
            return 1.;
        }
        let dy = dy.clamp(-3. * Self::WHEEL_NOTCH, 3. * Self::WHEEL_NOTCH);
        (dy * if fine { 0.01 } else { 0.00095 }).exp()
    }

    /// One notch of a mouse wheel, in pixels.
    pub(crate) const WHEEL_NOTCH: f32 = 100.;

    /// The zoom factor of a trackpad pinch step (`delta` as AppKit reports it: 0.1 is ten percent more).
    pub(crate) fn pinch_factor(delta: f32) -> f32 {
        if !delta.is_finite() {
            return 1.;
        }
        (1. + delta).clamp(0.2, 5.)
    }

    /// Zooms by f about the screen point at, which stays where it is.
    pub(crate) fn zoom_at(self, f: f32, at: [f32; 2], size: [f32; 2]) -> Self {
        if !f.is_finite() || f <= 0. {
            return self;
        }
        let z = (self.zoom * f).clamp(Self::MIN, Self::MAX);
        let w = self.to_world(at, size);
        Self {
            x: w[0] - (at[0] - size[0] / 2.) / z,
            y: w[1] - (at[1] - size[1] / 2.) / z,
            zoom: z,
        }
    }
}

/// The Graph's depth planes (G5): while the camera moves, the edge plane and the label plane slide a few pixels
/// against the note plane, so a pan or a zoom reads with a little depth. At rest both are zero and the frame is
/// the same picture as before. Cost: one offset per line group and per label, only on the moving frames.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Depth {
    /// The screen point a zoom grows from.
    pub(crate) anchor: [f32; 2],
    /// How much more the camera will zoom (`to.zoom / now.zoom - 1`): 0 when the move is a pan.
    pub(crate) zoom: f32,
    /// The node plane's screen shift over this step (a pan), px.
    pub(crate) pan: [f32; 2],
}

impl Depth {
    /// Nothing moves: every plane is at its true place.
    pub(crate) fn is_zero(self) -> bool {
        self.zoom == 0. && self.pan == [0., 0.]
    }

    /// The screen offset of `plane` (0.92 edges, 1 notes, 1.06 labels) at screen point `p`, capped at
    /// [`crate::design::motion::GRAPH_PARALLAX`].
    pub(crate) fn offset(self, plane: f32, p: [f32; 2]) -> [f32; 2] {
        let k = plane - 1.;
        let max = crate::design::motion::GRAPH_PARALLAX;
        [
            (self.pan[0] * k + (p[0] - self.anchor[0]) * self.zoom * k).clamp(-max, max),
            (self.pan[1] * k + (p[1] - self.anchor[1]) * self.zoom * k).clamp(-max, max),
        ]
    }
}

/// The scene of one build of the graph.
#[derive(Debug, Default)]
pub(crate) struct Scene {
    /// A number no two scenes share: the scope's cache and the canvas's frame keys name a scene
    /// by it, never by its address (an `Rc` freed and reallocated would pass for the old one).
    pub(crate) id: u64,
    pub(crate) nodes: Vec<SNode>,
    pub(crate) edges: Vec<SEdge>,
    /// Idea-to-idea lines (slice 6), drawn only while an end's note is expanded.
    pub(crate) idea_edges: Vec<SIdeaEdge>,
    /// (note, idea index) pairs with a drawn idea edge, computed once at build
    /// (slice 6 review S6-3: the ring pass must not rebuild this per frame).
    pub(crate) idea_touched: std::collections::HashSet<(u32, usize)>,
    /// The last highlighted path's idea set, cached by path identity (S6-3).
    pub(crate) path_idea_cache:
        std::cell::RefCell<Option<(Vec<u32>, Vec<u32>, std::collections::HashSet<(u32, usize)>)>>,
    pub(crate) areas: Vec<SArea>,
    pub(crate) by_path: HashMap<String, u32>,
    pub(crate) adj: Vec<Vec<u32>>,
    pub(crate) bounds: [f32; 4],
    /// Lines per filter chip, counted once in the build pass (round 5: the chips read these
    /// instead of rescanning every line per render).
    pub(crate) filter_counts: [usize; 8],
    pub(crate) loose: Vec<u32>,
    /// The notes of each tag (the tag without `#`), for the scope's "A tag": one pass
    /// over the visible tag edges per build, not per frame.
    pub(crate) tag_notes: BTreeMap<String, Vec<u32>>,
    /// Where each note was before this layout landed, while it settles into place (design/motion.md,
    /// "Graph"). None at rest, and always None at the Reduced level.
    pub(crate) settle: Option<Settle>,
}

/// A layout settling: every note's old place and when the move began.
#[derive(Debug)]
pub(crate) struct Settle {
    from: Vec<[f32; 2]>,
    at: web_time::Instant,
}

/// Notes that moved less than this (world units) stay put: nothing to animate.
const SETTLE_MIN: f32 = 1.;

impl Scene {
    /// How far through the settle it is, 0 to 1, or None when there is none (or it is over).
    fn settle_t(&self) -> Option<f32> {
        let s = self.settle.as_ref()?;
        let t = crate::design::motion::since(s.at).as_secs_f32()
            / crate::design::motion::settle_len().as_secs_f32();
        (t < 1.).then_some(t)
    }

    /// How far through the settle it is, as bits, for a frame cache key (0 at rest).
    pub(crate) fn settle_bits(&self) -> u32 {
        self.settle_t().map_or(0, f32::to_bits)
    }

    /// Still moving: the canvas asks for another frame.
    pub(crate) fn settling(&self) -> bool {
        self.settle_t().is_some()
    }

    /// Where note `i` is drawn now: its place, or on the way there from where it was, on the settle
    /// spring (ζ 0.60, 9.5 % overshoot: it passes its place and comes back to rest).
    pub(crate) fn pos(&self, i: usize) -> [f32; 2] {
        let p = self.nodes[i].p;
        match (self.settle_t(), self.settle.as_ref()) {
            (Some(t), Some(s)) => {
                let (from, e) = (
                    s.from.get(i).copied().unwrap_or(p),
                    1. - crate::design::motion::spring_settle(t),
                );
                [p[0] + (from[0] - p[0]) * e, p[1] + (from[1] - p[1]) * e]
            }
            _ => p,
        }
    }

    /// This scene replaces `prev` after a layout: its notes start where `prev` had them (or at the
    /// origin, for a first layout) and spring into place over `NODE_SETTLE`, under the `SETTLE` cap.
    /// Nothing if nothing moved, if the library is new to the Graph, or when motion is not Playful.
    pub(crate) fn settle_from(mut self, prev: Option<&Scene>) -> Self {
        let Some(prev) = prev else { return self };
        if !crate::design::motion::playful() || prev.nodes.is_empty() {
            return self;
        }
        let old: HashMap<&NoteKey, [f32; 2]> = prev.nodes.iter().map(|n| (&n.key, n.p)).collect();
        let from: Vec<[f32; 2]> = self
            .nodes
            .iter()
            .map(|n| old.get(&n.key).copied().unwrap_or(n.p))
            .collect();
        let moved =
            self.nodes.iter().zip(&from).any(|(n, f)| {
                (n.p[0] - f[0]).abs() > SETTLE_MIN || (n.p[1] - f[1]).abs() > SETTLE_MIN
            });
        if moved {
            self.settle = Some(Settle {
                from,
                at: crate::clock::now(),
            });
        }
        self
    }
}

impl Scene {
    /// Gives the notes the names `name` has for them, and the areas named after one of them its name.
    pub(crate) fn name_notes(
        &mut self,
        areas: &[AreaView],
        name: impl Fn(&NoteKey) -> Option<String>,
    ) {
        for av in areas {
            let hub = self.by_path.get(av.hub.as_str());
            if hub.is_some_and(|ix| self.nodes[*ix as usize].title == av.label)
                && let Some(name) = name(&av.hub)
                && let Some(area) = self.areas.iter_mut().find(|a| a.id == av.id.0)
            {
                area.label = name;
            }
        }
        for n in &mut self.nodes {
            if let Some(name) = name(&n.key) {
                n.title = name;
            }
        }
    }

    /// Builds the scene from the graph data, the layout and the areas. Notes with no position yet sit at the origin.
    pub(crate) fn build(
        data: &GraphData,
        cards: &Cards,
        positions: &[(NoteKey, Point)],
        areas: &[AreaView],
        area_of: impl Fn(&NoteKey) -> Option<u32>,
        modified_day: &HashMap<NoteKey, u32>,
    ) -> Self {
        let pos: HashMap<&NoteKey, Point> = positions.iter().map(|(k, p)| (k, *p)).collect();
        let mut s = Self::default();
        s.id = next_scene_id();
        let mut node_ix: HashMap<usize, u32> = HashMap::new();
        for (id, n) in data.note_nodes() {
            let ix = s.nodes.len() as u32;
            node_ix.insert(id.index(), ix);
            s.by_path.insert(n.key.as_str().to_owned(), ix);
            s.nodes.push(SNode {
                key: n.key.clone(),
                title: n.title.clone(),
                p: pos.get(&n.key).copied().unwrap_or([0., 0.]),
                deg: 0,
                area: area_of(&n.key),
                loose: true,
                edited: modified_day.get(&n.key).copied(),
                ideas: Vec::new(),
            });
        }
        // A line is a card: one per pair, the word, the chips and the counts as the list has
        // them (spec 5.5).
        for card in cards.all() {
            let (Some(&a), Some(&b)) = (
                s.by_path.get(card.open().as_str()),
                s.by_path.get(card.other().as_str()),
            ) else {
                continue;
            };
            let mut rels = card.line().to_vec();
            if rels.is_empty() {
                continue;
            }
            rels.sort_by_key(|r| rank(r.0));
            let mask = card_bits(card);
            for f in Filter::ALL {
                s.filter_counts[f as usize] += usize::from(mask & f.bit() != 0);
            }
            s.edges.push(SEdge {
                a: a.min(b),
                b: a.max(b),
                rels,
                mask,
            });
        }
        // Tags as scope sets: a visible tag edge names a tag node and
        // a note; the relation filter mask does not narrow the scope.
        for e in data.edges() {
            if e.ty != EdgeType::Tagged || !e.status.is_visible() {
                continue;
            }
            let (note, tag) = match (node_ix.get(&e.from.index()), node_ix.get(&e.to.index())) {
                (Some(_), None) => (e.from, e.to),
                (None, Some(_)) => (e.to, e.from),
                _ => continue,
            };
            let Some(&ix) = node_ix.get(&note.index()) else {
                continue;
            };
            let Some(delu_graph::NodeData::Tag(tag)) = data.node(tag).map(|n| &n.data) else {
                continue;
            };
            // Pushed whole and deduped after the sort below: a `contains` check per
            // edge is quadratic in the notes of a popular tag.
            s.tag_notes.entry(tag.clone()).or_default().push(ix);
        }
        for notes in s.tag_notes.values_mut() {
            notes.sort_unstable();
            notes.dedup();
        }
        s.adj = vec![Vec::new(); s.nodes.len()];
        for (i, e) in s.edges.iter().enumerate() {
            s.adj[e.a as usize].push(i as u32);
            s.adj[e.b as usize].push(i as u32);
        }
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.deg = s.adj[i].len().min(u16::MAX as usize) as u16;
            n.loose = n.deg == 0;
        }
        s.loose = (0..s.nodes.len() as u32)
            .filter(|i| s.nodes[*i as usize].loose)
            .collect();
        // Ideas per note (slice 6): reading order from the graph; an idea is loose when
        // no visible edge touches it.
        let mut touched: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for e in data.edges() {
            if e.status.is_visible() {
                touched.insert(e.from.index());
                touched.insert(e.to.index());
            }
        }
        let mut idea_at: HashMap<delu_graph::IdeaId, (u32, usize)> = HashMap::new();
        for (ix, n) in s.nodes.iter_mut().enumerate() {
            let note_node = data.note_id(&n.key);
            if let Some(note_node) = note_node {
                for (nid, idea) in data.ideas_of(note_node) {
                    let at = n.ideas.len();
                    idea_at.insert(idea.id.clone(), (ix as u32, at));
                    n.ideas.push(SIdea {
                        id: idea.id.clone(),
                        bytes: idea.bytes.clone(),
                        heading_block: idea.heading_block,
                        list_item: idea.list_item,
                        loose: !touched.contains(&nid.index()),
                    });
                }
            }
        }
        for e in data.edges() {
            if !e.status.is_visible() {
                continue;
            }
            let (Some(ia), Some(ib)) = (data.idea(e.from), data.idea(e.to)) else {
                continue;
            };
            let (Some(&(a_note, a_ix)), Some(&(b_note, b_ix))) =
                (idea_at.get(&ia.id), idea_at.get(&ib.id))
            else {
                continue;
            };
            s.idea_edges.push(SIdeaEdge {
                a_note,
                a_ix,
                b_note,
                b_ix,
                ty: e.ty,
            });
        }
        let mut sums: HashMap<u32, ([f32; 2], usize)> = HashMap::new();
        s.idea_touched = s
            .idea_edges
            .iter()
            .flat_map(|e| [(e.a_note, e.a_ix), (e.b_note, e.b_ix)])
            .collect();
        for n in &s.nodes {
            if let Some(a) = n.area {
                let e = sums.entry(a).or_insert(([0., 0.], 0));
                e.0[0] += n.p[0];
                e.0[1] += n.p[1];
                e.1 += 1;
            }
        }
        for av in areas {
            if let Some((sum, cnt)) = sums.get(&av.id.0) {
                let c = [sum[0] / *cnt as f32, sum[1] / *cnt as f32];
                let r = s
                    .nodes
                    .iter()
                    .filter(|n| n.area == Some(av.id.0))
                    .map(|n| ((n.p[0] - c[0]).powi(2) + (n.p[1] - c[1]).powi(2)).sqrt())
                    .fold(10., f32::max);
                s.areas.push(SArea {
                    id: av.id.0,
                    label: av.label.clone(),
                    keywords: av.keywords.clone(),
                    size: av.size,
                    c,
                    r,
                });
            }
        }
        // loose notes are listed, never drawn (DESIGN.md "Loose notes"): fit frames the connected ones
        s.bounds = s.nodes.iter().filter(|n| !n.loose).fold(
            [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            |b, n| {
                [
                    b[0].min(n.p[0]),
                    b[1].min(n.p[1]),
                    b[2].max(n.p[0]),
                    b[3].max(n.p[1]),
                ]
            },
        );
        if s.nodes.len() == s.loose.len() {
            s.bounds = [0.; 4];
        }
        s
    }

    /// Lines that pass the relation chips `mask`: the ones that are drawn.
    pub(crate) fn lines_visible(&self, mask: u16) -> usize {
        self.edges
            .iter()
            .filter(|e| line_shown(e.mask, mask))
            .count()
    }

    /// Notes that connect to something: the ones the canvas draws.
    pub(crate) fn connected(&self) -> usize {
        self.nodes.len() - self.loose.len()
    }

    /// The camera that shows every connected note with a margin.
    pub(crate) fn fit(&self, size: [f32; 2], margin: f32) -> Camera {
        let w = (self.bounds[2] - self.bounds[0]).max(1.);
        let h = (self.bounds[3] - self.bounds[1]).max(1.);
        let z = ((size[0] - 2. * margin).max(10.) / w)
            .min((size[1] - 2. * margin).max(10.) / h)
            // never past 100 %: a handful of notes is not blown up to fill the pane
            .clamp(Camera::MIN, 1.);
        Camera {
            x: (self.bounds[0] + self.bounds[2]) / 2.,
            y: (self.bounds[1] + self.bounds[3]) / 2.,
            zoom: z,
        }
    }

    /// [`Self::fit`] into a usable rect `[x0, y0, x1, y1]` of the canvas instead of the whole
    /// pane: the zoom fits the rect, and the bounds' centre lands on the rect's centre. The
    /// first-open card sits over the canvas' top-left (F03); while it shows, the fit keeps
    /// every note (and its label's start) clear of it.
    pub(crate) fn fit_in(&self, size: [f32; 2], usable: [f32; 4]) -> Camera {
        let w = (self.bounds[2] - self.bounds[0]).max(1.);
        let h = (self.bounds[3] - self.bounds[1]).max(1.);
        let uw = (usable[2] - usable[0]).max(10.);
        let uh = (usable[3] - usable[1]).max(10.);
        let z = (uw / w).min(uh / h).clamp(Camera::MIN, 1.);
        let cx = (usable[0] + usable[2]) / 2.;
        let cy = (usable[1] + usable[3]) / 2.;
        Camera {
            x: (self.bounds[0] + self.bounds[2]) / 2. - (cx - size[0] / 2.) / z,
            y: (self.bounds[1] + self.bounds[3]) / 2. - (cy - size[1] / 2.) / z,
            zoom: z,
        }
    }

    /// The camera that has the note `ix` in the middle of `usable`, at a zoom where the note nearest
    /// to it stands clear of it and every note has its name. Those further off may be out of sight.
    pub(crate) fn around(&self, ix: u32, size: [f32; 2], usable: [f32; 4]) -> Camera {
        let at = self.centre_on(ix, 1.);
        let near = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| *i != ix as usize && !n.loose)
            .map(|(_, n)| (n.p[0] - at.x).hypot(n.p[1] - at.y))
            .fold(f32::INFINITY, f32::min);
        let zoom = (APART / near.max(1.)).clamp(NOTE_ZOOM + STAGE_BAND, APART_MAX);
        self.centre_in(ix, zoom, size, usable)
    }

    /// The camera that has one note in the middle of `usable`.
    pub(crate) fn centre_in(&self, ix: u32, zoom: f32, size: [f32; 2], usable: [f32; 4]) -> Camera {
        let at = self.centre_on(ix, zoom);
        let aside = |i: usize| ((usable[i] + usable[i + 2] - size[i]) / 2.).round() / zoom;
        Camera {
            x: at.x - aside(0),
            y: at.y - aside(1),
            zoom,
        }
    }

    /// The camera that centres one note at a mid zoom.
    pub(crate) fn centre_on(&self, ix: u32, zoom: f32) -> Camera {
        let p = self.nodes.get(ix as usize).map_or([0., 0.], |n| n.p);
        Camera {
            x: p[0],
            y: p[1],
            zoom,
        }
    }

    /// Notes one or more steps from ix, up to depth, over the lines that pass mask.
    pub(crate) fn neighbourhood(&self, ix: u32, depth: u8, mask: u16) -> HashSet<u32> {
        let mut seen: HashSet<u32> = HashSet::from([ix]);
        let mut frontier = vec![ix];
        for _ in 0..depth.max(1) {
            let mut next = Vec::new();
            for n in frontier {
                for &e in self.adj.get(n as usize).map(Vec::as_slice).unwrap_or(&[]) {
                    let edge = &self.edges[e as usize];
                    if !line_shown(edge.mask, mask) {
                        continue;
                    }
                    let o = if edge.a == n { edge.b } else { edge.a };
                    if seen.insert(o) {
                        next.push(o);
                    }
                }
            }
            frontier = next;
        }
        seen
    }
}

/// How a note is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NodeStyle {
    Normal,
    Dim,
    Current,
    OnPath,
    /// An area's disc.
    Fold,
    /// An area's disc with no note in the scope: faded.
    FoldDim,
}

impl NodeStyle {
    /// An area's disc, whatever its state.
    pub(crate) fn is_fold(self) -> bool {
        matches!(self, NodeStyle::Fold | NodeStyle::FoldDim)
    }
}

/// How a line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeStyle {
    Link,
    LinkFocus,
    Similar,
    Question,
    Cites,
    Tag,
    Supports,
    Expands,
    Tension,
    Path,
    /// Between collapsed areas.
    Agg,
    Dim,
    /// "Show all": every line at 1 px rule.
    All,
}

/// What a line's glyph tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tile {
    Question,
    Quote,
    Hash,
    /// Agrees: the partner of [Self::NotEqual].
    Equal,
    NotEqual,
}

/// A line to draw, in screen pixels.
#[derive(Debug, Clone)]
pub(crate) struct DrawEdge {
    pub(crate) a: [f32; 2],
    pub(crate) b: [f32; 2],
    pub(crate) style: EdgeStyle,
    pub(crate) arrow: bool,
    pub(crate) tile: Option<Tile>,
    /// The pair count between areas; 1 for a line between two notes.
    pub(crate) count: u16,
    /// Index into the scene's edges (None for area links).
    pub(crate) src: Option<u32>,
    /// On the canvas (within 40 px of it). A line kept only in the margin (`Params::line_margin`) is not:
    /// it rides in the cached line paths so a pan does not rebuild them, and gets no tile, arrow or hit.
    pub(crate) vis: bool,
    /// Where its tile stands.
    pub(crate) mark: [f32; 2],
}

impl Frame {
    /// A sign that would lie on the note picked goes: its line is too short to carry it.
    fn clear_picked(&mut self) {
        let picked = self.nodes.iter().find(|n| n.style == NodeStyle::Current);
        let Some((p, r)) = picked.map(|n| (n.p, n.r)) else {
            return;
        };
        for e in &mut self.edges {
            if (e.mark[0] - p[0]).hypot(e.mark[1] - p[1]) < r + 14. {
                e.tile = None;
            }
        }
    }

    /// Puts the name of the note picked where it reads as its name: at the right of its dot or at the
    /// left, or else right outside the ring of its ideas. `taken` has the `signs` of the lines
    /// first: with no side free of them, the ones under the name go.
    fn name_picked(
        &mut self,
        l: &mut DrawLabel,
        taken: &mut Vec<[f32; 4]>,
        signs: usize,
        size: [f32; 2],
    ) {
        let picked = self.nodes.iter().find(|n| Some(n.ix) == l.node);
        let Some((ix, p, r)) = picked.map(|n| (n.ix, n.p, n.r)) else {
            return;
        };
        let at = label_rect(l);
        let wide = at[2] - at[0];
        let ring = self.ideas.iter().filter(|i| i.note == ix);
        let ring = ring.map(|i| (i.p[0] - p[0]).hypot(i.p[1] - p[1]) + i.r + 2.);
        let ring = ring.fold(r, f32::max);
        let sides = [r, ring].map(|r| [p[0] + r + 5., p[0] - r - 5. - wide]);
        let rect = |x: f32| [x, at[1], x + wide, at[3]];
        let free = |x: f32, taken: &[[f32; 4]]| {
            x >= 0. && x + wide <= size[0] && !taken.iter().any(|t| rects_meet(rect(x), *t, 3.))
        };
        let mut sides = sides.into_iter().flatten();
        let side = sides
            .clone()
            .find(|x| free(*x, taken))
            .or_else(|| sides.find(|x| free(*x, &taken[signs..])));
        let Some(x) = side else { return };
        l.p[0] = x;
        let under = |t: [f32; 4]| rects_meet(rect(x), t, 3.);
        for e in self.edges.iter_mut().filter(|e| under(sign_rect(e.mark))) {
            e.tile = None;
        }
        let mut i = 0;
        taken.retain(|t| {
            i += 1;
            i > signs || !under(*t)
        });
    }
}

/// The box of a line's sign.
fn sign_rect([x, y]: [f32; 2]) -> [f32; 4] {
    [x - 12., y - 12., x + 12., y + 12.]
}

/// The middle of the stretch of line seen between two circles, for the line's tile: halfway between
/// their centres it would lie on the larger one and cover its number.
pub(crate) fn between(a: [f32; 2], ra: f32, b: [f32; 2], rb: f32) -> [f32; 2] {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    let t = if len > ra + rb {
        0.5 + (ra - rb) / (2. * len)
    } else {
        0.5
    };
    [a[0] + dx * t, a[1] + dy * t]
}

/// The radius of a closed area's disc.
fn disc_r(size: usize) -> f32 {
    (size as f32).sqrt() * 3.2 + 6.
}

/// A note to draw.
#[derive(Debug, Clone)]
pub(crate) struct DrawNode {
    pub(crate) ix: u32,
    pub(crate) p: [f32; 2],
    pub(crate) r: f32,
    pub(crate) style: NodeStyle,
}

/// How an idea disc is drawn (slice 6, mockup frame 3): paper with ink-3 stroke, pear
/// when selected, ink on a highlighted path, hollow when loose. No new hues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdeaStyle {
    Normal,
    Selected,
    OnPath,
    Loose,
}

/// An idea disc to draw: screen position and radius are the ring's, computed per frame.
#[derive(Debug, Clone)]
pub(crate) struct DrawIdea {
    /// Scene note index of the parent.
    pub(crate) note: u32,
    /// The idea's durable id (selection and hit-testing).
    pub(crate) id: delu_graph::IdeaId,
    pub(crate) p: [f32; 2],
    pub(crate) r: f32,
    pub(crate) style: IdeaStyle,
    pub(crate) alpha: f32,
}

/// What a label is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabelStyle {
    Note,
    NoteBold,
    NoteDim,
    Area,
    Keywords,
    Count,
    /// A close-zoom excerpt line under a note label (graph-zoom slice 1).
    Excerpt,
    /// An idea's label: the writer's own first words, serif (slice 6).
    Idea,
}

/// A label to draw: its anchor is the top centre for areas and keywords, the left middle for notes.
#[derive(Debug, Clone)]
pub(crate) struct DrawLabel {
    pub(crate) text: String,
    pub(crate) p: [f32; 2],
    pub(crate) style: LabelStyle,
    /// The note picked, or one the user scoped the Graph to: when labels collide, this one moves to
    /// another side of its note before it is dropped.
    pub(crate) scoped: bool,
    /// How far its stage has arrived (0 to 1): a semantic-zoom label fades in across its threshold.
    pub(crate) alpha: f32,
    /// The scene node this label names (note and excerpt labels), else None.
    pub(crate) node: Option<u32>,
    /// For a note label: the node whose excerpt hangs under it, when one was placed.
    pub(crate) excerpt: Option<u32>,
    /// How far the excerpt under this label has arrived (stage band times late fade).
    pub(crate) excerpt_alpha: f32,
}

/// The zoom-into-a-note card (graph-zoom slice 3, mockup
/// `design/mockup-graph-zoom.html`): past [`PAGE_ZOOM`] the target note's own dot
/// opens into the card that carries its first screen. Every field here is a
/// function of the zoom alone: the hand drives it, nothing plays by itself.
#[derive(Debug, Clone)]
pub(crate) struct DrawCard {
    /// The scene node the card belongs to.
    pub(crate) node: u32,
    /// The card's rect in canvas coordinates, `[x1, y1, x2, y2]`.
    pub(crate) rect: [f32; 4],
    /// Display scale against the page at [`LAND_ZOOM`] (zoom / LAND_ZOOM).
    #[expect(
        dead_code,
        reason = "slice 4 landing reads the display scale (the scale-1 and 85% triggers)"
    )]
    pub(crate) scale: f32,
    /// Where the full-size text's top-left sits, in canvas coordinates.
    pub(crate) text_origin: [f32; 2],
    /// The scale the full-size text is drawn at (at most [`DrawCard::scale`]
    /// while the dot is still opening).
    pub(crate) text_scale: f32,
    /// How far the dot has opened into the card (0 at [`PAGE_ZOOM`], 1 at
    /// [`MORPH_ZOOM`]).
    pub(crate) morph: f32,
    /// Corner radius in canvas px: the dot's own radius, rounding to 10.
    pub(crate) radius: f32,
    /// Fill mix from the dot's ink to `--raised` (0 to 1 over the morph's first third).
    pub(crate) fill_mix: f32,
    /// The idea this card landed on, when the zoom focus was inside an expanded
    /// note's ring (slice 7): its durable id and byte range in the note.
    pub(crate) idea: Option<(delu_graph::IdeaId, std::ops::Range<u32>)>,
    /// Opacity of the card-fill veil painted over the text: 1 until morph 0.35,
    /// 0 from 0.65 (the mockup's text fade; the glyphs stay at full alpha under it).
    pub(crate) text_fade: f32,
}

/// What the card stage reads from the canvas (graph-zoom slice 3).
pub(crate) struct CardParams {
    /// The canvas's sticky target by scene index, resolved each frame (the
    /// card stays with its note until the zoom falls under [`PAGE_ZOOM`]);
    /// `None` picks the drawn note nearest `focus`.
    pub(crate) target: Option<u32>,
    /// The zoom focus in canvas coordinates (the last wheel or pinch point,
    /// the canvas centre until the first zoom).
    pub(crate) focus: [f32; 2],
    /// Canvas-local y of the editor pane's top (slice 4): the page rect the
    /// card grows to starts there, under the Graph's chips row on desktop.
    pub(crate) page_dy: f32,
    /// The canvas's latched idea target (slice 7, review S7-2): once a card
    /// stage picks an idea, it stays the target until the zoom falls under
    /// PAGE_ZOOM, exactly like the note target above.
    pub(crate) idea: Option<delu_graph::IdeaId>,
}

/// What is drawn this frame.
#[derive(Debug, Default)]
pub(crate) struct Frame {
    /// While a note is hovered: how far the others have faded (0 to 1) and the notes that do not fade.
    pub(crate) dim_t: f32,
    pub(crate) dim_keep: HashSet<u32>,
    /// Indexes into `edges`, ascending, of the lines that fade while a note is hovered (neither end kept).
    pub(crate) faded: Vec<usize>,
    pub(crate) edges: Vec<DrawEdge>,
    pub(crate) nodes: Vec<DrawNode>,
    /// Idea discs drawn this frame (slice 6), in expansion order.
    pub(crate) ideas: Vec<DrawIdea>,
    /// Idea-to-idea lines drawn this frame (screen points, like `edges`).
    pub(crate) idea_edges: Vec<DrawEdge>,
    pub(crate) labels: Vec<DrawLabel>,
    /// Open areas' rings: centre and radius.
    pub(crate) rings: Vec<([f32; 2], f32)>,
    /// True when the hairball guard cut the lines down to area links and the focused note's.
    pub(crate) guard: bool,
    pub(crate) lines: usize,
    pub(crate) hidden_types: usize,
    /// Nodes whose excerpt box passed the declutter this frame, in priority order (at
    /// most [`MAX_EXCERPTS`]): the canvas reads the ones it does not hold yet.
    pub(crate) excerpt_wants: Vec<u32>,
    /// The zoom card this frame, when the zoom is past [`PAGE_ZOOM`] (slice 3).
    pub(crate) card: Option<DrawCard>,
}

/// A path to highlight: notes in order and the edge indexes between them.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct PathMark {
    pub(crate) nodes: Vec<u32>,
    pub(crate) edges: Vec<u32>,
}

/// What the idea-ring pass reads (slice 6): the selected idea, the density caps for
/// this surface (global Graph, local graph, phone — plan 6.3), and note texts for
/// labels (read on this device only, for expanded notes only).
pub(crate) struct IdeaParams<'a> {
    pub(crate) text_of: &'a dyn Fn(&delu_graph::NoteKey) -> Option<String>,
    pub(crate) selected: Option<delu_graph::IdeaId>,
    pub(crate) max_expanded: usize,
    pub(crate) max_discs: usize,
    pub(crate) max_labels: usize,
    pub(crate) max_edges: usize,
}
/// What the frame depends on besides the scene and camera.
pub(crate) struct Params<'a> {
    /// Extra pixels round the canvas inside which lines are still collected (see [DrawEdge::vis]).
    pub(crate) line_margin: f32,
    pub(crate) cam: Camera,
    pub(crate) size: [f32; 2],
    pub(crate) mask: u16,
    pub(crate) selected: Option<u32>,
    pub(crate) focus: Option<&'a HashSet<u32>>,
    /// The notes the scope button keeps in full ink; the rest dim, whether or not a note is selected.
    pub(crate) scope: Option<&'a HashSet<u32>>,
    pub(crate) path: Option<&'a PathMark>,
    pub(crate) show_all: bool,
    #[expect(
        dead_code,
        reason = "canvas input state: kept for the touch paint rules"
    )]
    pub(crate) touch: bool,
    /// A note the pointer is on: its neighbours stay at full ink, the rest fade by this share (0 to 1).
    pub(crate) hover: Option<(&'a HashSet<u32>, f32)>,
    /// The depth planes while the camera moves (G5); zero at rest.
    pub(crate) depth: Depth,
    /// The first-open card's rect in canvas points, while it stands (F03): labels (counts
    /// included) move aside or drop rather than draw under it.
    pub(crate) card: Option<[f32; 4]>,
    /// Close-zoom excerpts (graph-zoom slice 1); `None` turns them off (the preference,
    /// the Table layout, tests that do not exercise them).
    pub(crate) excerpts: Option<ExcerptParams<'a>>,
    /// The zoom card (slice 3); `None` keeps the stage off (tests and benches
    /// that do not exercise it). The baseline picture never draws it.
    pub(crate) zoom_card: Option<CardParams>,
    /// Idea rings inside expanded notes (slice 6); `None` turns them off (the
    /// preference, the Table layout, tests that do not exercise them).
    pub(crate) ideas: Option<IdeaParams<'a>>,
}

/// A ready excerpt the canvas holds: its two wrapped lines and how far its late fade
/// has arrived (1 when it was ready before the zoom, or Motion is Off).
#[derive(Debug, Clone)]
pub(crate) struct ExcerptReady {
    pub(crate) lines: std::rc::Rc<[String; 2]>,
    pub(crate) fade: f32,
}

/// What the excerpt pass reads: the ready excerpts by scene node, the nodes known to
/// have none (skipped, so the next candidate takes the slot), and the hovered node.
pub(crate) struct ExcerptParams<'a> {
    pub(crate) ready: &'a HashMap<u32, ExcerptReady>,
    pub(crate) unavailable: &'a HashSet<u32>,
    pub(crate) hover: Option<u32>,
}

const AREA_OPEN_PX: f32 = 160.;
const MAX_LABELS: usize = 80;
/// A drawn-line budget (spec 6.7).
const MAX_EDGES: usize = 3000;

/// G5 semantic zoom: the zoom (px per layout unit) at which hub notes are named, then every note. The mockup's own
/// threshold is 0.80 for labels, fully arrived at 0.96; hubs come one step earlier so the graph names itself before
/// the leaves arrive, the way area discs give way to the notes inside them.
pub(crate) const HUB_ZOOM: f32 = 0.42;
/// Show in graph leaves this much between the note it shows and the nearest one, on the screen: a dot,
/// a sign and some air. It comes no nearer than `APART_MAX` for it.
const APART: f32 = 46.;
const APART_MAX: f32 = 2.4;
/// Every visible note is named from here.
pub(crate) const NOTE_ZOOM: f32 = 0.80;
/// The zoom band over which a stage arrives (a label fades rather than pops). `NOTE_ZOOM + STAGE_BAND` is the
/// mockup's 0.96.
pub(crate) const STAGE_BAND: f32 = 0.16;
/// Close zoom (graph-zoom slice 1): twice [`NOTE_ZOOM`]. Past it, a placed note label
/// grows its first two lines underneath, fading in over [`STAGE_BAND`] like every stage.
pub(crate) const EXCERPT_ZOOM: f32 = 1.6;
/// At most this many excerpts on screen: bounds reads and keeps the Graph a map.
pub(crate) const MAX_EXCERPTS: usize = 12;
/// The excerpt box under a label: at most this wide (the wrap width) and tall, starting
/// this far below the label's box.
pub(crate) const EXCERPT_W: f32 = super::excerpts::EXCERPT_WIDTH;
pub(crate) const EXCERPT_H: f32 = 36.;
pub(crate) const EXCERPT_GAP: f32 = 4.;
/// Card zoom (graph-zoom slice 3, the approved mockup's own scale): past
/// [`PAGE_ZOOM`] the target note's dot opens into its card; from
/// [`MORPH_ZOOM`] on the card is the page at zoom / [`LAND_ZOOM`] of its size,
/// landing at [`LAND_ZOOM`] (slice 4).
pub(crate) const PAGE_ZOOM: f32 = 4.0;
/// The dot has finished opening: the card is the page at zoom / LAND_ZOOM.
pub(crate) const MORPH_ZOOM: f32 = 6.0;
/// The landing zoom (slice 4 takes the editor over here).
pub(crate) const LAND_ZOOM: f32 = 12.0;

/// How far the dot has opened into the card (0 at [`PAGE_ZOOM`], 1 at
/// [`MORPH_ZOOM`]), log-eased over the band the mockup uses.
pub(crate) fn morph_of(zoom: f32) -> f32 {
    ((zoom / PAGE_ZOOM).ln() / (MORPH_ZOOM / PAGE_ZOOM).ln()).clamp(0., 1.)
}

/// The target note's label (and so its excerpt) fades out as its dot opens:
/// untouched to morph .25, gone by .55 (the mockup's fade).
pub(crate) fn card_label_fade(morph: f32) -> f32 {
    1. - ((morph - 0.25) / 0.3).clamp(0., 1.)
}

/// The veil over the card text (the mockup's fade): full until morph 0.35,
/// gone at 0.65, smoothstep between.
pub(crate) fn card_text_fade(morph: f32) -> f32 {
    let t = ((morph - 0.35) / 0.3).clamp(0., 1.);
    1. - t * t * (3. - 2. * t)
}

/// The card text column inside the page rect: its width, its offset from the
/// page's left edge, and the full-size padding above the title. The desktop
/// editor's measure (620) with the mockup's 122 px gutter offset; a phone's
/// width less its padding.
pub(crate) fn card_metrics(w: f32) -> (f32, f32, f32) {
    let col_w = (w - 40.).clamp(240., 620.);
    let col_off = ((w - col_w) / 2.).clamp(20., 122.);
    let top_pad = if w >= 1000. { 56. } else { 32. };
    (col_w, col_off, top_pad)
}
/// A note with this many relations or more is a hub: its label arrives at [`HUB_ZOOM`] and it stays at full ink while
/// leaves thin to faint dots below [`NOTE_ZOOM`].
const HUB_DEG: u16 = 4;

/// How far through a stage `zoom` is (0 to 1), over [`STAGE_BAND`] from `at`.
fn stage(zoom: f32, at: f32) -> f32 {
    let t = ((zoom - at) / STAGE_BAND).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[cfg(test)]
thread_local! {
    /// The benchmarks measure the Graph before and after G5 in one binary: this draws the picture the old label,
    /// node and line rules drew (semantic stages off, all planes flat).
    static BASELINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: draw the pre-G5 frame, for the before/after frame-cost comparison. Thread-local; never in a release build.
#[cfg(test)]
pub(crate) fn baseline_frame(on: bool) {
    BASELINE.with(|b| b.set(on));
}

/// Whether the benchmarks asked for the pre-G5 picture.
fn baseline_frame_on() -> bool {
    #[cfg(test)]
    {
        BASELINE.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// A scene's identity for caches: every build gets its own.
fn next_scene_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn radius(deg: u16) -> f32 {
    3. + 6. * (f32::from(deg).sqrt() / 4.).min(1.)
}

fn edge_style(ty: EdgeType, focus: bool) -> EdgeStyle {
    match ty {
        EdgeType::PullsAgainst => EdgeStyle::Tension,
        EdgeType::Supports => EdgeStyle::Supports,
        EdgeType::ExpandsOn => EdgeStyle::Expands,
        EdgeType::SameQuestion => EdgeStyle::Question,
        EdgeType::Cites => EdgeStyle::Cites,
        EdgeType::SimilarTo => EdgeStyle::Similar,
        EdgeType::Tagged => EdgeStyle::Tag,
        _ if focus => EdgeStyle::LinkFocus,
        _ => EdgeStyle::Link,
    }
}

impl Filter {
    /// The line and the sign of this kind, between two notes one of which is in focus.
    pub(crate) fn look(self) -> (EdgeStyle, Option<Tile>) {
        let ty = match self {
            Self::Links => EdgeType::LinksTo,
            Self::Similar => EdgeType::SimilarTo,
            Self::Pulls => EdgeType::PullsAgainst,
            Self::Backs => EdgeType::Supports,
            Self::Expands => EdgeType::ExpandsOn,
            Self::SameQuestion => EdgeType::SameQuestion,
            Self::Cites => EdgeType::Cites,
            Self::Tags => EdgeType::Tagged,
        };
        (edge_style(ty, true), tile_of(ty))
    }
}

fn tile_of(ty: EdgeType) -> Option<Tile> {
    match ty {
        EdgeType::PullsAgainst => Some(Tile::NotEqual),
        EdgeType::Supports => Some(Tile::Equal),
        EdgeType::SameQuestion => Some(Tile::Question),
        EdgeType::Cites => Some(Tile::Quote),
        EdgeType::Tagged => Some(Tile::Hash),
        _ => None,
    }
}

/// A title cut to 28 characters with an ellipsis.
pub(crate) fn short(title: &str) -> String {
    if title.chars().count() <= 28 {
        title.to_owned()
    } else {
        let mut s: String = title.chars().take(27).collect();
        s.push('\u{2026}');
        s
    }
}

impl Scene {
    /// Which areas are collapsed at this zoom: a disc under 160 px wide, unless it holds the selected note.
    pub(crate) fn collapsed(&self, p: &Params<'_>) -> HashSet<u32> {
        let keep = p
            .selected
            .and_then(|s| self.nodes.get(s as usize))
            .and_then(|n| n.area);
        // a scope opens the areas that hold its notes, so they can be seen
        let reached: HashSet<u32> = p
            .scope
            .map(|s| {
                s.iter()
                    .filter_map(|&i| self.nodes.get(i as usize).and_then(|n| n.area))
                    .collect()
            })
            .unwrap_or_default();
        self.areas
            .iter()
            .filter(|a| {
                a.r * 2. * p.cam.zoom < AREA_OPEN_PX
                    && Some(a.id) != keep
                    && !reached.contains(&a.id)
            })
            .map(|a| a.id)
            .collect()
    }

    /// Works out what to draw. The scan itself is O(notes + edges) — every node and
    /// line is tested against the viewport before culling — while the work kept
    /// (draw lists, labels) is the visible part only. A spatial index would change
    /// the scan; until the 2k frame gate in `perf_tests` says it must, it stays a
    /// plain scan (the constant is small: a projection and a bounds test per item).
    pub(crate) fn frame(&self, p: &Params<'_>) -> Frame {
        let mut f = Frame::default();
        let [w, h] = p.size;
        let pad = 40.;
        let on = |x: f32, y: f32| x > -pad && y > -pad && x < w + pad && y < h + pad;
        let wide = pad + p.line_margin;
        let on_wide = |x: f32, y: f32| x > -wide && y > -wide && x < w + wide && y < h + wide;
        let collapsed = self.collapsed(p);
        let area_of = |n: &SNode| n.area.filter(|a| collapsed.contains(a));
        let area_c: HashMap<u32, &SArea> = self.areas.iter().map(|a| (a.id, a)).collect();
        let sc = |q: [f32; 2]| p.cam.to_screen(q, p.size);
        let focused = p.selected.is_some() && p.focus.is_some();
        let in_focus = |i: u32| p.focus.is_none_or(|s| s.contains(&i));
        let on_path = |i: u32| p.path.is_some_and(|m| m.nodes.contains(&i));
        f.hidden_types = Filter::ALL.iter().filter(|x| p.mask & x.bit() == 0).count();
        if let Some((keep, t)) = p.hover.filter(|(_, t)| *t > 0.) {
            f.dim_t = t;
            f.dim_keep = keep.clone();
        }

        // G5 semantic zoom: areas (already folded above), then hubs, then every note. A small graph is always at the
        // near stage: every note it has fits, so nothing thins.
        let small = self.connected() <= 24;
        let baseline = baseline_frame_on();
        let (hub_at, note_at) = if small || baseline {
            (1., 1.)
        } else {
            (stage(p.cam.zoom, HUB_ZOOM), stage(p.cam.zoom, NOTE_ZOOM))
        };
        // the leaves stay faint until their labels are half arrived, so the ink does not pop at the threshold
        let thin_stage = !baseline && !small && note_at < 0.5;
        let named_node = |i: u32| {
            p.selected == Some(i)
                || on_path(i)
                || (focused && in_focus(i))
                || p.scope.is_some_and(|s| s.contains(&i))
        };
        let hub_node = |i: u32| self.nodes[i as usize].deg >= HUB_DEG;
        let thin_node = |i: u32| thin_stage && !hub_node(i) && !named_node(i);

        // Notes in view, outside collapsed areas.
        let mut shown: Vec<u32> = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let i = i as u32;
            if n.loose || area_of(n).is_some() {
                continue;
            }
            let s = sc(self.pos(i as usize));
            if !on(s[0], s[1]) {
                continue;
            }
            let style = if p.selected == Some(i) {
                NodeStyle::Current
            } else if on_path(i) {
                NodeStyle::OnPath
            } else if let Some(scope) = p.scope {
                // The scope is the ink (QA 56 P3-2, owner's decision): its notes keep full
                // strength and the rest dim, even when the open note focuses the canvas.
                if scope.contains(&i) {
                    NodeStyle::Normal
                } else {
                    NodeStyle::Dim
                }
            } else if (focused || p.path.is_some()) && !in_focus(i) || thin_node(i) {
                NodeStyle::Dim
            } else {
                NodeStyle::Normal
            };
            let r = match style {
                NodeStyle::Current => 6.,
                NodeStyle::OnPath => 3.5,
                // A leaf at the hub stage is one of the faint small dots that fill in as you zoom (spec 6.10:
                // "2.5 px minimum when zoomed out")
                NodeStyle::Dim if thin_node(i) => 2.5,
                _ => radius(n.deg),
            };
            f.nodes.push(DrawNode {
                ix: i,
                p: s,
                r,
                style,
            });
            shown.push(i);
        }
        // Collapsed areas as discs.
        for a in self.areas.iter().filter(|a| collapsed.contains(&a.id)) {
            let s = sc(a.c);
            let r = disc_r(a.size);
            if !on(s[0], s[1]) {
                continue;
            }
            f.nodes.push(DrawNode {
                ix: u32::MAX - a.id,
                p: s,
                r,
                style: if p.scope.is_some() {
                    NodeStyle::FoldDim
                } else {
                    NodeStyle::Fold
                },
            });
            f.labels.push(DrawLabel {
                text: a.size.to_string(),
                p: s,
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            });
            f.labels.push(DrawLabel {
                text: a.label.clone(),
                p: [s[0], s[1] + r + 6.],
                style: LabelStyle::Area,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            });
            if !a.keywords.is_empty() {
                f.labels.push(DrawLabel {
                    text: a
                        .keywords
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" \u{b7} "),
                    p: [s[0], s[1] + r + 22.],
                    style: LabelStyle::Keywords,
                    scoped: false,
                    alpha: 1.,
                    node: None,
                    excerpt: None,
                    excerpt_alpha: 0.,
                });
            }
        }
        // Rings round open areas.
        for a in self.areas.iter().filter(|a| !collapsed.contains(&a.id)) {
            let s = sc(a.c);
            let r = a.r * p.cam.zoom + 6.;
            if s[0] + r > 0. && s[1] + r > 0. && s[0] - r < w && s[1] - r < h {
                f.rings.push((s, r));
                // An open area is named too, above its ring (QA 31: the two big rings carried no label).
                f.labels.push(DrawLabel {
                    text: a.label.clone(),
                    p: [s[0], s[1] - r - 12.],
                    style: LabelStyle::Area,
                    scoped: false,
                    alpha: 1.,
                    node: None,
                    excerpt: None,
                    excerpt_alpha: 0.,
                });
            }
        }

        // Lines.
        let mask = p.mask;
        type Agg = (u16, bool, [f32; 2], [f32; 2], [f32; 2]);
        let mut agg: HashMap<(u32, u32), Agg> = HashMap::new();
        let mut cands: Vec<(u32, [f32; 2], [f32; 2], EdgeType, bool)> = Vec::new();
        for (ei, e) in self.edges.iter().enumerate() {
            if !line_shown(e.mask, mask) {
                continue;
            }
            let (na, nb) = (&self.nodes[e.a as usize], &self.nodes[e.b as usize]);
            let (ca, cb) = (area_of(na), area_of(nb));
            let (pa, pb) = (
                ca.and_then(|a| area_c.get(&a))
                    .map_or_else(|| sc(self.pos(e.a as usize)), |a| sc(a.c)),
                cb.and_then(|a| area_c.get(&a))
                    .map_or_else(|| sc(self.pos(e.b as usize)), |a| sc(a.c)),
            );
            // G5: the line plane sits behind the notes while the camera zooms (a pan leaves the cached paths alone)
            let (pa, pb) = if p.depth.zoom == 0. {
                (pa, pb)
            } else {
                let at = |q: [f32; 2]| {
                    let o = p.depth.offset(crate::design::motion::GRAPH_PLANE_EDGE, q);
                    [q[0] + o[0], q[1] + o[1]]
                };
                (at(pa), at(pb))
            };
            let vis = on(pa[0], pa[1]) || on(pb[0], pb[1]) || seg_hits(pa, pb, w, h, 0.);
            if !vis
                && !(p.line_margin > 0.
                    && (on_wide(pa[0], pa[1])
                        || on_wide(pb[0], pb[1])
                        || seg_hits(pa, pb, w, h, p.line_margin)))
            {
                continue;
            }
            // The style of the line's strongest relation.
            let ty = e.rels[0].0;
            if ca.is_some() || cb.is_some() {
                if ca.is_some() && ca == cb {
                    continue;
                }
                let ka = ca.unwrap_or(e.a | 0x8000_0000);
                let kb = cb.unwrap_or(e.b | 0x8000_0000);
                let r = |area: Option<u32>, n: &SNode| {
                    area.and_then(|a| area_c.get(&a))
                        .map_or_else(|| radius(n.deg), |a| disc_r(a.size))
                };
                let en = agg.entry((ka.min(kb), ka.max(kb))).or_insert((
                    0,
                    false,
                    pa,
                    pb,
                    between(pa, r(ca, na), pb, r(cb, nb)),
                ));
                en.0 += 1;
                en.1 |= ty == EdgeType::PullsAgainst;
                continue;
            }
            cands.push((ei as u32, pa, pb, ty, vis));
        }
        let budget = (4 * shown.len().max(1)).min(MAX_EDGES);
        f.guard = !p.show_all && cands.iter().filter(|c| c.4).count() > budget;
        let touching = |ei: u32| {
            p.selected.is_some_and(|s| {
                let e = &self.edges[ei as usize];
                e.a == s || e.b == s
            })
        };
        for (ei, pa, pb, ty, vis) in cands {
            let is_path = p.path.is_some_and(|m| m.edges.contains(&ei));
            let near = touching(ei);
            if f.guard && !near && !is_path && ty != EdgeType::PullsAgainst {
                continue;
            }
            let in_f = p.focus.is_none()
                || near
                || p.focus.is_some_and(|s| {
                    let e = &self.edges[ei as usize];
                    s.contains(&e.a) && s.contains(&e.b)
                });
            let out_of_scope = p.scope.is_some_and(|s| {
                let e = &self.edges[ei as usize];
                !(s.contains(&e.a) && s.contains(&e.b))
            });
            let style = if is_path {
                EdgeStyle::Path
            } else if p.show_all && cands_over(f.guard, self.edges.len(), budget) {
                EdgeStyle::All
            } else if out_of_scope {
                EdgeStyle::Dim
            } else if p.scope.is_some() {
                // An in-scope line keeps its own style; the focus no longer dims it (QA 56 P3-2).
                edge_style(ty, near)
            } else if (focused || p.path.is_some()) && !in_f {
                EdgeStyle::Dim
            } else if ty == EdgeType::SimilarTo && !near && p.selected.is_none() {
                continue; // never drawn globally unless a note is focused
            } else {
                edge_style(ty, near)
            };
            // G5: below the note stage, a line to a leaf thins to a faint rule (the leaves are small dots there);
            // a hub's own lines and every tension keep their ink, so the shape of the graph still reads.
            let (ea, eb) = (self.edges[ei as usize].a, self.edges[ei as usize].b);
            let style = if !is_path
                && !p.show_all
                && style != EdgeStyle::Tension
                && (thin_node(ea) || thin_node(eb))
            {
                EdgeStyle::Dim
            } else {
                style
            };
            let arrow = (near || is_path)
                && ty.is_directed()
                && !matches!(ty, EdgeType::Tagged | EdgeType::Cites);
            let tile = if near
                || is_path
                || ty == EdgeType::PullsAgainst
                || (note_at >= 1. && p.cam.zoom > 1.2)
            {
                tile_of(ty)
            } else {
                None
            };
            let at = f.edges.len();
            if p.hover
                .is_some_and(|(keep, t)| t > 0. && !(keep.contains(&ea) && keep.contains(&eb)))
            {
                f.faded.push(at);
            }
            f.edges.push(DrawEdge {
                a: pa,
                b: pb,
                style,
                arrow,
                tile,
                count: 1,
                src: Some(ei),
                vis,
                mark: between(pa, 0., pb, 0.),
            });
        }
        for (n, tension, pa, pb, mark) in agg.into_values() {
            f.edges.push(DrawEdge {
                a: pa,
                b: pb,
                // an area line has an end in a collapsed area, and none of those holds a note in the scope
                style: if p.scope.is_some() {
                    EdgeStyle::Dim
                } else if tension {
                    EdgeStyle::Tension
                } else {
                    EdgeStyle::Agg
                },
                arrow: false,
                tile: tension.then_some(Tile::NotEqual),
                count: n,
                src: None,
                vis: true,
                mark,
            });
        }
        f.clear_picked();
        f.lines = f.edges.iter().filter(|e| e.vis).count();
        // the signs of the lines first, then what stays where it is
        let mut occupied: Vec<[f32; 4]> = Vec::new();
        for e in &f.edges {
            if e.vis && e.tile.is_some() {
                occupied.push(sign_rect(e.mark));
            }
        }
        let signs = occupied.len();
        if let Some(card) = p.card {
            occupied.push(card);
        }
        self.place_ideas(&mut f, p, &on, &mut occupied);
        // Graph zoom card (slice 3): past PAGE_ZOOM the target note opens from its own dot
        // into its card, following the zoom (the approved mockup). The dot is not drawn (paint
        // skips the target), its label and excerpt fade as it opens, and the rect joins the
        // declutter below, so nothing sits under the card.
        let zoom_card: Option<DrawCard> = if baseline {
            None
        } else {
            p.zoom_card.as_ref().and_then(|cp| {
                let z = p.cam.zoom;
                if z <= PAGE_ZOOM {
                    return None;
                }
                let target = match cp.target {
                    Some(t)
                        if self
                            .nodes
                            .get(t as usize)
                            .is_some_and(|n| !n.loose && area_of(n).is_none()) =>
                    {
                        Some(t)
                    }
                    _ => f
                        .nodes
                        .iter()
                        .filter(|d| !d.style.is_fold())
                        .min_by(|a, b| {
                            let da =
                                (a.p[0] - cp.focus[0]).powi(2) + (a.p[1] - cp.focus[1]).powi(2);
                            let db =
                                (b.p[0] - cp.focus[0]).powi(2) + (b.p[1] - cp.focus[1]).powi(2);
                            da.total_cmp(&db)
                        })
                        .map(|d| d.ix),
                }?;
                let n = &self.nodes[target as usize];
                // Idea target (slice 7): the drawn disc of the target note nearest
                // the zoom focus, within its disc plus slop, when one is under it.
                // Idea target (slice 7): the latched disc stays the target while it
                // is drawn (review S7-2); otherwise the drawn disc nearest the zoom
                // focus, within its disc plus slop, when one is under it.
                let latched = cp.idea.as_ref().and_then(|want| {
                    f.ideas
                        .iter()
                        .find(|i| i.note == target && &i.id == want)
                        .map(|i| {
                            let bytes = self.nodes[target as usize]
                                .ideas
                                .iter()
                                .find(|x| x.id == i.id)
                                .map_or(0..0, |x| x.bytes.clone());
                            (i.id.clone(), bytes)
                        })
                });
                let idea = latched.or_else(|| {
                    f.ideas
                        .iter()
                        .filter(|i| i.note == target)
                        .min_by_key(|i| {
                            let d2 =
                                (i.p[0] - cp.focus[0]).powi(2) + (i.p[1] - cp.focus[1]).powi(2);
                            (d2 * 1024.) as u64
                        })
                        .filter(|i| {
                            let d = ((i.p[0] - cp.focus[0]).powi(2)
                                + (i.p[1] - cp.focus[1]).powi(2))
                            .sqrt();
                            d <= i.r + 12.
                        })
                        .map(|i| {
                            let bytes = self.nodes[target as usize]
                                .ideas
                                .iter()
                                .find(|x| x.id == i.id)
                                .map_or(0..0, |x| x.bytes.clone());
                            (i.id.clone(), bytes)
                        })
                });
                let (dot, r) = match &idea {
                    // The card grows from the idea disc itself (mockup frame 7).
                    Some((id, _)) if let Some(d) = f.ideas.iter().find(|i| &i.id == id) => {
                        (d.p, d.r)
                    }
                    _ => f.nodes.iter().find(|d| d.ix == target).map_or_else(
                        || (sc(self.pos(target as usize)), radius(n.deg)),
                        |d| (d.p, d.r),
                    ),
                };
                let s = z / LAND_ZOOM;
                let t = ((z - PAGE_ZOOM) / (LAND_ZOOM - PAGE_ZOOM)).clamp(0., 1.);
                let m = morph_of(z);
                let e = 1. - (1. - m) * (1. - m);
                let d = (2. * r).max(1.);
                let pg_h = h - cp.page_dy;
                let cw = d.powf(1. - e) * (w * s).max(1.).powf(e);
                let ch = d.powf(1. - e) * (pg_h * s).max(1.).powf(e);
                let c = [
                    dot[0] + (w / 2. - dot[0]) * t,
                    dot[1] + ((cp.page_dy + pg_h / 2.) - dot[1]) * t,
                ];
                let rect = [
                    c[0] - cw / 2.,
                    c[1] - ch / 2.,
                    c[0] + cw / 2.,
                    c[1] + ch / 2.,
                ];
                let radius = ((d / 2.) + (10. - d / 2.) * (m / 0.6).clamp(0., 1.))
                    .min(cw / 2.)
                    .min(ch / 2.);
                let (col_w, col_off, top_pad) = card_metrics(w);
                let lerp = |a: f32, b: f32| a + (b - a) * e;
                let pl = lerp(9f32.min(cw * 0.2), col_off * s);
                let cs = s.min((cw - pl - 9.).max(1.) / col_w).max(0.01);
                Some(DrawCard {
                    node: target,
                    rect,
                    scale: s,
                    text_origin: [
                        rect[0] + pl - col_off * cs,
                        rect[1] + lerp(7f32.min(ch * 0.2), top_pad * s) - top_pad * cs,
                    ],
                    text_scale: cs,
                    morph: m,
                    radius,
                    fill_mix: (m / 0.35).clamp(0., 1.),
                    idea,
                    text_fade: card_text_fade(m),
                })
            })
        };

        // Labels, ranked: selected, its neighbours, the path, then by degree. One per 120 x 32 cell, at most 80.
        // G5: their stage sets how far each has arrived — a hub's label at HUB_ZOOM, every note's at NOTE_ZOOM, the
        // selected note, its neighbours and the scope's own notes at any zoom (their labels are the way back in).
        let label_alpha = |i: u32| {
            if baseline {
                let n = &self.nodes[i as usize];
                let big = radius(n.deg) >= 6. || n.deg >= 5;
                return if named_node(i) || small || big || p.cam.zoom > 1.6 {
                    1.
                } else {
                    0.
                };
            }
            if small || named_node(i) {
                1.
            } else if hub_node(i) {
                hub_at
            } else {
                note_at
            }
        };
        let mut ranked: Vec<(u8, u16, u32, bool)> = shown
            .iter()
            .filter_map(|&i| {
                let n = &self.nodes[i as usize];
                let scoped = p.scope.is_some_and(|s| s.contains(&i));
                let tier = if p.selected == Some(i) {
                    0
                } else if on_path(i) {
                    1
                } else if p.scope.is_some() {
                    // The scope names its notes, focused or not (QA 56 P3-2); the others get no
                    // label at all, so a narrowed canvas reads as narrowed.
                    if scoped {
                        2
                    } else {
                        return None;
                    }
                } else if focused && in_focus(i) {
                    2
                } else if p.focus.is_some() && !in_focus(i) {
                    return None;
                } else {
                    3
                };
                (tier < 3 || label_alpha(i) > 0.).then_some((tier, u16::MAX - n.deg, i, scoped))
            })
            .collect();
        ranked.sort_unstable();
        let by_ix: HashMap<u32, &DrawNode> = f.nodes.iter().map(|d| (d.ix, d)).collect();
        let mut cells: HashSet<(i32, i32)> = HashSet::new();
        let mut labels = Vec::new();
        for (tier, _, i, scoped) in ranked {
            if labels.len() >= MAX_LABELS {
                break;
            }
            let n = &self.nodes[i as usize];
            let Some(dn) = by_ix.get(&i) else { continue };
            let cell_w = if p.size[0] < 600. { 96. } else { 120. };
            let cell_h = if p.size[0] < 600. { 28. } else { 32. };
            let cell = (
                (dn.p[0] / cell_w).floor() as i32,
                (dn.p[1] / cell_h).floor() as i32,
            );
            // The cell rule is a cheap stand-in for overlap. In a scope it would drop notes the
            // user singled out, so let declutter decide on their real boxes instead.
            if !cells.insert(cell) && tier >= 2 && !scoped {
                continue;
            }
            let style = match (tier, dn.style) {
                (0 | 1, _) => LabelStyle::NoteBold,
                (_, NodeStyle::Dim) => LabelStyle::NoteDim,
                _ if f.dim_t > 0.5 && !f.dim_keep.contains(&i) => LabelStyle::NoteDim,
                _ => LabelStyle::Note,
            };
            // The card's own label rides at the card's edge as the dot opens
            // (the mockup), until its fade completes.
            let lx = match &zoom_card {
                Some(c) if c.node == i => c.rect[2] + 6.,
                _ => dn.p[0] + dn.r + 5.,
            };
            labels.push(DrawLabel {
                text: short(&n.title),
                p: [lx, dn.p[1]],
                style,
                scoped: scoped || tier == 0,
                alpha: label_alpha(i),
                node: Some(i),
                excerpt: None,
                excerpt_alpha: 0.,
            });
        }
        let opens = zoom_card.as_ref().map(|c| c.node);
        if let Some(l) = labels.first_mut()
            && p.selected
                .is_some_and(|i| l.node == Some(i) && opens != Some(i))
        {
            f.name_picked(l, &mut occupied, signs, p.size);
        }
        // When labels crowd, the note picked and the notes the user scoped to are named first; area
        // names and keyword lists give way (QA 45 item 6).
        let first = if p.scope.is_some() {
            labels.len()
        } else {
            usize::from(labels.first().is_some_and(|l| l.scoped))
        };
        let rest = labels.split_off(first);
        labels.append(&mut f.labels);
        labels.extend(rest);
        f.labels = labels;
        // G5: the label plane sits in front of the notes while the camera moves
        if !p.depth.is_zero() {
            for l in &mut f.labels {
                let o = p
                    .depth
                    .offset(crate::design::motion::GRAPH_PLANE_LABEL, l.p);
                l.p = [l.p[0] + o[0], l.p[1] + o[1]];
            }
        }

        if let Some(c) = &zoom_card {
            occupied.push(c.rect);
            let fade = card_label_fade(c.morph);
            if fade < 1. {
                for l in &mut f.labels {
                    if l.node == Some(c.node) {
                        l.alpha *= fade;
                    }
                }
            }
            f.card = zoom_card;
        }
        declutter(&mut f.labels, w, h, &occupied, p.card);
        self.place_excerpts(&mut f, p, &occupied);
        f
    }

    /// The idea rings (graph-idea-nodes slice 6): past the excerpt zoom, expanded notes
    /// (by priority: selected, zoom target, scoped/focused, hovered) open into a ring of
    /// idea discs in reading order — a pure function of the parent disc, never layout
    /// output, so nothing is stored and collapsing restores today's picture exactly.
    /// Drawn ideas per note: those with a visible edge, the selected idea, then reading
    /// order, within the surface caps; the rest are one count chip under the note label.
    fn place_ideas(
        &self,
        f: &mut Frame,
        p: &Params<'_>,
        on: &dyn Fn(f32, f32) -> bool,
        occupied: &mut Vec<[f32; 4]>,
    ) {
        let Some(ip) = &p.ideas else { return };
        if baseline_frame_on() || p.cam.zoom < EXCERPT_ZOOM {
            return;
        }
        let alpha = stage(p.cam.zoom, EXCERPT_ZOOM);
        if alpha <= 0. {
            return;
        }
        let by_ix: HashMap<u32, &DrawNode> = f.nodes.iter().map(|d| (d.ix, d)).collect();
        let mut priority: Vec<u32> = Vec::new();
        let mut push_note = |n: Option<u32>| {
            if let Some(n) = n
                && !priority.contains(&n)
                && by_ix.contains_key(&n)
            {
                priority.push(n);
            }
        };
        push_note(p.selected);
        push_note(p.zoom_card.as_ref().and_then(|c| c.target));
        if let Some(focus) = p.focus {
            push_note(focus.iter().min().copied());
        }
        push_note(p.excerpts.as_ref().and_then(|e| e.hover));
        let edge_touch = &self.idea_touched;
        let path_ideas: std::collections::HashSet<(u32, usize)> = match p.path {
            None => std::collections::HashSet::new(),
            Some(m) => {
                let mut cache = self.path_idea_cache.borrow_mut();
                let hit = cache
                    .as_ref()
                    .is_some_and(|(ns, es, _)| ns == &m.nodes && es == &m.edges);
                if !hit {
                    let set: std::collections::HashSet<(u32, usize)> = self
                        .idea_edges
                        .iter()
                        .filter(|e| m.nodes.contains(&e.a_note) && m.nodes.contains(&e.b_note))
                        .flat_map(|e| [(e.a_note, e.a_ix), (e.b_note, e.b_ix)])
                        .collect();
                    *cache = Some((m.nodes.clone(), m.edges.clone(), set));
                }
                match cache.as_ref() {
                    Some((_, _, set)) => set.clone(),
                    None => std::collections::HashSet::new(),
                }
            }
        };
        let mut drawn_at: HashMap<(u32, usize), [f32; 2]> = HashMap::new();
        let mut selected_label: Option<DrawLabel> = None;
        let mut idea_labels: Vec<DrawLabel> = Vec::new();
        let mut expanded = 0usize;
        for &note_ix in &priority {
            if expanded >= ip.max_expanded || f.ideas.len() >= ip.max_discs {
                break;
            }
            let Some(dn) = by_ix.get(&note_ix) else {
                continue;
            };
            let sn = &self.nodes[note_ix as usize];
            if sn.ideas.is_empty() {
                continue;
            }
            expanded += 1;
            let total = sn.ideas.len();
            let room = ip.max_discs - f.ideas.len();
            let mut order: Vec<usize> = Vec::new();
            for (ix, _) in sn.ideas.iter().enumerate() {
                if edge_touch.contains(&(note_ix, ix)) {
                    order.push(ix);
                }
            }
            if let Some(sel) = &ip.selected
                && let Some(pos) = sn.ideas.iter().position(|i| &i.id == sel)
                && !order.contains(&pos)
            {
                order.push(pos);
            }
            let rest_order: Vec<usize> = (0..total).filter(|ix| !order.contains(ix)).collect();
            order.extend(rest_order);
            let shown = order.len().min(room);
            let ring_r = dn.r + 14. + 6. * (total as f32).sqrt();
            let disc_r = (dn.r * 0.55).clamp(2.2, 5.);
            let center = dn.p;
            let mut drawn_here = 0usize;
            for &ix in order.iter().take(shown) {
                let idea = &sn.ideas[ix];
                // Reading order clockwise from the top, by idea index (review S6-2):
                // priority chooses WHICH discs draw, never where they sit.
                let ang = -std::f32::consts::FRAC_PI_2
                    + (ix as f32) * std::f32::consts::TAU / total.max(1) as f32;
                let wp = [
                    self.pos(note_ix as usize)[0] + ring_r * ang.cos() / p.cam.zoom.max(0.001),
                    self.pos(note_ix as usize)[1] + ring_r * ang.sin() / p.cam.zoom.max(0.001),
                ];
                let sp = p.cam.to_screen(wp, p.size);
                if !on(sp[0], sp[1]) {
                    continue;
                }
                let is_selected = ip.selected.as_ref() == Some(&idea.id);
                let style = if is_selected {
                    IdeaStyle::Selected
                } else if path_ideas.contains(&(note_ix, ix)) {
                    IdeaStyle::OnPath
                } else if idea.loose {
                    IdeaStyle::Loose
                } else {
                    IdeaStyle::Normal
                };
                f.ideas.push(DrawIdea {
                    note: note_ix,
                    id: idea.id.clone(),
                    p: sp,
                    r: disc_r,
                    style,
                    alpha,
                });
                drawn_at.insert((note_ix, ix), sp);
                occupied.push([
                    sp[0] - disc_r - 2.,
                    sp[1] - disc_r - 2.,
                    sp[0] + disc_r + 2.,
                    sp[1] + disc_r + 2.,
                ]);
                drawn_here += 1;
                if idea_labels.len() + usize::from(selected_label.is_some()) < ip.max_labels
                    && let Some(text) = (ip.text_of)(&sn.key).and_then(|t| {
                        delu_graph::idea_label(
                            &t,
                            idea.bytes.start as usize..idea.bytes.end as usize,
                        )
                    })
                {
                    let label = DrawLabel {
                        text: text.chars().take(40).collect(),
                        p: [sp[0] + disc_r + 4., sp[1]],
                        style: LabelStyle::Idea,
                        scoped: is_selected,
                        alpha,
                        node: None,
                        excerpt: None,
                        excerpt_alpha: 0.,
                    };
                    if is_selected {
                        selected_label = Some(label);
                    } else {
                        idea_labels.push(label);
                    }
                }
            }
            let rest = total - drawn_here;
            if rest > 0 {
                f.labels.push(DrawLabel {
                    text: format!("+{rest} more"),
                    p: [center[0], center[1] + dn.r + 20.],
                    style: LabelStyle::Count,
                    scoped: false,
                    alpha,
                    node: None,
                    excerpt: None,
                    excerpt_alpha: 0.,
                });
            }
        }
        let expanded_notes: std::collections::HashSet<u32> =
            drawn_at.keys().map(|(n, _)| *n).collect();
        let mut drawn_edges = 0usize;
        for e in &self.idea_edges {
            if drawn_edges >= ip.max_edges {
                break;
            }
            if !expanded_notes.contains(&e.a_note) && !expanded_notes.contains(&e.b_note) {
                continue;
            }
            let (Some(&pa), Some(&pb)) = (
                drawn_at.get(&(e.a_note, e.a_ix)),
                drawn_at.get(&(e.b_note, e.b_ix)),
            ) else {
                continue;
            };
            f.idea_edges.push(DrawEdge {
                a: pa,
                b: pb,
                style: edge_style(e.ty, false),
                arrow: e.ty.is_directed(),
                tile: None,
                count: 1,
                src: None,
                vis: true,
                mark: between(pa, 0., pb, 0.),
            });
            drawn_edges += 1;
        }
        if let Some(label) = selected_label {
            f.labels.insert(0, label);
        }
        f.labels.extend(idea_labels);
    }

    /// The second declutter pass (graph-zoom slice 1): after the labels are placed, up to
    /// [`MAX_EXCERPTS`] excerpt boxes under them, in the order selected, hovered, focused
    /// neighbourhood, then most connections. A box is placed only where it fits the canvas
    /// and meets no kept label, tile or other excerpt (the same `fit_block` the labels
    /// use). Placed nodes land in `Frame::excerpt_wants` whether or not their text is
    /// ready yet, except nodes known to have none, which free their slot. Nothing travels:
    /// the alpha is the stage band's, times a late excerpt's own fade.
    fn place_excerpts(&self, f: &mut Frame, p: &Params<'_>, occupied: &[[f32; 4]]) {
        let Some(ex) = &p.excerpts else { return };
        if baseline_frame_on() || p.cam.zoom < EXCERPT_ZOOM {
            return;
        }
        let stage_alpha = stage(p.cam.zoom, EXCERPT_ZOOM);
        let tier = |node: u32| -> u8 {
            if p.selected == Some(node) {
                0
            } else if ex.hover == Some(node) {
                1
            } else if p.focus.is_some_and(|s| s.contains(&node)) {
                2
            } else {
                3
            }
        };
        let mut cands: Vec<(u8, u16, u32, usize)> = Vec::new();
        for (ix, l) in f.labels.iter().enumerate() {
            let Some(node) = l.node else { continue };
            if !matches!(
                l.style,
                LabelStyle::Note | LabelStyle::NoteBold | LabelStyle::NoteDim
            ) {
                continue;
            }
            let deg = self.nodes.get(node as usize).map_or(0, |n| n.deg);
            cands.push((tier(node), u16::MAX - deg, node, ix));
        }
        cands.sort_unstable();
        let mut kept: Vec<[f32; 4]> = occupied.to_vec();
        kept.extend(f.labels.iter().map(label_rect));
        let bounds = [0., 0., p.size[0], p.size[1]];
        let mut extra: Vec<DrawLabel> = Vec::new();
        for (_, _, node, ix) in cands {
            if f.excerpt_wants.len() >= MAX_EXCERPTS {
                break;
            }
            if ex.unavailable.contains(&node) {
                continue;
            }
            let label = &f.labels[ix];
            let lr = label_rect(label);
            let top = lr[3] + EXCERPT_GAP;
            let bx = [lr[0], top, lr[0] + EXCERPT_W, top + EXCERPT_H];
            let Some(dx) = fit_block(bx, bounds, &kept) else {
                continue;
            };
            let ready = ex.ready.get(&node);
            let alpha = stage_alpha * label.alpha * ready.map_or(1., |r| r.fade);
            f.labels[ix].excerpt = Some(node);
            f.labels[ix].excerpt_alpha = alpha;
            f.excerpt_wants.push(node);
            kept.push([bx[0] + dx, bx[1], bx[2] + dx, bx[3]]);
            if let Some(ready) = ready {
                for (k, line) in ready.lines.iter().enumerate() {
                    if line.is_empty() {
                        continue;
                    }
                    extra.push(DrawLabel {
                        text: line.clone(),
                        p: [lr[0] + dx, top + 8. + k as f32 * 16.],
                        style: LabelStyle::Excerpt,
                        scoped: false,
                        alpha,
                        node: Some(node),
                        excerpt: None,
                        excerpt_alpha: alpha,
                    });
                }
            }
        }
        f.labels.extend(extra);
    }
}

/// True when two rectangles `[x0, y0, x1, y1]` overlap, each grown by `pad`.
pub(crate) fn rects_meet(a: [f32; 4], b: [f32; 4], pad: f32) -> bool {
    a[0] - pad < b[2] && b[0] - pad < a[2] && a[1] - pad < b[3] && b[1] - pad < a[3]
}

/// The idea disc under `at` within slop, nearest first (slice 6).
pub(crate) fn hit_idea(f: &Frame, at: [f32; 2], slop: f32) -> Option<(u32, delu_graph::IdeaId)> {
    f.ideas
        .iter()
        .map(|i| {
            (
                i,
                ((i.p[0] - at[0]).powi(2) + (i.p[1] - at[1]).powi(2)).sqrt(),
            )
        })
        .filter(|(i, d)| *d <= i.r.max(slop))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| (i.note, i.id.clone()))
}

/// Places a label block `r` inside `bounds`: it is nudged sideways to fit, and refused (`None`) when it still
/// leaves the bounds or runs into a block already `kept`. Returns the sideways shift to apply.
pub(crate) fn fit_block(r: [f32; 4], bounds: [f32; 4], kept: &[[f32; 4]]) -> Option<f32> {
    let mut dx = 0.;
    if r[2] > bounds[2] {
        dx = bounds[2] - r[2];
    }
    if r[0] + dx < bounds[0] {
        dx = bounds[0] - r[0];
    }
    let m = [r[0] + dx, r[1], r[2] + dx, r[3]];
    if m[1] < bounds[1] || m[3] > bounds[3] || m[2] > bounds[2] + 0.5 {
        return None;
    }
    if kept.iter().any(|k| rects_meet(m, *k, 3.)) {
        return None;
    }
    Some(dx)
}

/// Width units of a label's text: East Asian wide/fullwidth characters (CJK,
/// Hangul, kana, fullwidth forms, emoji) paint about twice a Latin advance at
/// these sizes, so they count double here; sizing them as Latin packed wide
/// titles on top of each other. Combining marks count half.
fn label_units(text: &str) -> f32 {
    text.chars()
        .map(|c| {
            let u = u32::from(c);
            if (0x1100..=0x115f).contains(&u)
                || (0x2e80..=0xa4cf).contains(&u)
                || (0xac00..=0xd7a3).contains(&u)
                || (0xf900..=0xfaff).contains(&u)
                || (0xfe30..=0xfe4f).contains(&u)
                || (0xff00..=0xff60).contains(&u)
                || (0x1f300..=0x1faff).contains(&u)
                || (0x20000..=0x3fffd).contains(&u)
            {
                2.
            } else if (0x0300..=0x036f).contains(&u) {
                0.5
            } else {
                1.
            }
        })
        .sum()
}

/// The box a label takes, from its text length (the scene has no font; close enough to keep labels apart).
fn label_rect(l: &DrawLabel) -> [f32; 4] {
    let n = label_units(&l.text);
    let (w, h, dy, centred) = match l.style {
        // F03: the estimates were under the painted 12 px advances, so neighbours' glyphs
        // touched though their boxes did not. Round up; declutter drops the surplus instead.
        LabelStyle::Note | LabelStyle::NoteDim => (n * 7.0, 16., 0., false),
        LabelStyle::NoteBold => (n * 7.6, 16., 0., false),
        LabelStyle::Area => (n * 7.2, 17., 7., true),
        LabelStyle::Keywords => (n * 6.6, 14., 6., true),
        LabelStyle::Count => (n * 6., 14., 0., true),
        LabelStyle::Excerpt => (n * 6.5, 16., 0., false),
        LabelStyle::Idea => (n * 6.5, 16., 0., false),
    };
    let x0 = if centred { l.p[0] - w / 2. } else { l.p[0] };
    let y = l.p[1] + dy;
    [x0, y - h / 2., x0 + w, y + h / 2.]
}

/// Labels never collide or leave the canvas: in rank order (the list order), a label that would touch one already
/// kept, or run past an edge, is dropped. Counts inside discs stay. A note the scope singles out tries the
/// other sides of its point first (above, below, further up and down): in a tight area the six notes of a
/// folder sit closer than their titles are wide, and the scope exists to name them (QA 47 item 9).
fn declutter(
    labels: &mut Vec<DrawLabel>,
    w: f32,
    h: f32,
    occupied: &[[f32; 4]],
    card: Option<[f32; 4]>,
) {
    // 20 px steps: a 16 px label box plus the 3 px pad fit_block keeps between boxes (F03).
    const SIDES: [[f32; 2]; 7] = [
        [0., 0.],
        [0., -20.],
        [0., 20.],
        [0., -40.],
        [0., 40.],
        [0., -60.],
        [0., 60.],
    ];
    let mut kept: Vec<[f32; 4]> = occupied.to_vec();
    // The builder emits an area's count before its name, but a later area's count can overlap
    // an earlier name. Reserve badges first; names and keywords then give way (N11). A badge
    // that meets the card or an earlier badge drops instead (F03 at 800: in a dense cluster
    // the counts piled into an unreadable stack; the disc still reads as an area).
    let mut dropped_counts: std::collections::HashSet<usize> = std::collections::HashSet::new();
    // A collapsed area's disc radius (DESIGN §11: 3.3 × √notes, min 15): badges whose discs
    // overlap are dropped after the first, even when their digits alone would not touch —
    // at 800 wide the cluster read as a pile of number chips (F03).
    let disc_r = |l: &DrawLabel| -> f32 {
        let n: f32 = l.text.parse().unwrap_or(0.);
        (3.3 * n.sqrt()).max(15.)
    };
    let mut kept_counts: Vec<([f32; 2], f32)> = Vec::new();
    for (i, l) in labels.iter().enumerate() {
        if l.style != LabelStyle::Count {
            continue;
        }
        let r = label_rect(l);
        let rad = disc_r(l);
        let blocked = card.is_some_and(|c| rects_meet(r, c, 3.))
            || kept_counts.iter().any(|(p, kr)| {
                let dx = l.p[0] - p[0];
                let dy = l.p[1] - p[1];
                dx * dx + dy * dy < (rad + *kr) * (rad + *kr)
            });
        if blocked {
            dropped_counts.insert(i);
        } else {
            kept_counts.push((l.p, rad));
            kept.push(r);
        }
    }
    let mut ix = 0usize;
    labels.retain_mut(|l| {
        let i = ix;
        ix += 1;
        if l.style == LabelStyle::Count {
            return !dropped_counts.contains(&i);
        }
        let positions: Vec<[f32; 2]> = if l.scoped {
            // above and below the dot, then the same on its other side: past the dot and the air
            // on both sides of it
            let left = label_rect(l)[0] - label_rect(l)[2] - 26.;
            SIDES
                .iter()
                .map(|s| [0., s[1]])
                .chain(SIDES.iter().map(|s| [left, s[1]]))
                .collect()
        } else {
            vec![[0., 0.]]
        };
        for side in positions {
            let r = label_rect(l);
            let r = [
                r[0] + side[0],
                r[1] + side[1],
                r[2] + side[0],
                r[3] + side[1],
            ];
            // a label that only fits by moving sideways off the edge is dropped, as it always was;
            // one the scope singled out is pulled back onto the canvas instead
            if let Some(dx) = fit_block(r, [0., 0., w, h], &kept)
                && (dx == 0. || l.scoped)
            {
                l.p[0] += side[0] + dx;
                l.p[1] += side[1];
                kept.push([r[0] + dx, r[1], r[2] + dx, r[3]]);
                return true;
            }
        }
        if l.scoped && !card.is_some_and(|c| rects_meet(label_rect(l), c, 3.)) {
            // The scope exists to name these notes: when every side is taken, the label stays on
            // its dot and the area names after it give way (QA 47 item 9: too few in-scope notes
            // were labelled; every in-scope note is named first). Under the first-open card it
            // hides instead (F03): a label nobody can read names nothing.
            kept.push(label_rect(l));
            return true;
        }
        false
    });
}

fn cands_over(guard: bool, _all: usize, _budget: usize) -> bool {
    guard
}

fn seg_hits(a: [f32; 2], b: [f32; 2], w: f32, h: f32, pad: f32) -> bool {
    a[0].max(b[0]) >= -pad
        && a[0].min(b[0]) <= w + pad
        && a[1].max(b[1]) >= -pad
        && a[1].min(b[1]) <= h + pad
}

/// The note under at (screen px) within slop, nearest first.
pub(crate) fn hit_node(f: &Frame, at: [f32; 2], slop: f32) -> Option<u32> {
    f.nodes
        .iter()
        .filter(|n| !n.style.is_fold())
        .map(|n| {
            (
                n,
                ((n.p[0] - at[0]).powi(2) + (n.p[1] - at[1]).powi(2)).sqrt(),
            )
        })
        .filter(|(n, d)| *d <= n.r.max(slop))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n.ix)
}

/// The note whose excerpt line is under at: a click on an excerpt is a click on its note.
pub(crate) fn hit_excerpt(f: &Frame, at: [f32; 2]) -> Option<u32> {
    f.labels
        .iter()
        .filter(|l| l.style == LabelStyle::Excerpt)
        .find(|l| {
            at[0] >= l.p[0] - 2.
                && at[0] <= l.p[0] + EXCERPT_W
                && at[1] >= l.p[1] - 10.
                && at[1] <= l.p[1] + 10.
        })
        .and_then(|l| l.node)
}

/// The area disc under at, as its area id.
pub(crate) fn hit_area(f: &Frame, at: [f32; 2]) -> Option<u32> {
    f.nodes
        .iter()
        .filter(|n| n.style.is_fold())
        .find(|n| ((n.p[0] - at[0]).powi(2) + (n.p[1] - at[1]).powi(2)).sqrt() <= n.r)
        .map(|n| u32::MAX - n.ix)
}

/// The line under at within slop px.
pub(crate) fn hit_edge(f: &Frame, at: [f32; 2], slop: f32) -> Option<u32> {
    f.edges
        .iter()
        .filter(|e| e.vis)
        .filter_map(|e| e.src.map(|s| (s, seg_dist(at, e.a, e.b))))
        .filter(|(_, d)| *d <= slop)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s)
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 <= f32::EPSILON {
        0.
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0., 1.)
    };
    ((p[0] - (a[0] + t * dx)).powi(2) + (p[1] - (a[1] + t * dy)).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delu_graph::ui::PanelFilter;
    use crate::delu_graph::ui::note_cards::in_filter;
    use delu_graph::CardSource;

    /// Agrees is told from a link without colour: it carries "=", as Disagrees carries "≠".
    #[test]
    fn what_is_hidden_is_named_in_the_chips_words() {
        let bit = |f: Filter| f.bit();
        assert_eq!(hidden_words(ALL_ON), None);
        assert_eq!(
            hidden_words(ALL_ON & !bit(Filter::Links)).as_deref(),
            Some("Links hidden")
        );
        assert_eq!(
            hidden_words(ALL_ON & !(bit(Filter::Links) | bit(Filter::Pulls))).as_deref(),
            Some("Only Similar shown")
        );
        assert_eq!(
            hidden_words(ALL_ON & !bit(Filter::Backs)).as_deref(),
            Some("Agrees hidden")
        );
        assert_eq!(
            hidden_words(ONLY_TENSIONS).as_deref(),
            Some("Only Tensions shown")
        );
        assert_eq!(
            hidden_words(bit(Filter::Links) | bit(Filter::Similar)).as_deref(),
            Some("Only Links and Similar shown")
        );
        assert_eq!(hidden_words(0).as_deref(), Some("Everything hidden"));
        // a set that is one of the list's chips is named as the chip
        for chip in [
            PanelFilter::Tensions,
            PanelFilter::Similar,
            PanelFilter::Links,
        ] {
            assert_eq!(
                hidden_words(chip.mask()),
                Some(format!("Only {} shown", chip.label()))
            );
        }
    }

    /// Every connection has one home: exactly one of the list's chips shows it, that is the
    /// chip of the group it is listed under, and the Graph's three home chips hold each line
    /// once. A kind switched off hides its lines in their home. Tried over every set of
    /// relations a pair can hold.
    #[test]
    fn every_connection_is_under_exactly_one_chip() {
        const TYPES: [EdgeType; 7] = [
            EdgeType::LinksTo,
            EdgeType::Cites,
            EdgeType::SimilarTo,
            EdgeType::SameQuestion,
            EdgeType::Supports,
            EdgeType::PullsAgainst,
            EdgeType::ExpandsOn,
        ];
        const CHIPS: [PanelFilter; 3] = [
            PanelFilter::Tensions,
            PanelFilter::Similar,
            PanelFilter::Links,
        ];
        assert_eq!(CHIPS.iter().fold(0, |m, c| m | c.mask()), ALL_ON);
        for set in 1u32..(1 << TYPES.len()) {
            let mut g = GraphData::default();
            let a = g.add_note(NoteKey::new("a.md").unwrap(), "A", 1, 1, false);
            let b = g.add_note(NoteKey::new("b.md").unwrap(), "B", 1, 2, false);
            for (i, ty) in TYPES.into_iter().enumerate() {
                if set & (1 << i) != 0 {
                    g.add_edge(said_by(ty, a, b));
                }
            }
            let s = build(&g);
            for card in cards_of(&g).all() {
                let by_hand = card.sources().iter().any(|source| {
                    matches!(source, CardSource::Link { .. } | CardSource::Marked { .. })
                });
                let home = if card.word() == CardWord::Disagrees {
                    Group::Tensions
                } else if by_hand {
                    Group::Links
                } else {
                    Group::Similar
                };
                assert_eq!(Group::of(card), home, "{set:07b}");
                let under: Vec<Option<Group>> = CHIPS
                    .into_iter()
                    .filter(|chip| in_filter(card, chip.mask()))
                    .map(PanelFilter::group)
                    .collect();
                assert_eq!(under, [Some(home)], "{set:07b}");
                // every bit of a line has to be on for it to show
                let bits = card_bits(card);
                let cites = card.line().iter().any(|r| r.0 == EdgeType::Cites);
                assert_eq!(bits & Filter::Cites.bit() != 0, cites, "{set:07b}");
                for f in Filter::ALL.into_iter().filter(|f| bits & f.bit() != 0) {
                    assert!(!in_filter(card, ALL_ON & !f.bit()), "{set:07b}: {f:?}");
                }
            }
            let homes: usize = Filter::ALL
                .into_iter()
                .filter(|f| f.is_home())
                .map(|f| s.filter_counts[f as usize])
                .sum();
            assert_eq!(homes, s.edges.len(), "{set:07b}");
        }
    }

    /// The tile lies on the line between two circles, clear of the larger one's number.
    #[test]
    fn a_tile_stands_between_the_circles_not_their_centres() {
        // to a thousandth of a point: the place is a fraction of the way, which rounds
        let stands = |a, ra, b, rb, at: [f32; 2]| {
            let [x, y] = between(a, ra, b, rb);
            let near = (x - at[0]).abs() < 1e-3 && (y - at[1]).abs() < 1e-3;
            assert!(near, "{:?}, not {at:?}", [x, y]);
        };
        // a disc of 40 and a dot of 4, 60 apart: the line is seen from 40 to 56
        stands([0., 0.], 40., [60., 0.], 4., [48., 0.]);
        stands([0., 0.], 4., [60., 0.], 40., [12., 0.]);
        stands([0., 0.], 5., [0., 60.], 5., [0., 30.]);
        // circles that touch show no line: the middle, as before
        stands([0., 0.], 40., [30., 0.], 4., [15., 0.]);
        stands([7., 7.], 1., [7., 7.], 1., [7., 7.]);
    }

    /// Agrees is told from a link without colour: it carries "=", as Disagrees carries "≠".
    #[test]
    fn every_coloured_relation_has_a_sign_of_its_own_and_a_link_has_none() {
        assert_eq!(tile_of(EdgeType::Supports), Some(Tile::Equal));
        assert_eq!(tile_of(EdgeType::PullsAgainst), Some(Tile::NotEqual));
        assert_eq!(tile_of(EdgeType::SameQuestion), Some(Tile::Question));
        assert_eq!(tile_of(EdgeType::LinksTo), None);
    }
    use delu_graph::{Edge, EdgeId, Origin};

    fn build(g: &GraphData) -> Scene {
        Scene::build(g, &cards_of(g), &[], &[], |_| None, &HashMap::new())
    }

    /// An edge as the graph holds it: what the person wrote, or what the device found.
    fn said_by(ty: EdgeType, a: delu_graph::NodeId, b: delu_graph::NodeId) -> Edge {
        let origin = if ty == EdgeType::SimilarTo {
            Origin::Computed
        } else {
            Origin::Authored
        };
        let mut e = Edge::new(ty, a, b, origin, EdgeId::derive(ty, "a", "b", ""));
        let key = match ty {
            EdgeType::Supports => Some("supports"),
            EdgeType::PullsAgainst => Some("pulls_against"),
            _ => None,
        };
        e.stated.extend(key.map(|key| delu_graph::Stated {
            note: a,
            key: key.to_owned(),
        }));
        e
    }

    /// A ring of n notes with chords, laid out on a circle.
    fn ring(n: usize, chords: usize) -> Scene {
        let mut g = GraphData::default();
        let mut pos = Vec::new();
        let ids: Vec<_> = (0..n)
            .map(|i| {
                let k = NoteKey::new(format!("n{i}.md")).unwrap();
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                pos.push((k.clone(), [a.cos() * 400., a.sin() * 400.]));
                g.add_note(k, format!("Note {i}"), 10, i as u64, false)
            })
            .collect();
        for i in 0..n {
            for j in [1, 2 + i % chords.max(1)] {
                let (a, b) = (ids[i], ids[(i + j) % n]);
                let id = EdgeId::derive(
                    EdgeType::LinksTo,
                    &format!("n{i}"),
                    &format!("n{}", (i + j) % n),
                    "",
                );
                g.add_edge(Edge::new(EdgeType::LinksTo, a, b, Origin::Authored, id));
            }
        }
        Scene::build(
            &g,
            &cards_of(&g),
            &pos,
            &[],
            |_| None,
            &std::collections::HashMap::new(),
        )
    }

    fn params(zoom: f32) -> Params<'static> {
        Params {
            line_margin: 0.,
            cam: Camera { x: 0., y: 0., zoom },
            size: [1000., 700.],
            mask: ALL_ON,
            selected: None,
            focus: None,
            scope: None,
            path: None,
            show_all: false,
            touch: false,
            hover: None,
            depth: Default::default(),
            card: None,
            excerpts: None,
            zoom_card: None,
            ideas: None,
        }
    }

    #[test]
    fn a_layout_settles_from_the_old_places_and_ends_at_the_new_ones() {
        let prev = ring(6, 0);
        let moved = || {
            let mut next = ring(6, 0);
            for n in &mut next.nodes {
                n.p = [n.p[0] + 50., n.p[1]];
            }
            next
        };
        let target = moved().nodes[0].p[0];
        let from = prev.nodes[0].p[0];
        crate::design::motion::freeze(Some(std::time::Duration::ZERO));
        let first = moved().settle_from(Some(&prev));
        assert!(first.settling());
        // the first frame is where the notes were, not where they land
        assert!((first.pos(0)[0] - from).abs() < 1.);
        // the settle spring passes its place before it lands (ζ 0.60), and ends exactly on it
        crate::design::motion::freeze(Some(crate::design::motion::NODE_SETTLE / 2));
        let midway = moved().settle_from(Some(&prev)).pos(0)[0];
        assert!(midway > target + 0.5, "{midway} vs {target}");
        crate::design::motion::freeze(Some(crate::design::motion::NODE_SETTLE));
        let rest = moved().settle_from(Some(&prev)).pos(0)[0];
        crate::design::motion::freeze(None);
        assert!((rest - target).abs() < 1e-3, "{rest} vs {target}");
        // a scene that moved nothing, or has no predecessor, does not settle
        assert!(!ring(6, 0).settle_from(Some(&prev)).settling());
        assert!(!ring(6, 0).settle_from(None).settling());
    }

    #[test]
    fn a_scope_dims_the_notes_outside_it_with_no_note_selected() {
        let s = ring(6, 0);
        let keep: HashSet<u32> = [0, 1].into_iter().collect();
        let mut p = params(1.);
        p.scope = Some(&keep);
        let f = s.frame(&p);
        for n in &f.nodes {
            let want = if keep.contains(&n.ix) {
                NodeStyle::Normal
            } else {
                NodeStyle::Dim
            };
            assert_eq!(n.style, want, "note {}", n.ix);
        }
        // the lines between notes outside it dim too, and a line inside it does not
        assert!(f.edges.iter().any(|e| e.style == EdgeStyle::Dim));
        assert!(f.edges.iter().any(|e| e.style != EdgeStyle::Dim));
        // the notes in it are named, the others are not
        assert!(f.labels.iter().any(|l| l.text == "Note 0"));
        assert!(!f.labels.iter().any(|l| l.text == "Note 4"));
    }

    /// QA 56 P3-2, owner's decision: the scope is the ink. With the open note focusing the
    /// canvas, the notes the scope names keep full strength and labels; the rest dim and are
    /// unlabelled. The focus no longer hides the scope's own notes.
    #[test]
    fn a_scope_keeps_its_notes_full_and_labelled_while_a_note_is_focused() {
        let s = ring(6, 0);
        let keep: HashSet<u32> = [0, 1].into_iter().collect();
        let focus: HashSet<u32> = [2].into_iter().collect();
        let p = Params {
            line_margin: 0.,
            cam: Camera {
                x: 0.,
                y: 0.,
                zoom: 1.,
            },
            size: [1000., 700.],
            mask: ALL_ON,
            selected: Some(2),
            focus: Some(&focus),
            scope: Some(&keep),
            path: None,
            show_all: false,
            touch: false,
            hover: None,
            depth: Default::default(),
            card: None,
            excerpts: None,
            zoom_card: None,
            ideas: None,
        };
        let f = s.frame(&p);
        for n in &f.nodes {
            let want = match n.ix {
                0 | 1 => NodeStyle::Normal,
                2 => NodeStyle::Current,
                _ => NodeStyle::Dim,
            };
            assert_eq!(n.style, want, "note {}", n.ix);
        }
        assert!(f.labels.iter().any(|l| l.text == "Note 0"));
        assert!(f.labels.iter().any(|l| l.text == "Note 1"));
        assert!(!f.labels.iter().any(|l| l.text == "Note 4"));
        assert!(f.edges.iter().any(|e| e.style != EdgeStyle::Dim));
        assert!(f.edges.iter().any(|e| e.style == EdgeStyle::Dim));
    }

    /// QA 49 D4: a scope opens the areas that hold its notes, so a count bubble never hides a
    /// note the scope singles out; an area outside the scope still folds.
    #[test]
    fn a_scope_opens_the_areas_that_hold_its_notes() {
        let mut s = ring(6, 0);
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.area = Some(if i < 3 { 0 } else { 1 });
        }
        for (id, c) in [(0, [-40., 0.]), (1, [40., 0.])] {
            s.areas.push(SArea {
                id,
                label: format!("Area {id}"),
                keywords: Vec::new(),
                size: 3,
                c,
                r: 10.,
            });
        }
        let keep: HashSet<u32> = [0].into_iter().collect();
        let mut p = params(0.5); // both discs are under 160 px: both would fold
        p.scope = Some(&keep);
        let f = s.frame(&p);
        assert!(
            f.nodes.iter().any(|n| n.ix == 0),
            "the scoped note is drawn, not folded into its area"
        );
        let counts: Vec<&str> = f
            .labels
            .iter()
            .filter(|l| l.style == LabelStyle::Count)
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(
            counts,
            ["3"],
            "only the area outside the scope folds: {counts:?}"
        );
    }

    /// QA 45 item 6: in-scope notes are named first, even when an area's label wants the same room.
    #[test]
    fn scoped_notes_are_labelled_before_area_names() {
        let mut s = ring(6, 0);
        s.areas.push(SArea {
            id: 0,
            label: "Crowded area".into(),
            keywords: Vec::new(),
            size: 6,
            c: [0., 0.],
            r: 40.,
        });
        let keep: HashSet<u32> = [0].into_iter().collect();
        let mut p = params(0.5);
        p.scope = Some(&keep);
        let f = s.frame(&p);
        assert_eq!(
            f.labels.first().map(|l| l.text.as_str()),
            Some("Note 0"),
            "the in-scope note's label comes before the area's: {:?}",
            f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
        );
    }

    /// QA 47 item 9: six Snailbox notes sit inside one area, closer than their titles are wide. A
    /// scope exists to name exactly those notes, so their labels move to another side of their dot
    /// instead of being dropped while area names keep the room: every in-scope note is named.
    #[test]
    fn every_scoped_note_is_named_when_their_titles_crowd() {
        let mut s = ring(6, 0);
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.p = [200. + i as f32 * 16., 200.];
            n.title = "Cities should build for the tired".into();
        }
        s.areas.push(SArea {
            id: 0,
            label: "Snailbox".into(),
            keywords: Vec::new(),
            size: 6,
            c: [240., 200.],
            r: 100.,
        });
        let keep: HashSet<u32> = (0..6).collect();
        let mut p = params(1.);
        p.scope = Some(&keep);
        let f = s.frame(&p);
        for i in 0..6 {
            assert!(
                f.labels.iter().any(|l| l.style == LabelStyle::Note
                    && l.text == "Cities should build for the\u{2026}"),
                "note {i} is labelled: {:?}",
                f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
            );
        }
        // no two labels touch: the boxes the painter draws stay apart
        let kept: Vec<[f32; 4]> = f
            .labels
            .iter()
            .filter(|l| l.style != LabelStyle::Count)
            .map(label_rect)
            .collect();
        for (i, a) in kept.iter().enumerate() {
            for b in &kept[i + 1..] {
                assert!(!rects_meet(*a, *b, 1.), "{a:?} meets {b:?}");
            }
        }
    }

    /// Six notes in one 120 x 32 cell, each with room for its own short label: all six are named
    /// when the scope names them (QA 45 item 6). The coarse cell rule drops notes outside a scope.
    #[test]
    fn every_scoped_note_in_a_crowded_cell_is_named() {
        let mut s = ring(6, 0);
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.p = [200. + i as f32 * 20., 200.];
            n.title = format!("N{i}");
        }
        let keep: HashSet<u32> = (0..6).collect();
        let mut p = params(1.);
        p.scope = Some(&keep);
        let f = s.frame(&p);
        for i in 0..6 {
            assert!(
                f.labels.iter().any(|l| l.text == format!("N{i}")),
                "note {i} is labelled: {:?}",
                f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
            );
        }
    }

    /// QA 47 item 9: a scope names more notes than the sides around one dot can hold (the demo's
    /// Snailbox has fifteen). The scope exists to name them all, so the labels stay where every
    /// side is taken; the area names after them give way.
    #[test]
    fn every_scoped_note_is_named_even_when_no_side_is_free() {
        let mut s = ring(15, 0);
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.p = [200. + (i % 5) as f32 * 14., 200. + (i / 5) as f32 * 14.];
            n.title = "Cities should build for the tired".into();
        }
        s.areas.push(SArea {
            id: 0,
            label: "Snailbox".into(),
            keywords: Vec::new(),
            size: 15,
            c: [228., 228.],
            r: 120.,
        });
        let keep: HashSet<u32> = (0..15).collect();
        let mut p = params(1.);
        p.scope = Some(&keep);
        let f = s.frame(&p);
        let named = f
            .labels
            .iter()
            .filter(|l| {
                l.style == LabelStyle::Note && l.text == "Cities should build for the\u{2026}"
            })
            .count();
        assert_eq!(
            named,
            15,
            "every in-scope note is named: {:?}",
            f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_scope_opens_the_areas_it_reaches_and_dims_the_discs_of_the_rest() {
        let mut s = ring(8, 0);
        for (id, label) in [(0u32, "Cities"), (1, "Sleep")] {
            for i in 0..4 {
                s.nodes[(id as usize) * 4 + i].area = Some(id);
            }
            s.areas.push(SArea {
                id,
                label: label.into(),
                keywords: Vec::new(),
                size: 4,
                c: [if id == 0 { -200. } else { 200. }, 0.],
                r: 40.,
            });
        }
        let mut p = params(0.5);
        let f = s.frame(&p);
        assert_eq!(
            f.nodes
                .iter()
                .filter(|n| n.style == NodeStyle::Fold)
                .count(),
            2
        );
        let keep: HashSet<u32> = [1].into_iter().collect();
        p.scope = Some(&keep);
        let f = s.frame(&p);
        assert!(
            f.nodes
                .iter()
                .any(|n| n.ix == 1 && n.style == NodeStyle::Normal),
            "the area holding a note in scope is open"
        );
        assert_eq!(
            f.nodes
                .iter()
                .filter(|n| n.style == NodeStyle::FoldDim)
                .count(),
            1,
            "the other area stays a disc, dimmed"
        );
        assert!(f.nodes.iter().all(|n| n.style != NodeStyle::Fold));
    }

    #[test]
    fn every_ring_wears_its_area_name() {
        let mut s = ring(6, 0);
        s.areas.push(SArea {
            id: 0,
            label: "Sleep".into(),
            keywords: Vec::new(),
            size: 6,
            c: [0., 0.],
            r: 300.,
        });
        let f = s.frame(&params(1.));
        assert_eq!(f.rings.len(), 1, "the area is open at this zoom");
        let name = f
            .labels
            .iter()
            .find(|l| l.text == "Sleep")
            .expect("the ring is named");
        assert_eq!(name.style, LabelStyle::Area);
        // above the ring, centred on it
        assert!(name.p[1] < f.rings[0].0[1] - f.rings[0].1);
        assert_eq!(name.p[0], f.rings[0].0[0]);
    }

    #[test]
    fn hovering_a_note_fades_the_others_only() {
        let s = ring(6, 0);
        let keep: HashSet<u32> = [0, 1].into_iter().collect();
        let mut p = params(1.);
        p.hover = Some((&keep, 0.8));
        let f = s.frame(&p);
        assert_eq!((f.dim_t, f.dim_keep.len()), (0.8, 2));
        // no hover: nothing fades
        assert_eq!(s.frame(&params(1.)).dim_t, 0.);
    }

    /// A line is a card: a similar topic beside Linked or Agrees adds no line type and no
    /// count, and alone it is the line.
    #[test]
    fn a_line_says_what_its_card_says() {
        for (with, chips) in [
            (None, vec![Filter::Similar]),
            (Some(EdgeType::LinksTo), vec![Filter::Links]),
            (Some(EdgeType::Supports), vec![Filter::Links, Filter::Backs]),
            (Some(EdgeType::PullsAgainst), vec![Filter::Pulls]),
        ] {
            let mut g = GraphData::default();
            let a = g.add_note(NoteKey::new("a.md").unwrap(), "A", 1, 1, false);
            let b = g.add_note(NoteKey::new("b.md").unwrap(), "B", 1, 2, false);
            for ty in with.into_iter().chain([EdgeType::SimilarTo]) {
                g.add_edge(said_by(ty, a, b));
            }
            let s = build(&g);
            assert_eq!(s.edges.len(), 1);
            let counted: Vec<Filter> = Filter::ALL
                .into_iter()
                .filter(|f| s.filter_counts[*f as usize] == 1)
                .collect();
            assert_eq!(counted, chips, "{with:?}");
            assert_eq!(s.edges[0].rels.len(), 1, "{with:?}");
        }
    }

    #[test]
    fn merges_relations_between_two_notes_into_one_line() {
        let mut g = GraphData::default();
        let a = g.add_note(NoteKey::new("a.md").unwrap(), "A", 1, 1, false);
        let b = g.add_note(NoteKey::new("b.md").unwrap(), "B", 1, 2, false);
        for ty in [
            EdgeType::LinksTo,
            EdgeType::PullsAgainst,
            EdgeType::SimilarTo,
        ] {
            g.add_edge(said_by(ty, a, b));
        }
        let s = build(&g);
        assert_eq!(s.edges.len(), 1);
        // The pair is one of the tensions and nothing else, as the list has it.
        assert_eq!(s.filter_counts[Filter::Links as usize], 0);
        assert_eq!(s.filter_counts[Filter::Similar as usize], 0);
        assert_eq!(s.filter_counts[Filter::Pulls as usize], 1);
        assert_eq!(s.filter_counts[Filter::Tags as usize], 0);
        assert_eq!(
            s.edges[0].rels[0].0,
            EdgeType::PullsAgainst,
            "the strongest style leads"
        );
    }

    #[test]
    fn filters_hide_lines_and_fit_shows_everything() {
        let s = ring(40, 3);
        let mut p = params(1.);
        p.cam = s.fit([1000., 700.], 72.);
        assert_eq!(s.frame(&p).nodes.len(), 40);
        p.mask = ONLY_TENSIONS;
        assert!(s.frame(&p).edges.is_empty());
    }

    #[test]
    fn labels_do_not_overlap_or_leave_the_canvas() {
        let mut v = vec![
            DrawLabel {
                text: "Parking reform".into(),
                p: [100., 100.],
                style: LabelStyle::NoteBold,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "Parking mandates".into(),
                p: [110., 104.],
                style: LabelStyle::Note,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "Far away note".into(),
                p: [100., 200.],
                style: LabelStyle::Note,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "Runs off the right edge".into(),
                p: [300., 50.],
                style: LabelStyle::Note,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
        ];
        declutter(&mut v, 400., 400., &[], None);
        let names: Vec<&str> = v.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(names, ["Parking reform", "Far away note"]);
    }

    #[test]
    fn label_rects_never_touch_a_count_or_a_tile() {
        let mut labels = vec![
            DrawLabel {
                text: "52".into(),
                p: [120., 120.],
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "A long note that would sit on the badge".into(),
                p: [120., 120.],
                style: LabelStyle::Note,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
        ];
        let tile = [[108., 108., 132., 132.]];
        declutter(&mut labels, 390., 844., &tile, None);
        assert_eq!(labels.len(), 1, "the note label gives way");
        assert_eq!(labels[0].style, LabelStyle::Count);
    }

    #[test]
    fn count_badges_are_reserved_before_labels() {
        let mut labels = vec![
            DrawLabel {
                text: "Earlier area".into(),
                p: [100., 100.],
                style: LabelStyle::Area,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "3".into(),
                p: [104., 104.],
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
        ];
        declutter(&mut labels, 390., 844., &[], None);
        let count = labels
            .iter()
            .find(|l| l.style == LabelStyle::Count)
            .expect("the count stays");
        let rect = label_rect(count);
        assert!(
            labels
                .iter()
                .filter(|l| l.style != LabelStyle::Count)
                .all(|l| !rects_meet(label_rect(l), rect, 1.)),
            "no area name is kept on top of a count badge: {labels:?}"
        );
    }

    /// F03 at 800: no label draws under the first-open card — a plain label there drops, a
    /// scoped one hides too, and a badge on the card drops while clear labels survive.
    #[test]
    fn labels_hide_under_the_card() {
        let card = [0., 0., 352., 232.];
        let label = |text: &str, p: [f32; 2], style: LabelStyle, scoped: bool| DrawLabel {
            text: text.into(),
            p,
            style,
            scoped,
            alpha: 1.,
            node: None,
            excerpt: None,
            excerpt_alpha: 0.,
        };
        let mut labels = vec![
            label("Under the card", [40., 40.], LabelStyle::Note, false),
            label("Scoped under card", [60., 80.], LabelStyle::Note, true),
            label("9", [100., 100.], LabelStyle::Count, false),
            label("Clear of the card", [420., 60.], LabelStyle::Note, false),
        ];
        declutter(&mut labels, 800., 600., &[card], Some(card));
        let texts: Vec<&str> = labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Clear of the card"], "{texts:?}");
    }

    /// F03 at 800: colliding count badges declutter — the first stays, the pile drops.
    #[test]
    fn colliding_count_badges_drop() {
        let mut labels = vec![
            DrawLabel {
                text: "52".into(),
                p: [200., 200.],
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "31".into(),
                p: [206., 204.],
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
            DrawLabel {
                text: "7".into(),
                p: [400., 200.],
                style: LabelStyle::Count,
                scoped: false,
                alpha: 1.,
                node: None,
                excerpt: None,
                excerpt_alpha: 0.,
            },
        ];
        declutter(&mut labels, 800., 600., &[], None);
        let texts: Vec<&str> = labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["52", "7"], "{texts:?}");
    }

    #[test]
    fn a_block_is_nudged_inside_the_bounds() {
        let b = [0., 0., 100., 100.];
        assert_eq!(fit_block([80., 10., 120., 20.], b, &[]), Some(-20.));
        assert_eq!(fit_block([-5., 10., 30., 20.], b, &[]), Some(5.));
        assert_eq!(
            fit_block([10., 10., 30., 20.], b, &[[20., 12., 40., 22.]]),
            None
        );
    }

    #[test]
    fn scrolling_up_zooms_in_and_pinching_out_zooms_in() {
        assert!(Camera::wheel_factor(20., false) > 1.);
        assert!(Camera::wheel_factor(-20., false) < 1.);
        assert!(Camera::wheel_factor(20., true) > Camera::wheel_factor(20., false));
        assert!(Camera::pinch_factor(0.1) > 1. && Camera::pinch_factor(-0.1) < 1.);
        assert!(Camera::pinch_factor(-5.) >= 0.2 && Camera::pinch_factor(50.) <= 5.);
    }

    #[test]
    fn six_mouse_notches_zoom_about_one_point_eight_and_a_trackpad_zooms_smoothly() {
        let notch = Camera::WHEEL_NOTCH;
        let six = (0..6).fold(1., |z, _| z * Camera::wheel_factor(notch, false));
        assert!((1.6..2.0).contains(&six), "six notches: {six}");
        // forty trackpad events of 3 px are 1.2 notches: the same exponent, no jump
        let slow = (0..40).fold(1., |z, _| z * Camera::wheel_factor(3., false));
        assert!((1.05..1.3).contains(&slow), "trackpad: {slow}");
        assert!(Camera::wheel_factor(3., false) < 1.01);
        // a runaway delta is held at three notches
        assert_eq!(
            Camera::wheel_factor(1e6, false),
            Camera::wheel_factor(3. * notch, false)
        );
    }

    #[test]
    fn zoom_is_anchored_at_the_cursor_and_clamped() {
        let size = [1000., 700.];
        let cam = Camera {
            x: 10.,
            y: 20.,
            zoom: 1.,
        };
        let at = [200., 150.];
        let before = cam.to_world(at, size);
        let z = cam.zoom_at(Camera::wheel_factor(40., false), at, size);
        let after = z.to_world(at, size);
        assert!((before[0] - after[0]).abs() < 1e-3 && (before[1] - after[1]).abs() < 1e-3);
        assert_eq!(cam.zoom_at(1e6, at, size).zoom, Camera::MAX);
        assert_eq!(cam.zoom_at(1e-6, at, size).zoom, Camera::MIN);
    }

    /// 3 notes in a chain and 5 with no connection at all.
    fn with_loose() -> Scene {
        let mut g = GraphData::default();
        let mut pos = Vec::new();
        let ids: Vec<_> = (0..8)
            .map(|i| {
                let k = NoteKey::new(format!("n{i}.md")).unwrap();
                pos.push((k.clone(), [i as f32 * 10., 0.]));
                g.add_note(k, format!("Note {i}"), 10, i as u64, false)
            })
            .collect();
        for i in 0..2 {
            let id = EdgeId::derive(
                EdgeType::LinksTo,
                &format!("n{i}"),
                &format!("n{}", i + 1),
                "",
            );
            g.add_edge(Edge::new(
                EdgeType::LinksTo,
                ids[i],
                ids[i + 1],
                Origin::Authored,
                id,
            ));
        }
        Scene::build(
            &g,
            &cards_of(&g),
            &pos,
            &[],
            |_| None,
            &std::collections::HashMap::new(),
        )
    }

    /// The Graph has a note's title from its front matter; on screen it has the name its card has, and
    /// so has an area named after it. An area with a name of its own keeps that.
    #[test]
    fn a_note_and_its_area_have_the_name_of_the_card() {
        let mut g = GraphData::default();
        let mut pos = Vec::new();
        for (i, title) in ["Written", "Same", "Gone"].into_iter().enumerate() {
            let k = NoteKey::new(format!("n{i}.md")).unwrap();
            pos.push((k.clone(), [i as f32 * 10., 0.]));
            g.add_note(k, title.to_owned(), 10, i as u64, false);
        }
        let area = |id: u32, label: &str| AreaView {
            id: delu_graph::AreaId(id),
            label: label.into(),
            hub: NoteKey::new(format!("n{id}.md")).unwrap(),
            keywords: Vec::new(),
            size: 1,
        };
        let areas = [
            area(0, "Written"),
            area(1, "Named by hand"),
            area(2, "Gone"),
        ];
        let own = |k: &NoteKey| k.as_str()[1..2].parse().ok();
        let mut s = Scene::build(&g, &cards_of(&g), &pos, &areas, own, &HashMap::new());
        s.name_notes(&areas, |k| {
            (k.as_str() != "n2.md").then(|| k.title_hint().to_uppercase())
        });
        let titles: Vec<_> = s.nodes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["N0", "N1", "Gone"]);
        let labels: Vec<_> = s.areas.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["N0", "Named by hand", "Gone"]);
    }

    #[test]
    fn loose_notes_are_never_drawn_and_never_fitted() {
        let s = with_loose();
        assert_eq!((s.connected(), s.loose.len()), (3, 5));
        // fit frames the three connected notes (x 0 to 20), not the loose ones far to the right
        assert_eq!(s.bounds, [0., 0., 20., 0.]);
        let mut p = params(1.);
        p.cam = s.fit([1000., 700.], 72.);
        assert!(p.cam.zoom <= 1., "fit never passes 100 %");
        let f = s.frame(&p);
        assert_eq!(f.nodes.len(), 3);
        assert!(f.nodes.iter().all(|n| !s.nodes[n.ix as usize].loose));
    }

    /// Tag edges make the scope's tag sets (visible only, never a dismissed
    /// one, deduped), and the edit-day map lands on the nodes.
    #[test]
    fn tag_edges_and_edit_days_feed_the_scope() {
        let mut g = GraphData::default();
        let keys: Vec<NoteKey> = ["a.md", "b.md", "c.md"]
            .into_iter()
            .map(|p| NoteKey::new(p).unwrap())
            .collect();
        let ids: Vec<_> = keys
            .iter()
            .map(|k| g.add_note(k.clone(), k.as_str(), 1, 1, false))
            .collect();
        let cities = g.tag_node("cities");
        let parking = g.tag_node("parking");
        for (n, tag, id) in [
            (ids[0], cities, "a-cities"),
            (ids[1], cities, "b-cities"),
            (ids[0], cities, "a-cities-again"),
        ] {
            g.add_edge(Edge::new(
                EdgeType::Tagged,
                n,
                tag,
                Origin::Authored,
                EdgeId::derive(EdgeType::Tagged, id, "cities", ""),
            ));
        }
        let mut dismissed = Edge::new(
            EdgeType::Tagged,
            ids[2],
            parking,
            Origin::Authored,
            EdgeId::derive(EdgeType::Tagged, "c-parking", "parking", ""),
        );
        dismissed.status = delu_graph::Status::Dismissed;
        g.add_edge(dismissed);
        let days: HashMap<NoteKey, u32> = [(keys[0].clone(), 100), (keys[1].clone(), 90)]
            .into_iter()
            .collect();
        let s = Scene::build(&g, &cards_of(&g), &[], &[], |_| None, &days);
        assert_eq!(s.tag_notes.get("cities"), Some(&vec![0, 1]));
        assert!(
            !s.tag_notes.contains_key("parking"),
            "a dismissed tag stays out"
        );
        assert_eq!(
            (s.nodes[0].edited, s.nodes[1].edited, s.nodes[2].edited),
            (Some(100), Some(90), None)
        );
    }

    #[test]
    fn a_library_with_no_connection_has_nothing_to_fit() {
        let mut g = GraphData::default();
        for i in 0..3 {
            g.add_note(NoteKey::new(format!("n{i}.md")).unwrap(), "x", 1, i, false);
        }
        let s = Scene::build(
            &g,
            &cards_of(&g),
            &[],
            &[],
            |_| None,
            &std::collections::HashMap::new(),
        );
        assert_eq!((s.connected(), s.bounds), (0, [0.; 4]));
    }

    #[test]
    fn labels_are_capped() {
        let s = ring(500, 4);
        let mut p = params(1.);
        p.cam = s.fit([1000., 700.], 72.);
        p.cam.zoom = 2.;
        assert!(s.frame(&p).labels.len() <= MAX_LABELS);
    }

    /// Back into the Graph shows the same picture: every note at the same screen point, also when the
    /// layout came out at another scale or place in between.
    #[test]
    fn a_kept_camera_puts_every_note_where_it_was() {
        let size = [1000., 700.];
        let s = ring(30, 3);
        let cam = Camera {
            x: s.nodes[4].p[0],
            y: s.nodes[4].p[1],
            zoom: 2.03,
        };
        let kept = cam.to_rel(s.bounds);
        // the same layout: exactly the camera that left
        let same = Camera::from_rel(kept, s.bounds);
        for n in &s.nodes {
            let (a, b) = (cam.to_screen(n.p, size), same.to_screen(n.p, size));
            assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01);
        }
        // a layout that came out 1.7 times larger and shifted: the same picture
        let mut t = ring(30, 3);
        for n in &mut t.nodes {
            n.p = [n.p[0] * 1.7 + 40., n.p[1] * 1.7 - 25.];
        }
        t.bounds = [
            s.bounds[0] * 1.7 + 40.,
            s.bounds[1] * 1.7 - 25.,
            s.bounds[2] * 1.7 + 40.,
            s.bounds[3] * 1.7 - 25.,
        ];
        let moved = Camera::from_rel(kept, t.bounds);
        for (n, m) in s.nodes.iter().zip(&t.nodes) {
            let (a, b) = (cam.to_screen(n.p, size), moved.to_screen(m.p, size));
            assert!(
                (a[0] - b[0]).abs() < 0.05 && (a[1] - b[1]).abs() < 0.05,
                "{a:?} {b:?}"
            );
        }
    }

    /// The strip's "lines drawn" counts what the chips leave visible, not every line of the scene.
    #[test]
    fn lines_visible_follow_the_chips() {
        let s = ring(10, 2);
        assert_eq!(s.lines_visible(ALL_ON), s.edges.len());
        assert_eq!(s.lines_visible(0), 0);
        assert_eq!(
            s.lines_visible(ONLY_TENSIONS),
            0,
            "no tensions in a ring of links"
        );
    }

    #[test]
    fn hit_tests_find_the_nearest_note() {
        let s = ring(10, 2);
        let mut p = params(1.);
        p.cam = s.fit([1000., 700.], 72.);
        let f = s.frame(&p);
        let n = &f.nodes[3];
        assert_eq!(hit_node(&f, [n.p[0] + 2., n.p[1]], 8.), Some(n.ix));
        assert_eq!(hit_node(&f, [-500., -500.], 8.), None);
    }

    /// Show in graph: the note stands in the middle of the room there is, and the note nearest to it
    /// clear of it, near or far as they are in the layout.
    #[test]
    fn around_a_note_the_nearest_ones_stand_apart() {
        let (size, usable) = ([1100., 700.], [410., 46., 1054., 654.]);
        for by in [1., 0.2] {
            let mut s = ring(12, 2);
            for n in &mut s.nodes {
                n.p = n.p.map(|v| v * by);
            }
            let cam = s.around(3, size, usable);
            assert!((NOTE_ZOOM + STAGE_BAND..=APART_MAX).contains(&cam.zoom));
            let on = |n: usize| {
                let p = s.nodes[n].p;
                [
                    (p[0] - cam.x) * cam.zoom + size[0] / 2.,
                    (p[1] - cam.y) * cam.zoom + size[1] / 2.,
                ]
            };
            let me = on(3);
            assert!(
                (me[0] - 732.).abs() < 1. && (me[1] - 350.).abs() < 1.,
                "{me:?}"
            );
            let near = (0..12)
                .filter(|i| *i != 3)
                .map(|i| (on(i)[0] - me[0]).hypot(on(i)[1] - me[1]))
                .fold(f32::INFINITY, f32::min);
            assert!(near >= APART - 1. || cam.zoom == APART_MAX, "{near}");
        }
    }

    /// The sign of a short line would lie on the note picked: the line shows without it.
    #[test]
    fn a_sign_never_covers_the_note_picked() {
        for (far, signed) in [(30., false), (120., true)] {
            let mut f = Frame::default();
            f.nodes.push(DrawNode {
                ix: 0,
                p: [100., 100.],
                r: 6.,
                style: NodeStyle::Current,
            });
            let (a, b) = ([100., 100.], [100. + far, 100.]);
            f.edges.push(DrawEdge {
                a,
                b,
                style: EdgeStyle::Supports,
                arrow: false,
                tile: Some(Tile::Equal),
                count: 1,
                src: None,
                vis: true,
                mark: between(a, 0., b, 0.),
            });
            f.clear_picked();
            assert_eq!(f.edges[0].tile.is_some(), signed);
        }
    }

    /// The note picked has its name, whatever stands beside it: the name goes to the other side of the
    /// dot, and an area's name gives way to it.
    #[test]
    fn the_note_picked_always_has_its_name() {
        let mut s = ring(6, 0);
        s.nodes[0].p = [0., 0.];
        s.areas.push(SArea {
            id: 0,
            label: "The bench test".into(),
            keywords: Vec::new(),
            size: 6,
            c: [30., 40.],
            r: 40.,
        });
        let mut p = params(1.);
        p.selected = Some(0);
        let name = |f: &Frame| {
            let l = f.labels.iter().find(|l| l.node == Some(0));
            l.map(label_rect).expect("it has its name")
        };
        let right = name(&s.frame(&p));
        assert!(right[0] > 500. && right[0] < 520., "{right:?}");

        // something lies where the name would be
        p.card = Some([505., 330., 700., 370.]);
        let left = name(&s.frame(&p));
        assert!(left[2] < 500. && left[2] > 475., "{left:?}");
        assert_eq!((left[1], left[3]), (right[1], right[3]));
    }

    /// Where the name of the note picked goes, with signs of lines and its ideas round it: always on
    /// the level of its dot. A sign gives way only when both sides have one.
    #[test]
    fn the_name_picked_stays_beside_its_dot() {
        let name = |signs: &[f32], ideas: &[f32]| {
            let mut f = Frame::default();
            let p = [400., 100.];
            f.nodes.push(DrawNode {
                ix: 0,
                p,
                r: 6.,
                style: NodeStyle::Current,
            });
            let mut taken = Vec::new();
            for x in signs {
                f.edges.push(DrawEdge {
                    a: p,
                    b: [p[0] + 2. * x, p[1]],
                    style: EdgeStyle::Supports,
                    arrow: false,
                    tile: Some(Tile::Equal),
                    count: 1,
                    src: None,
                    vis: true,
                    mark: [p[0] + x, p[1]],
                });
                taken.push(sign_rect([p[0] + x, p[1]]));
            }
            for x in ideas {
                let at = [p[0] + x, p[1]];
                f.ideas.push(DrawIdea {
                    note: 0,
                    id: delu_graph::IdeaId::derive(&NoteKey::new("n.md").unwrap(), 7, 0),
                    p: at,
                    r: 3.,
                    style: IdeaStyle::Normal,
                    alpha: 1.,
                });
                taken.push([at[0] - 5., at[1] - 5., at[0] + 5., at[1] + 5.]);
            }
            let mut l = DrawLabel {
                text: "The bench test".into(),
                p: [411., 100.],
                style: LabelStyle::NoteBold,
                scoped: true,
                alpha: 1.,
                node: Some(0),
                excerpt: None,
                excerpt_alpha: 0.,
            };
            f.name_picked(&mut l, &mut taken, signs.len(), [800., 200.]);
            let r = label_rect(&l);
            assert!(!taken.iter().any(|t| rects_meet(r, *t, 3.)));
            let left = f.edges.iter().filter(|e| e.tile.is_some()).count();
            assert_eq!(taken.len(), left + ideas.len());
            ([(r[0] - p[0]).round(), (r[2] - p[0]).round()], left)
        };
        assert_eq!(name(&[], &[]).0[0], 11.);
        let ([_, right], left) = name(&[30.], &[]);
        assert_eq!((right, left), (-11., 1), "the other side is free");
        assert_eq!(name(&[30., -30.], &[]).0[0], 11.);
        assert_eq!(name(&[30., -30.], &[]).1, 1, "one sign gave way");
        let ([from, _], _) = name(&[], &[-37., 37.]);
        assert_eq!(from, 47., "outside the ring");
    }

    /// F03: fitting into the rect right of the first-open card keeps every node's screen
    /// point inside that rect — no label starts under the card.
    #[test]
    fn fit_in_keeps_every_note_out_of_the_card_rect() {
        let s = ring(12, 2);
        let size = [1100., 700.];
        let usable = [364., 232., size[0] - 16., size[1] - 16.];
        let cam = s.fit_in(size, usable);
        let to_screen = |w: [f32; 2]| -> [f32; 2] {
            [
                (w[0] - cam.x) * cam.zoom + size[0] / 2.,
                (w[1] - cam.y) * cam.zoom + size[1] / 2.,
            ]
        };
        for (ix, n) in s.nodes.iter().enumerate() {
            if n.loose {
                continue;
            }
            let p = to_screen(n.p);
            assert!(
                p[0] >= usable[0] - 0.5 && p[1] >= usable[1] - 0.5,
                "note {ix} at {p:?} intrudes on the card rect {usable:?}"
            );
            assert!(
                p[0] <= usable[2] + 0.5 && p[1] <= usable[3] + 0.5,
                "note {ix} at {p:?} leaves the usable rect {usable:?}"
            );
        }
    }

    /// The canvas builds a frame on every pan and zoom: it holds what is on screen, not the
    /// whole library.
    #[test]
    fn a_zoomed_in_frame_holds_only_what_is_on_screen() {
        let s = ring(2000, 2);
        let mut p = params(4.);
        [p.cam.x, p.cam.y] = s.nodes[0].p;
        let f = s.frame(&p);
        let [w, h] = p.size;
        assert!(!f.nodes.is_empty() && !f.edges.is_empty());
        assert!(f.nodes.len() < s.nodes.len() / 4, "{}", f.nodes.len());
        assert!(f.edges.len() < s.edges.len() / 4, "{}", f.edges.len());
        for n in &f.nodes {
            let [x, y] = n.p;
            assert!(
                x > -40. && y > -40. && x < w + 40. && y < h + 40.,
                "{x} {y}"
            );
        }
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let c = Camera {
            x: 10.,
            y: 20.,
            zoom: 1.5,
        };
        let size = [800., 600.];
        let at = [123., 456.];
        let before = c.to_world(at, size);
        let after = c.zoom_at(1.7, at, size).to_world(at, size);
        assert!((before[0] - after[0]).abs() < 1e-3 && (before[1] - after[1]).abs() < 1e-3);
    }

    /// A hub with `n - 1` leaves, on a circle: enough notes that the semantic stages apply.
    fn star(n: usize) -> Scene {
        let mut g = GraphData::default();
        let mut pos = Vec::new();
        let ids: Vec<_> = (0..n)
            .map(|i| {
                let k = NoteKey::new(format!("n{i}.md")).unwrap();
                let a = i as f32 / (n - 1) as f32 * std::f32::consts::TAU;
                let r = if i == 0 { 0. } else { 400. };
                pos.push((k.clone(), [a.cos() * r, a.sin() * r]));
                g.add_note(k, format!("Note {i}"), 10, i as u64, false)
            })
            .collect();
        for i in 1..n {
            let id = EdgeId::derive(EdgeType::LinksTo, "n0", &format!("n{i}"), "");
            g.add_edge(Edge::new(
                EdgeType::LinksTo,
                ids[0],
                ids[i],
                Origin::Authored,
                id,
            ));
        }
        Scene::build(
            &g,
            &cards_of(&g),
            &pos,
            &[],
            |_| None,
            &std::collections::HashMap::new(),
        )
    }

    /// G5: below its threshold nothing is named, then hubs arrive at HUB_ZOOM, then every note at NOTE_ZOOM; the
    /// leaves between the two are faint small dots and their lines are faint rules.
    #[test]
    fn semantic_zoom_names_hubs_then_every_note() {
        let s = star(30);
        let mut p = params(1.);
        p.cam = Camera {
            x: 0.,
            y: 0.,
            zoom: 0.30,
        };
        let f = s.frame(&p);
        assert!(f.labels.is_empty(), "{:?}", f.labels);
        assert_eq!(f.nodes.len(), 30, "the dots stay, they only thin");
        let leaf = f.nodes.iter().find(|n| n.ix == 1).unwrap();
        assert_eq!(leaf.style, NodeStyle::Dim);
        assert!(leaf.r <= 2.5, "a leaf thins to a small dot: {}", leaf.r);
        assert!(
            f.nodes
                .iter()
                .any(|n| n.ix == 0 && n.style == NodeStyle::Normal),
            "the hub keeps its ink"
        );
        assert!(f.edges.iter().all(|e| e.style == EdgeStyle::Dim));

        p.cam.zoom = 0.50;
        let f = s.frame(&p);
        let hub = f
            .labels
            .iter()
            .find(|l| l.text == "Note 0")
            .expect("the hub is named first");
        assert!(
            hub.alpha > 0. && hub.alpha < 1.,
            "the hub fades in at its threshold: {}",
            hub.alpha
        );
        assert!(!f.labels.iter().any(|l| l.text == "Note 1"));

        p.cam.zoom = NOTE_ZOOM + STAGE_BAND;
        let f = s.frame(&p);
        let notes: Vec<&DrawLabel> = f
            .labels
            .iter()
            .filter(|l| l.text.starts_with("Note "))
            .collect();
        assert!(notes.len() > 1, "{notes:?}");
        assert!(notes.iter().all(|l| l.alpha == 1.), "{notes:?}");
        let leaf = f.nodes.iter().find(|n| n.ix == 1).unwrap();
        assert_eq!(leaf.style, NodeStyle::Normal);
        assert!(leaf.r > 2.5, "the leaf grows back: {}", leaf.r);
        assert!(f.edges.iter().any(|e| e.style != EdgeStyle::Dim));
    }

    /// G5: at rest the depth planes are zero; in motion the notes stay put, the lines sit behind and the labels in
    /// front, each by at most the parallax cap.
    #[test]
    fn depth_planes_move_lines_and_labels_but_never_the_notes() {
        let s = ring(6, 0);
        let mut p = params(0.6);
        let rest = s.frame(&p);
        p.depth = Depth {
            anchor: [500., 350.],
            zoom: 0.25,
            pan: [20., -8.],
        };
        let moving = s.frame(&p);
        assert_eq!(
            rest.nodes.iter().map(|n| (n.ix, n.p)).collect::<Vec<_>>(),
            moving.nodes.iter().map(|n| (n.ix, n.p)).collect::<Vec<_>>()
        );
        assert!(moving.labels.iter().any(|l| {
            let was = rest.labels.iter().find(|r| r.text == l.text).unwrap();
            let d = (l.p[0] - was.p[0]).hypot(l.p[1] - was.p[1]);
            d > 0. && d <= crate::design::motion::GRAPH_PARALLAX * 2.
        }));
        assert!(rest.labels.iter().any(|r| {
            moving
                .labels
                .iter()
                .any(|l| (l.p[0] - r.p[0]).abs() > 0.1 || (l.p[1] - r.p[1]).abs() > 0.1)
        }));
        assert_ne!(rest.edges[0].a, moving.edges[0].a);
        // the note plane never moves, and the cap holds on both axes
        assert_eq!(p.depth.offset(1., [0., 0.]), [0., 0.]);
        let far = p.depth.offset(1.06, [4000., -4000.]);
        assert!(far[0].abs() <= crate::design::motion::GRAPH_PARALLAX);
        assert!(far[1].abs() <= crate::design::motion::GRAPH_PARALLAX);
        assert!(Depth::default().is_zero());
    }

    /// A ring scaled to a quarter radius, so zoom 2 still frames it in `params`' canvas.
    fn ring_close(n: usize, chords: usize) -> Scene {
        let mut s = ring(n, chords);
        for node in &mut s.nodes {
            node.p = [node.p[0] * 0.25, node.p[1] * 0.25];
        }
        s
    }

    fn excerpt_ready(nodes: &[u32], fade: f32) -> HashMap<u32, ExcerptReady> {
        nodes
            .iter()
            .map(|&n| {
                (
                    n,
                    ExcerptReady {
                        lines: std::rc::Rc::new([
                            "the first line of it".to_owned(),
                            "and the second line".to_owned(),
                        ]),
                        fade,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn excerpts_appear_past_the_close_zoom() {
        let s = ring_close(6, 0);
        let ready = excerpt_ready(&[0, 1, 2, 3, 4, 5], 1.);
        let none: HashSet<u32> = HashSet::new();
        let mut p = params(1.);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: None,
        });
        let f = s.frame(&p);
        assert!(
            !f.labels.iter().any(|l| l.style == LabelStyle::Excerpt),
            "under 1.6, as today"
        );
        assert!(f.excerpt_wants.is_empty());
        p.cam.zoom = 2.;
        let f = s.frame(&p);
        let lines: Vec<&DrawLabel> = f
            .labels
            .iter()
            .filter(|l| l.style == LabelStyle::Excerpt)
            .collect();
        assert!(
            !lines.is_empty(),
            "two lines under a placed label: {:?}",
            f.labels
        );
        assert!(lines.iter().all(|l| l.alpha == 1.));
        assert!(!f.excerpt_wants.is_empty() && f.excerpt_wants.len() <= MAX_EXCERPTS);
        assert!(
            f.labels
                .iter()
                .any(|l| l.excerpt.is_some() && l.excerpt_alpha == 1.),
            "the note label points at its excerpt"
        );
    }

    #[test]
    fn excerpt_alpha_follows_the_stage_band() {
        let s = ring_close(6, 0);
        let ready = excerpt_ready(&[0, 1, 2, 3, 4, 5], 1.);
        let none: HashSet<u32> = HashSet::new();
        let mut p = params(EXCERPT_ZOOM);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: None,
        });
        let at = |p: &Params<'_>| {
            s.frame(p)
                .labels
                .iter()
                .filter(|l| l.style == LabelStyle::Excerpt)
                .map(|l| l.alpha)
                .collect::<Vec<_>>()
        };
        assert!(
            at(&p).iter().all(|a| *a == 0.),
            "at the threshold, nothing yet"
        );
        p.cam.zoom = EXCERPT_ZOOM + STAGE_BAND / 2.;
        let mid = at(&p);
        assert!(
            !mid.is_empty() && mid.iter().all(|a| *a > 0. && *a < 1.),
            "{mid:?}"
        );
        p.cam.zoom = EXCERPT_ZOOM + STAGE_BAND;
        assert!(at(&p).iter().all(|a| *a == 1.));
        // A late arrival's own fade multiplies the band.
        let ready = excerpt_ready(&[0, 1, 2, 3, 4, 5], 0.5);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: None,
        });
        assert!(at(&p).iter().all(|a| *a == 0.5));
    }

    fn card_params(zoom: f32, target: Option<u32>) -> Params<'static> {
        let mut p = params(zoom);
        p.zoom_card = Some(CardParams {
            target,
            focus: [500., 350.],
            page_dy: 0.,
            idea: None,
        });
        p
    }

    #[test]
    fn no_card_at_or_below_page_zoom() {
        let s = ring_close(6, 0);
        for z in [1., PAGE_ZOOM] {
            assert!(
                s.frame(&card_params(z, None)).card.is_none(),
                "zoom {z} draws no card"
            );
        }
    }

    #[test]
    fn the_card_opens_over_the_nearest_note_and_grows_to_the_page() {
        let s = ring(6, 0);
        let at = |zoom: f32| {
            let mut p = card_params(zoom, None);
            // Node 0 sits at (400, 0): centre it.
            p.cam = Camera {
                x: 400.,
                y: 0.,
                zoom,
            };
            s.frame(&p)
        };
        let c5 = at(5.).card.expect("a card past PAGE_ZOOM");
        assert_eq!(c5.node, 0, "the note at the focus opens");
        let w5 = c5.rect[2] - c5.rect[0];
        let c8 = at(8.).card.expect("a card at 8");
        let w8 = c8.rect[2] - c8.rect[0];
        assert!(w8 > w5, "the card grows with the zoom: {w5} -> {w8}");
        assert_eq!(c8.morph, 1., "the dot has finished opening by MORPH_ZOOM");
        let c12 = at(LAND_ZOOM).card.expect("a card at landing zoom");
        assert!(
            (c12.rect[0]).abs() < 0.5
                && (c12.rect[1]).abs() < 0.5
                && (c12.rect[2] - 1000.).abs() < 0.5
                && (c12.rect[3] - 700.).abs() < 0.5,
            "at LAND_ZOOM the card is the whole page: {:?}",
            c12.rect
        );
    }

    #[test]
    fn the_card_stays_with_its_sticky_note() {
        let s = ring(6, 0);
        let mut p = card_params(8., Some(3));
        p.cam = Camera {
            x: 400.,
            y: 0.,
            zoom: 8.,
        };
        assert_eq!(
            s.frame(&p).card.expect("a card").node,
            3,
            "the sticky target wins over the nearest note"
        );
    }

    #[test]
    fn the_targets_label_fades_as_the_dot_opens() {
        let s = ring(6, 0);
        let label_at = |zoom: f32| {
            let mut p = card_params(zoom, None);
            p.cam = Camera {
                x: 400.,
                y: 0.,
                zoom,
            };
            let f = s.frame(&p);
            f.labels
                .iter()
                .find(|l| l.node == Some(0))
                .map_or(0., |l| l.alpha)
        };
        assert_eq!(label_at(4.3), 1., "early in the morph the label stands");
        assert_eq!(label_at(5.5), 0., "by morph .79 the label is gone");
    }

    #[test]
    fn the_card_text_fade_follows_the_mockup_fade() {
        let s = ring(6, 0);
        let fade_at = |zoom: f32| {
            let mut p = card_params(zoom, None);
            p.cam = Camera {
                x: 400.,
                y: 0.,
                zoom,
            };
            s.frame(&p).card.expect("a card").text_fade
        };
        assert_eq!(fade_at(4.3), 1., "before the fade window the veil is full");
        let mid = fade_at(5.);
        assert!(
            mid > 0.2 && mid < 0.32,
            "mid-fade at morph .55 the veil is mostly lifted: {mid}"
        );
        assert_eq!(fade_at(6.), 0., "from morph .65 the veil is gone");
        assert_eq!(fade_at(8.), 0.);
    }

    #[test]
    fn the_card_page_rect_sits_under_the_chips_row() {
        let s = ring(6, 0);
        let mut p = card_params(LAND_ZOOM, None);
        p.cam = Camera {
            x: 400.,
            y: 0.,
            zoom: LAND_ZOOM,
        };
        p.zoom_card.as_mut().expect("card params").page_dy = -36.;
        let c = s.frame(&p).card.expect("a card at landing zoom");
        assert!(
            (c.rect[0]).abs() < 0.5
                && (c.rect[1] + 36.).abs() < 0.5
                && (c.rect[2] - 1000.).abs() < 0.5
                && (c.rect[3] - 700.).abs() < 0.5,
            "at scale 1 the card is the editor pane, chips row included: {:?}",
            c.rect
        );
    }
    #[test]

    fn no_more_than_twelve_excerpts() {
        let s = ring_close(30, 1);
        let ready = excerpt_ready(&(0..30).collect::<Vec<_>>(), 1.);
        let none: HashSet<u32> = HashSet::new();
        let mut p = params(2.);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: None,
        });
        let f = s.frame(&p);
        assert!(
            f.excerpt_wants.len() <= MAX_EXCERPTS,
            "{:?}",
            f.excerpt_wants
        );
        let placed = f.labels.iter().filter(|l| l.excerpt.is_some()).count();
        assert_eq!(placed, f.excerpt_wants.len());
        assert!(placed <= MAX_EXCERPTS);
    }

    #[test]
    fn an_excerpt_never_overlaps_a_label() {
        let mut s = ring(12, 0);
        // A tight column: excerpt boxes would run into the labels below them.
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.p = [100. + (i % 2) as f32 * 260., 80. + i as f32 * 34.];
        }
        let ready = excerpt_ready(&(0..12).collect::<Vec<_>>(), 1.);
        let none: HashSet<u32> = HashSet::new();
        let mut p = params(2.);
        p.size = [700., 700.];
        p.cam = Camera {
            x: 230.,
            y: 260.,
            zoom: 1.,
        };
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: None,
        });
        // The camera above is in world units after `to_screen`; rebuild at the zoom the
        // pass gates on by framing through `frame` at zoom 2 centred on the column.
        p.cam.zoom = 2.;
        p.cam.x = 115.;
        p.cam.y = 130.;
        let f = s.frame(&p);
        assert!(
            f.labels.iter().any(|l| l.style == LabelStyle::Excerpt),
            "some excerpts fit: {:?}",
            f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
        );
        // Reserved boxes: excerpt labels at their lines, every other label at its rect.
        let rects: Vec<[f32; 4]> = f
            .labels
            .iter()
            .filter(|l| l.style != LabelStyle::Count)
            .map(label_rect)
            .collect();
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!rects_meet(*a, *b, 0.), "{a:?} meets {b:?}");
            }
        }
    }

    #[test]
    fn the_selected_note_gets_its_excerpt_first() {
        let mut s = ring(8, 0);
        for (i, n) in s.nodes.iter_mut().enumerate() {
            n.p = [0., i as f32 * 30.];
        }
        let ready = excerpt_ready(&(0..8).collect::<Vec<_>>(), 1.);
        let none: HashSet<u32> = HashSet::new();
        let mut p = params(2.);
        p.size = [600., 500.];
        p.cam = Camera {
            x: 0.,
            y: 120.,
            zoom: 2.,
        };
        p.selected = Some(7);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &none,
            hover: Some(6),
        });
        let f = s.frame(&p);
        assert_eq!(f.excerpt_wants.first(), Some(&7), "{:?}", f.excerpt_wants);
        assert_eq!(f.excerpt_wants.get(1), Some(&6), "then the hovered note");
    }

    #[test]
    fn an_unavailable_note_frees_its_excerpt_slot() {
        let s = ring_close(6, 0);
        let ready = HashMap::new();
        let unavail: HashSet<u32> = [0].into_iter().collect();
        let mut p = params(2.);
        p.selected = Some(0);
        p.excerpts = Some(ExcerptParams {
            ready: &ready,
            unavailable: &unavail,
            hover: None,
        });
        let f = s.frame(&p);
        assert!(!f.excerpt_wants.contains(&0), "{:?}", f.excerpt_wants);
        assert!(
            !f.excerpt_wants.is_empty(),
            "the next candidate takes the slot"
        );
        assert!(
            !f.labels.iter().any(|l| l.style == LabelStyle::Excerpt),
            "pending excerpts draw nothing yet"
        );
    }

    fn idea_scene() -> (Scene, Vec<delu_graph::IdeaId>) {
        let mut g = GraphData::default();
        let mut pos = Vec::new();
        let mut ids = Vec::new();
        for i in 0..2 {
            let k = NoteKey::new(format!("n{i}.md")).unwrap();
            pos.push((k.clone(), [i as f32 * 300., 0.]));
            ids.push(g.add_note(k, format!("Note {i}"), 10, i as u64, false));
        }
        let mut idea_ids = Vec::new();
        for (ni, note) in ids.iter().enumerate() {
            for j in 0..5u64 {
                let key = NoteKey::new(format!("n{ni}.md")).unwrap();
                let id = delu_graph::IdeaId::derive(&key, 100 + j, 0);
                idea_ids.push(id.clone());
                let start = u32::try_from(j * 20).unwrap_or(0);
                g.add_idea(delu_graph::IdeaNode::new(
                    id,
                    *note,
                    start..start + 10,
                    100 + j,
                    u32::MAX,
                    false,
                ));
            }
        }
        g.add_edge(Edge::new(
            EdgeType::LinksTo,
            ids[0],
            ids[1],
            Origin::Authored,
            EdgeId::derive(EdgeType::LinksTo, "n0", "n1", ""),
        ));
        (
            Scene::build(
                &g,
                &cards_of(&g),
                &pos,
                &[],
                |_| None,
                &std::collections::HashMap::new(),
            ),
            idea_ids,
        )
    }

    fn idea_params<'a>(sel: Option<delu_graph::IdeaId>, max_discs: usize) -> IdeaParams<'a> {
        IdeaParams {
            text_of: &|_| None,
            selected: sel,
            max_expanded: 4,
            max_discs,
            max_labels: 12,
            max_edges: 256,
        }
    }

    #[test]
    fn expanded_note_draws_its_ring_within_caps_and_a_chip() {
        let (s, idea_ids) = idea_scene();
        let mut p = params(1.0);
        p.selected = Some(0);
        p.ideas = Some(idea_params(None, 96));
        assert!(s.frame(&p).ideas.is_empty(), "below 1.6 nothing");
        let mut p = params(2.0);
        p.selected = Some(0);
        p.ideas = Some(idea_params(None, 2));
        let f = s.frame(&p);
        assert_eq!(f.ideas.len(), 2, "cap bounds discs");
        assert!(f.ideas.iter().all(|i| i.note == 0));
        assert!(
            f.labels.iter().any(|l| l.text == "+3 more"),
            "chip counts the rest: {:?}",
            f.labels.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
        );
        // Reading-order angles (review S6-2): with the 4th idea selected it draws
        // first by priority but sits at its reading position (216 degrees round
        // from the top: lower-left), not in the first slot.
        let mut p = params(2.0);
        p.selected = Some(0);
        p.ideas = Some(idea_params(Some(idea_ids[3].clone()), 2));
        let f = s.frame(&p);
        let d3 = f
            .ideas
            .iter()
            .find(|i| i.id == idea_ids[3])
            .expect("selected idea drawn");
        assert!(
            d3.p[0] < 500. && d3.p[1] > 350.,
            "idea 3 sits at its reading angle (lower-left): {:?}",
            d3.p
        );
        let d0 = f
            .ideas
            .iter()
            .find(|i| i.id == idea_ids[0])
            .expect("first idea drawn");
        assert!(d0.p[1] < 350., "idea 0 sits at the top: {:?}", d0.p);
        let mut p = params(2.0);
        p.selected = Some(0);
        assert!(
            s.frame(&p).ideas.is_empty(),
            "collapsed draws today's picture"
        );
    }

    #[test]
    fn selected_idea_is_drawn_selected_with_its_label_first() {
        let (s, idea_ids) = {
            let mut g = GraphData::default();
            let k0 = NoteKey::new("n0.md").unwrap();
            let k1 = NoteKey::new("n1.md").unwrap();
            let n0 = g.add_note(k0.clone(), "Note 0", 10, 0, false);
            let n1 = g.add_note(k1.clone(), "Note 1", 10, 1, false);
            g.add_edge(Edge::new(
                EdgeType::LinksTo,
                n0,
                n1,
                Origin::Authored,
                EdgeId::derive(EdgeType::LinksTo, "n0", "n1", ""),
            ));
            let id = delu_graph::IdeaId::derive(&k0, 7, 0);
            g.add_idea(delu_graph::IdeaNode::new(
                id.clone(),
                n0,
                0..44,
                7,
                u32::MAX,
                false,
            ));
            let pos = vec![(k0, [0., 0.]), (k1, [300., 0.])];
            (
                Scene::build(
                    &g,
                    &cards_of(&g),
                    &pos,
                    &[],
                    |_| None,
                    &std::collections::HashMap::new(),
                ),
                vec![id],
            )
        };
        let text = "First idea sentence with enough words here. Second idea follows it now.";
        let text_of = |_: &NoteKey| Some(text.to_owned());
        let mut p = params(2.0);
        p.selected = Some(0);
        p.ideas = Some(IdeaParams {
            text_of: &text_of,
            selected: Some(idea_ids[0].clone()),
            max_expanded: 4,
            max_discs: 96,
            max_labels: 12,
            max_edges: 256,
        });
        let f = s.frame(&p);
        let sel = f
            .ideas
            .iter()
            .find(|i| i.id == idea_ids[0])
            .expect("selected idea drawn");
        assert_eq!(sel.style, IdeaStyle::Selected);
        let first_idea_label = f
            .labels
            .iter()
            .find(|l| l.style == LabelStyle::Idea)
            .expect("idea label placed");
        assert!(
            first_idea_label.text.starts_with("First idea sentence"),
            "label derived from the note text: {}",
            first_idea_label.text
        );
    }
    #[test]
    fn zoom_card_targets_the_idea_under_the_focus() {
        let (s, idea_ids) = idea_scene();
        let mut p = params(8.0);
        p.selected = Some(0);
        p.ideas = Some(idea_params(None, 96));
        let ring_r = 6. + 14. + 6. * 5f32.sqrt();
        p.zoom_card = Some(CardParams {
            target: None,
            focus: [500., 350. - ring_r],
            page_dy: 0.,
            idea: None,
        });
        let f = s.frame(&p);
        let card = f.card.expect("card past PAGE_ZOOM");
        assert_eq!(card.node, 0);
        assert_eq!(
            card.idea.as_ref().map(|(id, _)| id.clone()),
            Some(idea_ids[0].clone()),
            "the disc under the focus is the card's idea"
        );
        let mut p = params(8.0);
        p.selected = Some(0);
        p.ideas = Some(idea_params(None, 96));
        p.zoom_card = Some(CardParams {
            target: None,
            focus: [500., 350.],
            page_dy: 0.,
            idea: Some(idea_ids[0].clone()),
        });
        let f = s.frame(&p);
        assert_eq!(
            f.card
                .expect("card")
                .idea
                .as_ref()
                .map(|(id, _)| id.clone()),
            Some(idea_ids[0].clone()),
            "the latched idea stays the target even with the focus back on the note (S7-2)"
        );
    }
}
