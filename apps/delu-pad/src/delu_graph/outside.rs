//! Links between the Graph's main folder and the others: the Graph reads one folder, so a note of
//! another is a dot with its name and its link, from what the app's listing already holds.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use delu_graph::{NoteKey, OutsideLink};

use super::ui::panel::entry_by_rel;
use crate::app::Workspace;
use crate::settings::display_title;
use crate::store::{Entry, Named};

/// A note's name as a `[[…]]` link writes it.
fn stem(e: &Entry) -> Option<String> {
    let file = e.meta.rel.rsplit('/').next()?;
    Some(file.strip_suffix(".md")?.to_owned())
}

/// Before the number that sets apart two main folders of one name. It is not shown: the Graph
/// calls a folder what the sidebar does.
const NUMBERED: char = '\u{2063}';

/// The path segment each main folder has in a note's path in the Graph, from each one's key and
/// name: its name, numbered when another folder has it already, so it stands for one folder only.
pub(crate) fn folder_labels(
    tops: impl Iterator<Item = (String, String)>,
) -> HashMap<String, String> {
    let mut tops: Vec<(String, String)> = tops.collect();
    tops.sort();
    let mut used = HashSet::new();
    let label = |(key, name): (String, String)| {
        let mut label = name.clone();
        let mut n = 1;
        while !used.insert(label.clone()) {
            n += 1;
            label = format!("{name}{NUMBERED}{n}");
        }
        (key, label)
    };
    tops.into_iter().map(label).collect()
}

/// The folder's name in a segment [`folder_labels`] made.
pub(crate) fn shown_folder(label: &str) -> &str {
    label.split(NUMBERED).next().unwrap_or(label)
}

/// Where a note of another main folder is, as a person reads it: its main folder, then the
/// folders in it (`Work/Trips`). `None` for a note of the Graph's own folder.
pub(crate) fn outside_place(rel: &str) -> Option<String> {
    let (label, rest) = NoteKey::outside_parts(rel)?;
    let folder = shown_folder(label);
    Some(match rest.rsplit_once('/') {
        Some((dirs, _)) => format!("{folder}/{dirs}"),
        None => folder.to_owned(),
    })
}

/// A file's name without its folders and `.md`.
fn file_title(rel: &str) -> &str {
    rel.rsplit('/')
        .next()
        .unwrap_or(rel)
        .trim_end_matches(".md")
}

impl Workspace {
    /// The title and the number of words of the note the Graph names `rel`: the one way its path
    /// becomes words on screen. No count for a note of another main folder, which is not read.
    pub(crate) fn gx_face(&self, rel: &str) -> (String, Option<usize>) {
        let entry = entry_by_rel(&self.entries, self.working_top().as_deref(), rel);
        let title = entry.map_or_else(|| file_title(rel).to_owned(), |e| display_title(&e.title));
        let words = NoteKey::outside_parts(rel)
            .is_none()
            .then(|| entry.map_or(0, |e| e.body.split_whitespace().count()));
        (title, words)
    }

    /// [`folder_labels`] of the main folders shown.
    pub(crate) fn gx_folder_labels(&self) -> HashMap<String, String> {
        let tops = self.store.shown_tops().into_iter();
        folder_labels(tops.map(|(key, name, _, _)| (key, name)))
    }

    /// Changes whenever [`graph_outside`](Self::graph_outside) of `top` may answer otherwise:
    /// what a save costs when its links are as they were.
    pub(crate) fn graph_outside_stamp(&self, top: &str) -> u64 {
        let tops = self.store.shown_tops();
        if tops.len() < 2 {
            return 0;
        }
        let mut h = DefaultHasher::new();
        top.hash(&mut h);
        for (key, name, path, _) in &tops {
            (key, name, path).hash(&mut h);
        }
        self.store.links_stamps().hash(&mut h);
        for e in self.entries.iter().filter(|e| e.meta.folder.is_none()) {
            (&e.top, &e.meta.rel).hash(&mut h);
            // only another folder's notes are shown by title
            if e.top != top {
                e.title.hash(&mut h);
            }
        }
        h.finish()
    }

    /// The path the Graph of the folder in front knows `e` by.
    pub(crate) fn gx_rel(&self, labels: &HashMap<String, String>, e: &Entry) -> String {
        let elsewhere = self.working_top().is_some_and(|top| e.top != top);
        labels
            .get(&e.top)
            .filter(|_| elsewhere)
            .and_then(|folder| NoteKey::outside(folder, &e.meta.rel).ok())
            .map_or_else(|| e.meta.rel.clone(), |key| key.as_str().to_owned())
    }

    /// The direct links between the notes of `top` and the notes of the other main folders, in a
    /// stable order. Nothing when there is only one.
    pub(crate) fn graph_outside(&self, top: &str) -> Vec<OutsideLink> {
        let tops = self.store.shown_tops();
        if tops.len() < 2 {
            return Vec::new();
        }
        let labels = self.gx_folder_labels();
        let tops: HashMap<&str, &PathBuf> = tops
            .iter()
            .map(|(key, _, path, _)| (key.as_str(), path))
            .collect();
        let mut at: HashMap<PathBuf, &Entry> = HashMap::new();
        // the notes a name stands for, in each folder and in all
        let mut own: HashSet<(&str, String)> = HashSet::new();
        let mut named: HashMap<String, Vec<&Entry>> = HashMap::new();
        for e in self.entries.iter().filter(|e| e.meta.folder.is_none()) {
            let Some((stem, root)) = stem(e).zip(tops.get(e.top.as_str())) else {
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
                let Some(folder) = labels.get(&there.top) else {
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

#[cfg(test)]
mod tests {
    use super::{folder_labels, shown_folder};

    #[test]
    fn two_folders_of_one_name_are_told_apart_and_shown_by_it() {
        let tops = [("a", "Work"), ("b", "Work"), ("c", "Work (2)")];
        let labels = folder_labels(tops.iter().map(|(k, n)| ((*k).into(), (*n).into())));
        assert_ne!(labels["a"], labels["b"]);
        let shown: Vec<&str> = tops
            .iter()
            .map(|(k, _)| shown_folder(&labels[*k]))
            .collect();
        assert_eq!(shown, ["Work", "Work", "Work (2)"]);
    }
}
