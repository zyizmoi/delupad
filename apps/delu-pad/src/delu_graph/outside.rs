//! Links between the Graph's main folder and the others: the Graph reads one folder, so a note of
//! another is a dot with its name and its link, from what the app's listing already holds.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use delu_graph::{NoteKey, OutsideLink};

use crate::app::Workspace;
use crate::settings::display_title;
use crate::store::{Entry, Named};

/// A note's name as a `[[…]]` link writes it.
fn stem(e: &Entry) -> Option<String> {
    let file = e.meta.rel.rsplit('/').next()?;
    Some(file.strip_suffix(".md")?.to_owned())
}

impl Workspace {
    /// The path the Graph of the folder in front knows `e` by.
    pub(crate) fn gx_rel(&self, e: &Entry) -> String {
        let elsewhere = self.working_top().is_some_and(|top| e.top != top);
        elsewhere
            .then(|| NoteKey::outside(&self.folder_name(&e.top), &e.meta.rel).ok())
            .flatten()
            .map_or_else(|| e.meta.rel.clone(), |key| key.as_str().to_owned())
    }

    /// The direct links between the notes of `top` and the notes of the other main folders, in a
    /// stable order. Nothing when there is only one.
    pub(crate) fn graph_outside(&self, top: &str) -> Vec<OutsideLink> {
        let tops = self.store.shown_tops();
        if tops.len() < 2 {
            return Vec::new();
        }
        let tops: HashMap<&str, (&str, &PathBuf)> = tops
            .iter()
            .map(|(key, name, path, _)| (key.as_str(), (name.as_str(), path)))
            .collect();
        let mut at: HashMap<PathBuf, &Entry> = HashMap::new();
        // the notes a name stands for, in each folder and in all
        let mut own: HashSet<(&str, String)> = HashSet::new();
        let mut named: HashMap<String, Vec<&Entry>> = HashMap::new();
        for e in self.entries.iter().filter(|e| e.meta.folder.is_none()) {
            let Some((stem, (_, root))) = stem(e).zip(tops.get(e.top.as_str())) else {
                continue;
            };
            at.insert(root.join(&e.meta.rel), e);
            own.insert((e.top.as_str(), stem.clone()));
            named.entry(stem).or_default().push(e);
        }
        let mut out: Vec<OutsideLink> = Vec::new();
        for (from_top, from, links) in self.store.note_links() {
            let Some(&from) = at.get(&from) else { continue };
            for link in links {
                let to = match link {
                    Named::File(path) => at.get(&path).copied(),
                    // a name its own folder has is that note's; else the one note that has it
                    Named::Page(name) if !own.contains(&(from_top.as_str(), name.clone())) => {
                        match named.get(&name).map(Vec::as_slice) {
                            Some([only]) => Some(*only),
                            _ => None,
                        }
                    }
                    Named::Page(_) => None,
                };
                let Some(to) = to else { continue };
                let outgoing = from.top == top;
                if outgoing == (to.top == top) {
                    continue;
                }
                let (here, there) = if outgoing { (from, to) } else { (to, from) };
                let Some((folder, _)) = tops.get(there.top.as_str()) else {
                    continue;
                };
                let (Ok(here), Ok(key)) = (
                    NoteKey::new(&here.meta.rel),
                    NoteKey::outside(folder, &there.meta.rel),
                ) else {
                    continue;
                };
                out.push(OutsideLink {
                    here,
                    there: key,
                    title: display_title(&there.title),
                    outgoing,
                });
            }
        }
        out.sort_by(|a, b| (&a.here, &a.there, a.outgoing).cmp(&(&b.here, &b.there, b.outgoing)));
        out.dedup();
        out
    }
}
