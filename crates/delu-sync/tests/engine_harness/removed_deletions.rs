//! What a removed device deletes, cuts and moves after its removal reaches no
//! one for good (§7.2): five devices, a dishonest server that shows one of
//! them what the removed device wrote, histories long enough to be summarised
//! and trimmed, and devices that join afterwards.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

const DEVICES: usize = 5;
const MOST: usize = 7;
const NOTES: usize = 6;
const ITEMS: usize = 6;

/// What the removed device does on the copy of the server it is shown.
#[derive(Debug, Clone, Copy)]
enum Late {
    Delete(usize),
    Cut(usize),
    Move(usize),
}

/// What the device in the dark does after taking that.
#[derive(Debug, Clone, Copy)]
enum Own {
    Delete(usize),
    Cut(usize),
    /// Writes until its changes are summarised and trimmed.
    Busy,
}

#[derive(Debug, Clone)]
struct Dark {
    device: usize,
    late: Vec<Late>,
    own: Vec<Own>,
}

#[derive(Debug, Clone)]
enum Act {
    Delete(usize, usize),
    Cut(usize, usize),
    Write(usize),
    Round(usize),
    /// Enough rounds to write a summary.
    Busy(usize),
    Add(usize),
    Remove {
        by: usize,
        gone: usize,
        dark: Option<Dark>,
    },
}

fn late() -> impl Strategy<Value = Late> {
    prop_oneof![
        (0..NOTES).prop_map(Late::Delete),
        (0..ITEMS).prop_map(Late::Cut),
        (0..NOTES).prop_map(Late::Move),
    ]
}

fn own() -> impl Strategy<Value = Own> {
    prop_oneof![
        2 => (0..NOTES).prop_map(Own::Delete),
        2 => (0..ITEMS).prop_map(Own::Cut),
        1 => Just(Own::Busy),
    ]
}

fn act() -> impl Strategy<Value = Act> {
    let device = || 0..MOST;
    let dark = (
        device(),
        prop::collection::vec(late(), 1..4),
        prop::collection::vec(own(), 0..3),
    )
        .prop_map(|(device, late, own)| Dark { device, late, own });
    prop_oneof![
        2 => (device(), 0..NOTES).prop_map(|(d, n)| Act::Delete(d, n)),
        2 => (device(), 0..ITEMS).prop_map(|(d, i)| Act::Cut(d, i)),
        2 => device().prop_map(Act::Write),
        4 => device().prop_map(Act::Round),
        1 => device().prop_map(Act::Busy),
        1 => device().prop_map(Act::Add),
        4 => (device(), device(), prop::option::weighted(0.85, dark))
            .prop_map(|(by, gone, dark)| Act::Remove { by, gone, dark }),
    ]
}

fn note(n: usize) -> String {
    format!("note{n}.md")
}

/// A list whose items never touch, so that two cuts never clash.
fn list() -> String {
    let mut text = String::from("# List\n");
    for i in 0..ITEMS {
        text = format!("{text}\nitem{i}x\n\nbetween{i}x\n");
    }
    text
}

/// What honest devices took out, and wrote.
#[derive(Debug, Default)]
struct Honest {
    deleted: BTreeSet<String>,
    cut: BTreeSet<usize>,
    lines: BTreeSet<String>,
    /// Cut by a removed device, and carried by an edit a device in the dark
    /// signed on top of it: gone or back, the spec's limit.
    either: BTreeSet<usize>,
}

impl World {
    fn has_file(&self, device: usize, path: &str) -> bool {
        files_in(&self.devices[device].vault)
            .iter()
            .any(|p| p == path)
    }

    fn delete_note(&mut self, device: usize, n: usize) -> Option<String> {
        let path = note(n);
        self.has_file(device, &path).then(|| {
            super::super::remove(&self.devices[device].vault, &path);
            path
        })
    }

