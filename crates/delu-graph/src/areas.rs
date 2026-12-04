//! Areas: clusters of notes that connect to each other more than to the rest, named in the
//! user's own words.

use crate::label::{c_tf_idf, hub_of};
use crate::{
    AreaId, EdgeType, GraphData, LeidenConfig, NodeId, NoteTexts, Status, WeightedGraph, leiden,
};
use std::collections::{BTreeMap, HashMap};

/// Settings for finding areas.
#[derive(Debug, Clone, PartialEq)]
pub struct AreaConfig {
    /// Leiden resolution.
    pub resolution: f64,
    /// Seed for Leiden, an input so results are reproducible.
    pub seed: u64,
    /// Libraries with fewer notes than this have no areas.
    pub min_notes: usize,
    /// Clusters smaller than this are not areas; their notes stay unassigned.
    pub min_area_size: usize,
    /// Weight of a shared tag.
    pub tag_weight: f64,
    /// Tags on more than this share of notes say too little to group by and are ignored.
    pub max_tag_share: f64,
    /// Keywords kept per area.
    pub keywords: usize,
    /// Notes sampled per area to name it (the best connected ones).
    pub label_notes: usize,
    /// Characters taken from the start of each sampled note.
    pub label_chars: usize,
    /// When at least this share of an area's notes sit in one folder, the folder's name is the area's name.
    pub folder_share: f32,
    /// Weight of two notes sharing a folder: a library that keeps its notes in folders gets areas that follow them.
    pub folder_weight: f64,
}

impl Default for AreaConfig {
    fn default() -> Self {
        Self {
            resolution: 1.0,
            seed: 1,
            min_notes: 12,
            min_area_size: 3,
            tag_weight: 0.3,
            max_tag_share: 0.05,
            keywords: 3,
            label_notes: 20,
            label_chars: 1_000,
            folder_share: 0.4,
            folder_weight: 0.3,
        }
    }
}

/// One area.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Area {
    /// Its number: 0 is the largest.
    pub id: AreaId,
    /// The most central note (highest `PageRank` among the area's notes).
    pub hub: NodeId,
    /// The area's name: the folder most of its notes sit in, else the hub note's title.
    pub label: String,
    /// Up to three keywords from the area's own text, never repeating the label.
    pub keywords: Vec<String>,
    /// The notes, in node order.
    pub members: Vec<NodeId>,
}

/// The result of [`detect_areas`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Areas {
    /// The areas, largest first.
    pub areas: Vec<Area>,
    /// The area of each note that has one.
    pub of_note: HashMap<NodeId, AreaId>,
    /// Notes that belong to no area (too small a cluster, or too few notes to cluster).
    pub unassigned: Vec<NodeId>,
}

/// How strongly an edge ties two notes together for clustering. Contradictions, proposals and
/// dismissed edges do not.
fn cohesion(e: &crate::Edge) -> f64 {
    if !matches!(e.status, Status::Live | Status::Confirmed) {
        return 0.0;
    }
    match e.ty {
        EdgeType::LinksTo
        | EdgeType::Embeds
        | EdgeType::RelatesTo
        | EdgeType::Supports
        | EdgeType::ExpandsOn => 1.0,
        EdgeType::SimilarTo => {
            f64::from(e.similarity.map_or(e.weight.get(), |s| s.csls)).clamp(0.05, 1.0)
        }
        EdgeType::SameQuestion | EdgeType::Cites => 0.5,
        _ => {
            if e.status == Status::Confirmed {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// The folders an area's notes sit in (the last part of their directory), most notes first, ties by name: only
/// those holding at least `share` of the notes. A note at the top of the library has no folder. Such a name is the
/// author's own word for the area, so it beats the title of the most central note.
fn folder_candidates(keys: impl Iterator<Item = String>, share: f32) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0_usize;
    for k in keys {
        total += 1;
        if let Some((dir, _)) = k.rsplit_once('/')
            && let Some(last) = dir
                .rsplit('/')
                .next()
                .filter(|d| !d.is_empty() && !d.starts_with('.'))
        {
            *counts.entry(last.to_owned()).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    #[allow(clippy::cast_precision_loss)]
    // Reason: counts of notes are far below 2^23.
    let floor = share * total as f32;
    ranked
        .into_iter()
        .filter(|(_, n)| *n as f32 >= floor)
        .map(|(name, _)| name)
        .collect()
}

/// Groups the notes of `data` into areas with Leiden.
///
/// The graph is the union of links, confirmed relations, similar edges (weighted by their CSLS
/// score) and shared rare tags. Areas are named by their hub note's title plus keywords picked
/// from the area's own text.
///
/// ```
/// use delu_graph::{AreaConfig, GraphData, NoteKey, TextIndex, NoteSource, detect_areas};
/// let g = GraphData::default();
/// let areas = detect_areas(&g, &TextIndex::new(&[] as &[NoteSource]), &AreaConfig::default());
/// assert!(areas.areas.is_empty(), "an empty library has no areas");
/// ```
#[must_use]
pub fn detect_areas(data: &GraphData, texts: &dyn NoteTexts, cfg: &AreaConfig) -> Areas {
    let notes: Vec<NodeId> = data.note_nodes().map(|(id, _)| id).collect();
    let dense: HashMap<NodeId, u32> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    if notes.len() < cfg.min_notes {
        return Areas {
            unassigned: notes,
            ..Areas::default()
        };
    }
    let mut weighted: Vec<(u32, u32, f64)> = Vec::new();
    let mut by_tag: BTreeMap<NodeId, Vec<u32>> = BTreeMap::new();
    for e in data.edges() {
        match (dense.get(&e.from), dense.get(&e.to)) {
            (Some(a), Some(b)) => {
                let w = cohesion(e);
                if w > 0.0 {
                    weighted.push((*a, *b, w));
                }
            }
            (Some(a), None) | (None, Some(a))
                if e.ty == EdgeType::Tagged && e.status.is_visible() =>
            {
                let tag = if dense.contains_key(&e.from) {
                    e.to
                } else {
                    e.from
                };
                by_tag.entry(tag).or_default().push(*a);
            }
            _ => {}
        }
    }
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    // Reason: note counts are far below 2^52, and the product is a small limit.
    let max_members = ((notes.len() as f64 * cfg.max_tag_share) as usize).max(2);
    for members in by_tag.values_mut() {
        members.sort_unstable();
        members.dedup();
        if members.len() < 2 || members.len() > max_members {
            continue;
        }
        let reach = if members.len() <= 30 {
            members.len()
        } else {
            4
        };
        for (i, a) in members.iter().enumerate() {
            for b in members.iter().skip(i + 1).take(reach) {
                weighted.push((*a, *b, cfg.tag_weight));
            }
        }
    }
    // notes kept in one folder lean together, as tagged notes do
    let mut by_folder: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for (i, n) in notes.iter().enumerate() {
        if let Some(note) = data.note(*n)
            && let Some((dir, _)) = note.key.as_str().rsplit_once('/')
            && !dir.split('/').any(|d| d.starts_with('.'))
        {
            by_folder
                .entry(dir)
                .or_default()
                .push(u32::try_from(i).unwrap_or(u32::MAX));
        }
    }
    if cfg.folder_weight > 0.0 {
        for members in by_folder.values().filter(|m| m.len() >= 2) {
            let reach = if members.len() <= 30 {
                members.len()
            } else {
                4
            };
            for (i, a) in members.iter().enumerate() {
                for b in members.iter().skip(i + 1).take(reach) {
                    weighted.push((*a, *b, cfg.folder_weight));
                }
            }
        }
    }
    let graph = WeightedGraph::from_edges(notes.len(), &weighted);
    let part = leiden(
        &graph,
        &LeidenConfig {
            resolution: cfg.resolution,
            seed: cfg.seed,
            ..LeidenConfig::default()
        },
    );
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); part.count];
    for (i, c) in part.community.iter().enumerate() {
        if let Some(g) = groups.get_mut(*c as usize) {
            g.push(i);
        }
    }
    let (kept, small): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .partition(|g| g.len() >= cfg.min_area_size);
    if kept.len() < 2 {
        return Areas {
            unassigned: notes,
            ..Areas::default()
        };
    }
    let mut internal: Vec<Vec<(usize, usize, f64)>> = vec![Vec::new(); kept.len()];
    let slot: HashMap<usize, (usize, usize)> = kept
        .iter()
        .enumerate()
        .flat_map(|(g, members)| members.iter().enumerate().map(move |(p, m)| (*m, (g, p))))
        .collect();
    for (a, b, w) in &weighted {
        if let (Some((ga, pa)), Some((gb, pb))) =
            (slot.get(&(*a as usize)), slot.get(&(*b as usize)))
            && ga == gb
            && let Some(list) = internal.get_mut(*ga)
        {
            list.push((*pa, *pb, *w));
        }
    }
    let key_of = |i: usize| {
        notes
            .get(i)
            .and_then(|n| data.note(*n))
            .map_or_else(String::new, |n| n.key.as_str().to_owned())
    };
    let mut classes = Vec::with_capacity(kept.len());
    let mut hubs = Vec::with_capacity(kept.len());
    for (g, members) in kept.iter().enumerate() {
        let local_key = |p: usize| members.get(p).map_or_else(String::new, |m| key_of(*m));
        let hub = hub_of(
            members.len(),
            internal.get(g).map_or(&[][..], Vec::as_slice),
            &local_key,
        )
        .and_then(|p| members.get(p).copied())
        .or_else(|| members.first().copied())
        .unwrap_or(0);
        hubs.push(hub);
        // Name the area from a sample: the best-connected notes, the start of each. Counting
        // every word of every note would cost seconds at 20,000 notes and add nothing.
        let mut degree = vec![0_u32; members.len()];
        for (a, b, _) in internal.get(g).map_or(&[][..], Vec::as_slice) {
            for p in [*a, *b] {
                if let Some(d) = degree.get_mut(p) {
                    *d += 1;
                }
            }
        }
        let mut order: Vec<usize> = (0..members.len()).collect();
        order.sort_by(|x, y| degree.get(*y).cmp(&degree.get(*x)).then(x.cmp(y)));
        let mut text = String::new();
        for p in order.into_iter().take(cfg.label_notes) {
            if let Some(n) = members
                .get(p)
                .and_then(|m| notes.get(*m))
                .and_then(|n| data.note(*n))
            {
                text.push_str(&n.title);
                text.push('\n');
                if let Some(body) = texts.text(&n.key) {
                    let cut = body
                        .char_indices()
                        .nth(cfg.label_chars)
                        .map_or(body.len(), |(i, _)| i);
                    text.push_str(body.get(..cut).unwrap_or(body));
                    text.push('\n');
                }
            }
        }
        classes.push(text);
    }
    let keywords = c_tf_idf(&classes, cfg.keywords + 3);
    let mut areas: Vec<Area> = kept
        .iter()
        .zip(hubs.iter().zip(keywords))
        .filter_map(|(members, (hub, kws))| {
            let hub_node = *notes.get(*hub)?;
            let label = data.note(hub_node)?.title.clone();
            let lower = label.to_lowercase();
            let keywords: Vec<String> = kws
                .into_iter()
                .filter(|k| !k.split(' ').all(|w| lower.contains(w)))
                .take(cfg.keywords)
                .collect();
            let mut ids: Vec<NodeId> = members
                .iter()
                .filter_map(|m| notes.get(*m).copied())
                .collect();
            ids.sort();
            Some(Area {
                id: AreaId(0),
                hub: hub_node,
                label,
                keywords,
                members: ids,
            })
        })
        .collect();
    areas.sort_by(|a, b| {
        b.members.len().cmp(&a.members.len()).then_with(|| {
            let k = |n: NodeId| data.note(n).map(|x| x.key.as_str());
            k(a.hub).cmp(&k(b.hub))
        })
    });
    // The author's folder names an area when most of its notes share one (biggest areas first, each name once).
    let mut taken: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for a in &mut areas {
        let keys = a
            .members
            .iter()
            .filter_map(|m| data.note(*m))
            .map(|n| n.key.as_str().to_owned());
        // the best folder not yet given to a bigger area
        if let Some(f) = folder_candidates(keys, cfg.folder_share)
            .into_iter()
            .find(|f| taken.insert(f.to_lowercase()))
        {
            let lower = f.to_lowercase();
            a.keywords
                .retain(|k| !k.split(' ').all(|w| lower.contains(w)));
            a.label = f;
        }
    }
    let mut of_note = HashMap::new();
    for (i, a) in areas.iter_mut().enumerate() {
        a.id = AreaId(u32::try_from(i).unwrap_or(u32::MAX));
        for m in &a.members {
            of_note.insert(*m, a.id);
        }
    }
    let mut unassigned: Vec<NodeId> = small
        .iter()
        .flatten()
        .filter_map(|i| notes.get(*i).copied())
        .collect();
    unassigned.sort();
    Areas {
        areas,
        of_note,
        unassigned,
    }
}

#[cfg(test)]
mod folder_tests {
    use super::folder_candidates;

    #[test]
    fn the_shared_folder_names_an_area() {
        let k = |v: &[&str]| {
            v.iter()
                .map(|s| (*s).to_owned())
                .collect::<Vec<_>>()
                .into_iter()
        };
        assert_eq!(
            folder_candidates(k(&["Essays/a.md", "Essays/b.md", "x.md"]), 0.6),
            ["Essays"]
        );
        // the plurality names it when most notes sit elsewhere, the runner-up when the first is taken
        assert_eq!(
            folder_candidates(k(&["A/a.md", "A/b.md", "B/c.md", "B/d.md", "C/e.md"]), 0.4),
            ["A", "B"]
        );
        assert_eq!(
            folder_candidates(k(&["A/a.md", "B/b.md", "C/c.md"]), 0.6),
            Vec::<String>::new()
        );
        assert_eq!(
            folder_candidates(k(&["a.md", "b.md"]), 0.6),
            Vec::<String>::new()
        );
    }
}