    fn cut_item(&mut self, device: usize, i: usize) -> Option<usize> {
        if !self.has_file(device, "list.md") {
            return None;
        }
        let text = self.read(device, "list.md");
        let item = format!("item{i}x\n\n");
        text.contains(&item).then(|| {
            self.write(device, "list.md", &text.replace(&item, ""));
            i
        })
    }

    fn busy(&mut self, device: usize, tag: &str) {
        for n in 0..105 {
            self.write(device, &format!("busy{device}.md"), &format!("{tag} {n}\n"));
            if self.round(device).is_err() {
                break;
            }
        }
    }

    fn everything(&self, device: usize) -> BTreeMap<String, String> {
        files_in(&self.devices[device].vault)
            .iter()
            .map(|path| (path.clone(), self.read(device, path)))
            .collect()
    }

    /// The removal, then at once what a dishonest server can do with it: the
    /// removed device writes on the server as it was, one device that has not
    /// heard takes that and goes on, and it all joins the real feed.
    fn remove_and_mislead(
        &mut self,
        by: usize,
        gone: usize,
        dark: Option<&Dark>,
        out: &mut [bool],
        honest: &mut Honest,
        shown: &mut Vec<Vec<(BlobId, u8, Vec<u8>)>>,
    ) {
        if self.round(by).is_err() {
            return;
        }
        let fork = self.h.backup();
        let before = self.server_epoch();
        let _ = self.try_remove(by, gone);
        if self.server_epoch() == before {
            return;
        }
        out[gone] = true;
        let Some(dark) = dark else { return };
        let device = dark.device % out.len();
        if out[device] || device == by {
            return;
        }
        let rows = self.pass_on(&fork, |w| {
            let mut late_cuts = Vec::new();
            for late in &dark.late {
                match *late {
                    Late::Delete(n) => {
                        w.delete_note(gone, n);
                    }
                    Late::Cut(i) => late_cuts.extend(w.cut_item(gone, i)),
                    Late::Move(n) => {
                        if w.has_file(gone, &note(n)) {
                            let text = w.read(gone, &note(n));
                            super::super::remove(&w.devices[gone].vault, &note(n));
                            w.write(gone, &format!("moved{n}.md"), &text);
                        }
                    }
                }
                let _ = w.round(gone);
            }
            if w.round(device).is_err() {
                return;
            }
            for own in &dark.own {
                match *own {
                    Own::Delete(n) => {
                        if let Some(path) = w.delete_note(device, n)
                            && w.round(device).is_ok()
                        {
                            honest.deleted.insert(path);
                        }
                    }
                    Own::Cut(i) => {
                        if let Some(i) = w.cut_item(device, i)
                            && w.round(device).is_ok()
                        {
                            honest.cut.insert(i);
                            honest.either.extend(&late_cuts);
                        }
                    }
                    Own::Busy => w.busy(device, "dark"),
                }
            }
        });
        self.inject(&rows);
        shown.push(rows);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_removed_devices_deletions_reach_no_one_for_good(
        acts in prop::collection::vec(act(), 2..14)
    ) {
        let mut w = World::new(DEVICES);
        for n in 0..NOTES {
            w.write(0, &note(n), &format!("note number {n}\n"));
        }
        w.write(0, "list.md", &list());
        for d in 0..DEVICES {
            w.round(d).expect("shared");
        }
        let mut out = vec![false; DEVICES];
        let mut honest = Honest::default();
        let mut shown = Vec::new();
        for (step, act) in acts.into_iter().enumerate() {
            let count = out.len();
            let here = |d: usize| (!out[d % count]).then_some(d % count);
            match act {
                Act::Delete(d, n) => {
                    if let Some(d) = here(d)
                        && w.round(d).is_ok()
                        && let Some(path) = w.delete_note(d, n)
                        && w.round(d).is_ok()
                    {
                        honest.deleted.insert(path);
                    }
                }
                Act::Cut(d, i) => {
                    if let Some(d) = here(d)
                        && w.round(d).is_ok()
                        && let Some(i) = w.cut_item(d, i)
                        && w.round(d).is_ok()
                    {
                        honest.cut.insert(i);
                    }
                }
                Act::Write(d) => {
                    if let Some(d) = here(d)
                        && w.round(d).is_ok()
                    {
                        let line = format!("line{step}from{d}x");
                        let path = format!("own{d}.md");
                        let text = if w.has_file(d, &path) { w.read(d, &path) } else { String::new() };
                        w.write(d, &path, &format!("{text}{line}\n\n"));
                        if w.round(d).is_ok() {
                            honest.lines.insert(line);
                        }
                    }
                }
                Act::Round(d) => {
                    if let Some(d) = here(d) {
                        let _ = w.round(d);
                    }
                }
                Act::Busy(d) => {
                    if let Some(d) = here(d) {
                        w.busy(d, "heard");
                    }
                }
                Act::Add(by) => {
                    if let Some(by) = here(by)
                        && count < MOST
                        && w.round(by).is_ok()
                    {
                        let new = w.add(by);
                        out.push(false);
                        let _ = w.round(new);
                    }
                }
                Act::Remove { by, gone, dark } => {
                    let (by, gone) = (by % count, gone % count);
                    let left = out.iter().filter(|o| !**o).count();
                    if by != gone && !out[by] && !out[gone] && left > 2 {
                        w.remove_and_mislead(by, gone, dark.as_ref(), &mut out, &mut honest, &mut shown);
                    }
                }
            }
        }
        let here: Vec<usize> = (0..out.len()).filter(|d| !out[*d]).collect();
        let settled = w.settle(&here);
        prop_assert!(settled.is_ok(), "{settled:?}");

        let check = |w: &World, devices: &[usize], honest: &Honest| -> Result<(), TestCaseError> {
            let first = w.everything(devices[0]);
            for &d in devices {
                prop_assert_eq!(&w.everything(d), &first, "devices {} and {} differ", d, devices[0]);
            }
            // A note no honest device deleted is where it was. One deleted may
            // come back, from a device whose copy the new history had not seen.
            for n in 0..NOTES {
                let path = note(n);
                prop_assert!(
                    first.contains_key(&path) || honest.deleted.contains(&path),
                    "{} is gone and no honest device deleted it",
                    path
                );
            }
            let list = first.get("list.md").cloned().unwrap_or_default();
            for i in (0..ITEMS).filter(|i| !honest.cut.contains(i) && !honest.either.contains(i)) {
                prop_assert!(
                    list.contains(&format!("item{i}x")),
                    "item {} is gone and no honest device cut it: {:?}",
                    i,
                    list
                );
            }
            for (path, text) in &first {
                prop_assert_eq!(doubled(text), None, "{} holds a line twice: {}", path, text);
            }
            let all: String = first.values().cloned().collect();
            for line in &honest.lines {
                prop_assert!(all.contains(line.as_str()), "lost {}", line);
            }
            Ok(())
        };
        check(&w, &here, &honest)?;

        // Once everyone has heard: what is deleted now stays deleted, however
        // often the server shows the removed device's changes again.
        let mut last = None;
        if !shown.is_empty() {
            for n in 0..NOTES {
                if let Some(path) = w.delete_note(here[0], n) {
                    honest.deleted.insert(path.clone());
                    last = Some(path);
                    break;
                }
            }
            prop_assert!(w.round(here[0]).is_ok());
            for rows in &shown {
                w.inject(rows);
            }
        }
        // A device that joins now learns it all from the feed.
        let mut here = here;
        let approver = here[0];
        prop_assert!(w.round(approver).is_ok());
        here.push(w.add(approver));
        let settled = w.settle(&here);
        prop_assert!(settled.is_ok(), "{settled:?}");
        check(&w, &here, &honest)?;
        // Old changes shown again bring back nothing deleted since.
        if let Some(path) = last {
            prop_assert!(!w.everything(here[0]).contains_key(&path), "{} came back", path);
        }
    }
}
