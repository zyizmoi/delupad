//! A round cut at each of its writes and requests, once as a single failure and once as a
//! device that stops there, on two and three devices, on disks that fold names and on ones
//! that do not. Every text written stays on every device, no list holds two spellings of one
//! name, and the rename is not taken back. Two new notes of one name both stay, one numbered,
//! and an edit goes with its own note.

use std::sync::atomic::AtomicBool;

use delu_sync::engine::RoundReport;

use super::*;

#[path = "follow_note.rs"]
mod follow_note;

/// Fails the write or request after `left` of them; `stops`: and every one after it.
struct Fuse {
    left: AtomicUsize,
    stops: bool,
    blown: AtomicBool,
}

impl Fuse {
    fn after(left: usize, stops: bool) -> Self {
        Self {
            left: AtomicUsize::new(left),
            stops,
            blown: AtomicBool::new(false),
        }
    }

    fn take_one(&self) -> Result<(), PortError> {
        if self.blown.load(Ordering::SeqCst) {
            return if self.stops {
                Err(PortError::Io("cut".into()))
            } else {
                Ok(())
            };
        }
        self.left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .map(drop)
            .map_err(|_| {
                self.blown.store(true, Ordering::SeqCst);
                PortError::Io("cut".into())
            })
    }
}

/// One device's disk, state store and network, behind a [`Fuse`]. With `types`, the person
/// saves that line into the note just as the round is about to write it.
struct Cut<'a, T> {
    inner: &'a T,
    fuse: &'a Fuse,
    types: Option<&'a AtomicBool>,
}

macro_rules! cut {
    ($self:ident, $call:expr) => {
        match $self.fuse.take_one() {
            Ok(()) => $call,
            Err(error) => Box::pin(async { Err(error) }),
        }
    };
}

impl Vault for Cut<'_, MemoryVault> {
    fn place(&self) -> Option<String> {
        self.inner.place()
    }
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.inner.read(path)
    }
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.write(path, bytes))
    }
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.append(path, bytes))
    }
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.remove(path))
    }
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.rename(from, to))
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        if let Some(typing) = self.types
            && path.as_str().ends_with("rial.md")
            && typing.swap(false, Ordering::SeqCst)
        {
            let text = self.inner.get_string(path.as_str()).unwrap_or_default();
            self.inner
                .put(path.as_str(), &text.replace("two", "two typed"))
                .expect("typed");
        }
        cut!(
            self,
            self.inner.write_if_unchanged(path, expected_hash, bytes)
        )
    }
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.remove_if_unchanged(path, expected_hash))
    }
}

impl SyncStateStore for Cut<'_, MemorySyncStateStore> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.inner.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.put(key, bytes))
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        cut!(self, self.inner.delete(key))
    }
}

impl HttpClient for Cut<'_, FakeHttp> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        cut!(self, self.inner.send(request))
    }
}

fn cut_round(
    w: &mut World,
    device: usize,
    fuse: &Fuse,
    types: Option<&AtomicBool>,
) -> Result<RoundReport, EngineError> {
    faulty_round(w, device, fuse, fuse, types)
}

/// A round of `device` with its disk behind `disk`, and its state store and network behind
/// `rest`.
fn faulty_round(
    w: &mut World,
    device: usize,
    disk: &Fuse,
    rest: &Fuse,
    types: Option<&AtomicBool>,
) -> Result<RoundReport, EngineError> {
    w.h.wait_a_minute();
    let session = w.session(device);
    let mut rng = w.rng();
    let kept = &w.devices[device];
    let http = Cut {
        inner: &w.h.http,
        fuse: rest,
        types: None,
    };
    let vault = Cut {
        inner: &kept.vault,
        fuse: disk,
        types,
    };
    let state = Cut {
        inner: &kept.state,
        fuse: rest,
        types: None,
    };
    let mut engine = SyncEngine::new(
        &http,
        &kept.secrets,
        &vault,
        &state,
        &w.h.clock,
        &mut rng,
        kept.history.clone(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        },
        session,
        false,
    );
    futures::executor::block_on(engine.sync_round())
}

/// Devices in step on a folder of two notes and a file listed after it, the first `folding` of them on a
/// disk that takes two spellings for one file.
fn world(devices: usize, folding: usize) -> World {
    let mut w = World::new(devices);
    for device in w.devices.iter_mut().take(folding) {
        let disk = MemoryVault::folding(delu_sync::fold);
        for path in futures::executor::block_on(device.vault.list("")).expect("lists") {
            let bytes = read(&device.vault, path.as_str()).expect("reads");
            seed(&disk, path.as_str(), &bytes);
        }
        device.history.numbers = Some(disk.clone());
        device.vault = disk;
    }
    w.write(0, "dir/trial.md", "one\n\ntwo\n\nthree\n");
    w.write(0, "dir/second.md", "second\n");
    w.write(0, "z.md", "zed\n");
    for device in (0..devices).chain(0..devices) {
        w.round(device).expect("shared");
    }
    w
}

/// Renames the note and, as renaming a folder does, takes what else is in the folder along.
fn rename_note(w: &World, device: usize, to: &str) {
    let folder = &to[..=to.rfind('/').expect("in a folder")];
    for (from, to) in [
        ("dir/trial.md", to.to_owned()),
        ("dir/second.md", format!("{folder}second.md")),
    ] {
        futures::executor::block_on(w.devices[device].vault.rename(
            &VaultPath::new(from).expect("a path"),
            &VaultPath::new(&to).expect("a path"),
        ))
        .expect("renamed");
    }
}

fn edit(w: &World, device: usize, path: &str, from: &str, to: &str) {
    let text = w.read(device, path).replace(from, to);
    w.write(device, path, &text);
}

/// What was done before the round that is cut, and what has to be there afterwards.
struct Story {
    device: usize,
    /// What every device holds afterwards.
    files: Vec<String>,
    texts: &'static [&'static str],
    /// (file, text in it, text that is not)
    holds: Vec<(String, &'static str, &'static str)>,
}

fn sorted(paths: &[&str]) -> Vec<String> {
    let mut paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    paths.sort();
    paths
}

impl Story {
    fn renamed(device: usize, note: &str, texts: &'static [&'static str]) -> Self {
        Self {
            device,
            files: sorted(&[note, "Dir/second.md", "z.md"]),
            texts,
            holds: Vec::new(),
        }
    }
}

/// The second device renames; the first one's edits reach it under the old name.
fn renamed_here(w: &mut World) -> Story {
    rename_note(w, 1, "Dir/Trial.md");
    edit(w, 0, "dir/trial.md", "one", "one from the first");
    edit(w, 0, "z.md", "zed", "zed from the first");
    w.round(0).expect("sends");
    Story::renamed(
        1,
        "Dir/Trial.md",
        &["one from the first", "zed from the first"],
    )
}

/// The same, with an edit under the new name.
fn renamed_and_edited_here(w: &mut World) -> Story {
    let story = renamed_here(w);
    edit(w, 1, "Dir/Trial.md", "three", "three from the second");
    Story {
        texts: &[
            "one from the first",
            "three from the second",
            "zed from the first",
        ],
        ..story
    }
}

/// The first device renames and edits; the second has an edit under the old name.
fn renamed_there(w: &mut World) -> Story {
    rename_note(w, 0, "Dir/Trial.md");
    edit(w, 0, "Dir/Trial.md", "one", "one from the first");
    edit(w, 0, "z.md", "zed", "zed from the first");
    w.round(0).expect("sends");
    edit(w, 1, "dir/trial.md", "three", "three from the second");
    Story::renamed(
        1,
        "Dir/Trial.md",
        &[
            "one from the first",
            "three from the second",
            "zed from the first",
        ],
    )
}

/// The first renames and the second edits, neither seeing the other: two heads, merged by
/// the third.
fn two_heads(w: &mut World) -> Story {
    rename_note(w, 0, "Dir/Trial.md");
    edit(w, 1, "dir/trial.md", "three", "three from the second");
    at_once(w);
    Story::renamed(2, "Dir/Trial.md", &["three from the second"])
}

/// The first two devices publish without seeing each other.
fn at_once(w: &mut World) {
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
}

/// Each named a new note, in two spellings; the first one's is on the server.
fn twins(w: &mut World) -> Story {
    w.write(0, "dir/Meeting.md", "upper\n");
    w.round(0).expect("sends");
    w.write(1, "dir/meeting.md", "lower\n");
    let files = [
        "dir/Meeting.md",
        "dir/meeting (2).md",
        "dir/second.md",
        "dir/trial.md",
        "z.md",
    ];
    Story {
        device: 1,
        files: files.map(str::to_owned).to_vec(),
        texts: &["upper", "lower"],
        holds: vec![
            ("dir/Meeting.md".into(), "upper", "lower"),
            ("dir/meeting (2).md".into(), "lower", "upper"),
        ],
    }
}

/// Both published their new note at once and a third device merged them, so one that was
/// synced has a number. Its writer edits it, under the old name, before hearing of that.
fn numbered_elsewhere(w: &mut World) -> Story {
    w.write(0, "dir/Meeting.md", "upper\n\nmore\n\nend\n");
    w.write(1, "dir/meeting.md", "lower\n\nmore\n\nend\n");
    at_once(w);
    w.round(2).expect("merges");
    let files = files_in(&w.devices[2].vault);
    let numbered = files
        .iter()
        .find(|path| path.contains(" (2)"))
        .expect("one is numbered")
        .clone();
    let other = files
        .iter()
        .find(|path| delu_sync::fold(path) == "dir/meeting.md")
        .expect("the other keeps the name")
        .clone();
    let text = w.read(2, &numbered);
    let (device, old, word, not) = if text.starts_with("lower") {
        (1, "dir/meeting.md", "lower", "upper")
    } else {
        (0, "dir/Meeting.md", "upper", "lower")
    };
    edit(w, device, old, "end", "end of my own");
    Story {
        device,
        files,
        texts: &["upper", "lower", "end of my own"],
        holds: vec![
            (numbered.clone(), word, not),
            (numbered, "end of my own", not),
            (other, not, "of my own"),
        ],
    }
}

/// The same, where the numbered note was edited again before its writer heard of it.
fn numbered_and_edited_elsewhere(w: &mut World) -> Story {
    let story = numbered_elsewhere(w);
    let numbered = story.holds[0].0.clone();
    edit(w, 2, &numbered, "more", "more from the third");
    w.round(2).expect("sends");
    Story {
        texts: &["upper", "lower", "end of my own", "more from the third"],
        ..story
    }
}

/// A device that has not heard of the number yet, and edited its note.
struct Numbering {
    story: Story,
    /// The numbered file, the other one, and the old name of the numbered one.
    numbered: String,
    other: String,
    old: &'static str,
    word: &'static str,
    not: &'static str,
}

fn numbering(w: &mut World) -> Numbering {
    let story = numbered_elsewhere(w);
    let numbered = story.holds[0].0.clone();
    let other = story.holds[2].0.clone();
    let word = story.holds[0].1;
    let (old, not) = if word == "lower" {
        ("dir/meeting.md", "upper")
    } else {
        ("dir/Meeting.md", "lower")
    };
    Numbering {
        story,
        numbered,
        other,
        old,
        word,
        not,
    }
}

fn move_file(w: &World, device: usize, from: &str, to: &str) {
    futures::executor::block_on(w.devices[device].vault.rename(
        &VaultPath::new(from).expect("a path"),
        &VaultPath::new(to).expect("a path"),
    ))
    .expect("renamed");
}

/// A third device edits the numbered note too, and then changes the names.
fn third_edits(w: &mut World, numbered: &str) {
    edit(w, 2, numbered, "more", "more from the third");
}

/// The other note takes the spelling the numbered one had.
fn its_old_name_taken(w: &mut World) -> Story {
    let n = numbering(w);
    third_edits(w, &n.numbered);
    move_file(w, 2, &n.other, n.old);
    w.round(2).expect("sends");
    let mut files = n.story.files;
    files.retain(|path| *path != n.other);
    files.push(n.old.to_owned());
    files.sort();
    Story {
        files,
        texts: &["upper", "lower", "end of my own", "more from the third"],
        holds: vec![
            (n.numbered.clone(), n.word, n.not),
            (n.numbered, "end of my own", n.not),
            (n.old.to_owned(), n.not, "of my own"),
        ],
        ..n.story
    }
}

/// The numbered note is renamed before its writer hears of the number.
fn numbered_then_renamed(w: &mut World) -> Story {
    let n = numbering(w);
    third_edits(w, &n.numbered);
    let new = "dir/Meeting with Bo.md";
    move_file(w, 2, &n.numbered, new);
    w.round(2).expect("sends");
    let mut files = n.story.files;
    files.retain(|path| *path != n.numbered);
    files.push(new.to_owned());
    files.sort();
    Story {
        files,
        texts: &["upper", "lower", "end of my own", "more from the third"],
        holds: vec![
            (new.to_owned(), n.word, n.not),
            (new.to_owned(), "end of my own", n.not),
            (n.other, n.not, "of my own"),
        ],
        ..n.story
    }
}

/// The numbered note is deleted before its writer hears of the number: the edit keeps it.
fn numbered_then_deleted(w: &mut World) -> Story {
    let n = numbering(w);
    futures::executor::block_on(
        w.devices[2]
            .vault
            .remove(&VaultPath::new(&n.numbered).expect("a path")),
    )
    .expect("deleted");
    w.round(2).expect("sends");
    Story {
        texts: &["upper", "lower", "end of my own"],
        ..n.story
    }
}

/// Two notes trade names on one device, while another edits one under its old name.
fn trades_names(w: &mut World) -> Story {
    move_file(w, 0, "dir/trial.md", "dir/aside.md");
    move_file(w, 0, "dir/second.md", "dir/trial.md");
    move_file(w, 0, "dir/aside.md", "dir/second.md");
    w.round(0).expect("sends");
    edit(w, 1, "dir/trial.md", "three", "three from the second");
    Story {
        device: 1,
        files: sorted(&["dir/trial.md", "dir/second.md", "z.md"]),
        texts: &["three from the second"],
        holds: vec![
            ("dir/second.md".into(), "three from the second", "zed"),
            ("dir/trial.md".into(), "second", "three"),
        ],
    }
}

/// A link to the note that is numbered goes with it.
fn numbered_with_a_link(w: &mut World) -> Story {
    for device in &mut w.devices {
        device.history.links = Some(device.vault.clone());
    }
    w.write(0, "dir/Meeting.md", "upper\n");
    w.round(0).expect("sends");
    w.write(1, "dir/meeting.md", "lower\n");
    w.write(1, "z.md", "zed\n\nsee [[meeting]]\n");
    Story {
        device: 1,
        files: [
            "dir/Meeting.md",
            "dir/meeting (2).md",
            "dir/second.md",
            "dir/trial.md",
            "z.md",
        ]
        .map(str::to_owned)
        .to_vec(),
        texts: &["upper", "lower"],
        holds: vec![("z.md".into(), "[[meeting (2)]]", "[[meeting]]")],
    }
}

#[test]
fn a_cut_round_keeps_an_edit_when_the_old_name_is_taken() {
    cut_everywhere(3, its_old_name_taken);
}

#[test]
fn a_cut_round_keeps_an_edit_of_a_numbered_note_renamed_since() {
    cut_everywhere(3, numbered_then_renamed);
}

#[test]
fn a_cut_round_keeps_an_edit_of_a_numbered_note_deleted_since() {
    cut_everywhere(3, numbered_then_deleted);
}

#[test]
fn a_cut_round_keeps_traded_names() {
    cut_everywhere(2, trades_names);
}

#[test]
fn a_cut_round_keeps_a_link_to_its_note() {
    cut_everywhere(3, numbered_with_a_link);
}

/// Typed into after the cut, before the next round: still the note the cut round was writing.
#[test]
fn typing_after_a_cut_keeps_the_note() {
    let mut typed = 0;
    for step in 0.. {
        let mut w = world(2, 0);
        let mut told = renamed_and_edited_here(&mut w);
        let fuse = Fuse::after(step, true);
        let _ = cut_round(&mut w, told.device, &fuse, None);
        if !fuse.blown.load(Ordering::SeqCst) {
            assert!(typed > 0, "no cut left a merged text behind");
            break;
        }
        // Only a note the round had merged their edit into: before that there is no record.
        let written = files_in(&w.devices[1].vault)
            .iter()
            .any(|path| path == "Dir/Trial.md" && w.read(1, path).contains("one from the first"));
        if !written {
            continue;
        }
        typed += 1;
        edit(&w, 1, "Dir/Trial.md", "two", "two typed");
        told.texts = &["one from the first", "two typed", "three from the second"];
        settles(&mut w, &told, &format!("step {step}"));
    }
}

/// The limit (sync-protocol.md section 4): notes a cut round brought have no last synced text,
/// so two swapped then read as rewritten. No text is lost.
#[test]
fn swapping_two_notes_a_cut_round_brought_loses_no_text() {
    for step in 0.. {
        let mut w = world(2, 0);
        w.write(0, "one.md", "the first of the two\n");
        w.write(0, "two.md", "the second of the two\n");
        w.round(0).expect("sends");
        let fuse = Fuse::after(step, true);
        let _ = cut_round(&mut w, 1, &fuse, None);
        if !fuse.blown.load(Ordering::SeqCst) {
            assert!(step > 3, "the round did next to nothing");
            break;
        }
        let here = files_in(&w.devices[1].vault);
        if ["one.md", "two.md"]
            .iter()
            .all(|name| here.iter().any(|path| path == name))
        {
            move_file(&w, 1, "one.md", "aside.md");
            move_file(&w, 1, "two.md", "one.md");
            move_file(&w, 1, "aside.md", "two.md");
        }
        for device in [0, 1, 0, 1, 0, 1] {
            w.round(device).expect("syncs");
        }
        for device in [0, 1] {
            let all = w.all_of(device);
            for text in ["the first of the two", "the second of the two"] {
                assert!(all.contains(text), "step {step}: device {device}: {all}");
            }
        }
        assert_eq!(w.all_of(0), w.all_of(1), "step {step}");
    }
}

fn spelled_once<'a>(paths: impl Iterator<Item = &'a str>, what: &str) {
    let mut seen = BTreeSet::new();
    for path in paths {
        assert!(seen.insert(delu_sync::fold(path)), "{what}: two of {path}");
    }
}

fn settles(w: &mut World, story: &Story, cut: &str) {
    let devices = w.devices.len();
    for _ in 0..4 {
        for device in 0..devices {
            w.round(device)
                .unwrap_or_else(|error| panic!("{cut}: device {device}: {error}"));
        }
    }
    for device in 0..devices {
        let here = files_in(&w.devices[device].vault);
        let state = w.saved_state(device);
        let synced = state["snapshot"].as_object().expect("a list");
        spelled_once(
            synced.keys().map(String::as_str),
            &format!("{cut}: device {device}'s list"),
        );
        assert_eq!(here, story.files, "{cut}: device {device}");
        for (path, text, not) in &story.holds {
            let read = w.read(device, path);
            assert!(
                read.contains(text) && !read.contains(not),
                "{cut}: device {device}: {path}: {read}"
            );
        }
        let all = w.all_of(device);
        for text in story.texts {
            assert!(
                all.contains(text),
                "{cut}: device {device} lost {text}: {all}"
            );
        }
        assert_eq!(all, w.all_of(0), "{cut}: device {device}");
    }
    // All is sent: one more round of each publishes nothing.
    let sent = w.last_seq();
    for device in 0..devices {
        w.round(device).expect("still");
        assert_eq!(w.last_seq(), sent, "{cut}: device {device} publishes again");
    }
}

/// The threads that share the steps of one story: each builds its own devices.
const HANDS: usize = 12;

fn cut_everywhere(devices: usize, story: fn(&mut World) -> Story) {
    for folding in [0, devices] {
        for stops in [false, true] {
            std::thread::scope(|scope| {
                for first in 0..HANDS {
                    scope.spawn(move || {
                        for step in (first..).step_by(HANDS) {
                            if !cut_at(devices, folding, stops, step, story) {
                                assert!(step > 3, "the round did next to nothing");
                                break;
                            }
                        }
                    });
                }
            });
        }
    }
}

/// One cut and what follows it; false when the round ended before the cut.
fn cut_at(
    devices: usize,
    folding: usize,
    stops: bool,
    step: usize,
    story: fn(&mut World) -> Story,
) -> bool {
    let mut w = world(devices, folding);
    let told = story(&mut w);
    let fuse = Fuse::after(step, stops);
    // What the cut round answers is its own affair: what follows is what counts.
    let _ = cut_round(&mut w, told.device, &fuse, None);
    if !fuse.blown.load(Ordering::SeqCst) {
        return false;
    }
    let cut = format!("{folding} folding, stops {stops}, step {step}");
    settles(&mut w, &told, &cut);
    true
}

#[test]
fn a_cut_round_keeps_a_rename_made_here() {
    cut_everywhere(2, renamed_here);
}

#[test]
fn a_cut_round_keeps_a_rename_and_edit_made_here() {
    cut_everywhere(2, renamed_and_edited_here);
}

#[test]
fn a_cut_round_keeps_a_rename_made_elsewhere() {
    cut_everywhere(2, renamed_there);
}

/// The round is cut, the other device changes the spelling again, and the next round is cut
/// too: records of the first one are still to be replayed when the second renames.
#[test]
fn a_rename_changed_again_between_two_cuts_keeps_one_spelling() {
    // Ordinary disks: they keep a doubled name apart for longest.
    let folding = 0;
    {
        std::thread::scope(|scope| {
            for first in 0..HANDS {
                scope.spawn(move || {
                    for step in (first..).step_by(HANDS) {
                        // Every third step for the second cut: enough to meet each kind.
                        let mut again = step % 3;
                        loop {
                            let mut w = world(2, folding);
                            let mut told = renamed_there(&mut w);
                            let fuse = Fuse::after(step, true);
                            let _ = cut_round(&mut w, 1, &fuse, None);
                            if !fuse.blown.load(Ordering::SeqCst) {
                                return;
                            }
                            w.round(0).expect("reads what was sent");
                            futures::executor::block_on(w.devices[0].vault.rename(
                                &VaultPath::new("Dir/Trial.md").expect("a path"),
                                &VaultPath::new("Dir/TRIAL.md").expect("a path"),
                            ))
                            .expect("renamed again");
                            w.round(0).expect("sends");
                            told.files = Story::renamed(1, "Dir/TRIAL.md", &[]).files;
                            let fuse = Fuse::after(again, true);
                            let _ = cut_round(&mut w, 1, &fuse, None);
                            if !fuse.blown.load(Ordering::SeqCst) {
                                break;
                            }
                            // A third spelling, met by a round that removes and skips nothing.
                            w.round(0).expect("reads");
                            futures::executor::block_on(w.devices[0].vault.rename(
                                &VaultPath::new("Dir/TRIAL.md").expect("a path"),
                                &VaultPath::new("Dir/triAL.md").expect("a path"),
                            ))
                            .expect("renamed a third time");
                            w.round(0).expect("sends");
                            told.files = Story::renamed(1, "Dir/triAL.md", &[]).files;
                            let cut = format!("{folding} folding, {step}, {again}");
                            let fuse = Fuse::after(usize::MAX, false);
                            let report = cut_round(&mut w, 1, &fuse, None).expect("round");
                            assert!(
                                report.remote_deletes.is_empty() && report.skipped_dirty.is_empty(),
                                "{cut}: {report:?}"
                            );
                            settles(&mut w, &told, &cut);
                            again += 3;
                        }
                    }
                });
            }
        });
    }
}

#[test]
fn a_cut_round_over_two_heads_keeps_one_spelling() {
    cut_everywhere(3, two_heads);
}

/// The merge of two heads cannot write the note: the person typed in it. What is published
/// has one spelling, and the next round merges what was typed, also when the merge was only
/// sent by that round.
#[test]
fn typing_during_a_two_head_merge_keeps_every_text_under_one_name() {
    for folding in [0, 3] {
        for send_fails in [false, true] {
            let mut w = world(3, folding);
            let mut told = two_heads(&mut w);
            told.texts = &["two typed", "three from the second"];
            let typing = AtomicBool::new(true);
            if send_fails {
                w.h.arm_manifest_failure();
            }
            let fuse = Fuse::after(usize::MAX, false);
            let round = cut_round(&mut w, 2, &fuse, Some(&typing));
            assert!(!typing.load(Ordering::SeqCst), "nothing was written");
            match round {
                Ok(report) if !send_fails => {
                    assert!(!report.skipped_dirty.is_empty(), "{report:?}");
                }
                Err(_) if send_fails => {}
                other => panic!("send fails {send_fails}: {other:?}"),
            }
            w.h.disarm_manifest_failure();
            let cut = format!("{folding} folding, send fails {send_fails}");
            // The one that typed goes first, as it would.
            w.round(2).expect("merges what was typed");
            settles(&mut w, &told, &cut);
        }
    }
}

#[test]
fn a_cut_round_keeps_twins_apart() {
    cut_everywhere(2, twins);
}

#[test]
fn a_cut_round_follows_a_number_given_elsewhere() {
    cut_everywhere(3, numbered_elsewhere);
}

/// Rule 5: the edit follows its note to the numbered name, also where that was edited since.
#[test]
fn an_edit_follows_its_note_to_the_numbered_name() {
    for folding in [0, 3] {
        for story in [numbered_elsewhere, numbered_and_edited_elsewhere] {
            let mut w = world(3, folding);
            let told = story(&mut w);
            w.round(told.device).expect("follows");
            settles(&mut w, &told, &format!("{folding} folding"));
        }
    }
}

/// A third device synced the later note before it had a number, and the writer edited it
/// before merging: no list ever had the numbered name with the text the third one synced.
#[test]
fn a_third_devices_edit_follows_its_note_to_the_number() {
    for folding in [0, 3] {
        let mut w = world(3, folding);
        w.write(1, "dir/meeting.md", "lower\n\nmore\n\nend\n");
        w.round(1).expect("sends");
        let first = w.rows_after(0).last().expect("a row").1;
        w.round(2).expect("has the later note only");
        w.write(0, "dir/Meeting.md", "upper\n\nmore\n\nend\n");
        w.h.server.lock().unwrap().hidden_rows.push(first);
        w.round(0).expect("sends beside it");
        w.h.server.lock().unwrap().hidden_rows.clear();
        edit(&w, 1, "dir/meeting.md", "end", "end of my own");
        w.round(1).expect("merges and numbers");
        edit(&w, 2, "dir/meeting.md", "more", "more from the third");
        for _ in 0..4 {
            for device in [2, 0, 1] {
                w.round(device).expect("syncs");
            }
        }
        for device in 0..3 {
            let notes: Vec<String> = files_in(&w.devices[device].vault)
                .iter()
                .map(|path| w.read(device, path))
                .collect();
            let holds = |word: &str| notes.iter().find(|note| note.contains(word));
            let edited = holds("more from the third").expect("the edit is kept");
            assert!(
                edited.contains("lower") && !edited.contains("upper"),
                "{folding} folding, device {device}: {notes:?}"
            );
        }
    }
}

/// Three devices name a new note at once, two of them publishing beside each other.
#[test]
fn notes_of_one_name_published_at_once_all_stay() {
    for folding in [0, 3] {
        let mut w = world(3, folding);
        w.write(0, "dir/Meeting.md", "upper\n");
        w.write(1, "dir/meeting.md", "lower\n");
        w.write(2, "dir/MEETING.md", "shouted\n");
        at_once(&mut w);
        for _ in 0..4 {
            for device in [2, 0, 1] {
                w.round(device).expect("syncs");
            }
        }
        let files = files_in(&w.devices[0].vault);
        spelled_once(files.iter().map(String::as_str), "the first");
        assert_eq!(files.len(), 6, "{files:?}");
        for device in 0..3 {
            assert_eq!(files_in(&w.devices[device].vault), files);
            let all = w.all_of(device);
            for text in ["upper", "lower", "shouted"] {
                assert_eq!(all.matches(text).count(), 1, "device {device}: {all}");
            }
        }
    }
}

// Review probes (throwaway).

#[test]
fn a_device_away_over_two_removals_syncs_again() {
    let mut w = World::new(4);
    w.write(0, "a.md", "one\n");
    w.round(0).expect("sent");
    w.round(1).expect("has it");
    w.write(0, "a.md", "one\ntwo\n");
    w.round(0).expect("sent");
    w.remove(0, 2).expect("removed");
    w.write(0, "a.md", "one\ntwo\nthree\n");
    w.round(0).expect("sent");
    w.remove(0, 3).expect("removed");
    for _ in 0..3 {
        w.round(1).expect("goes on");
    }
    assert_eq!(w.library(1), w.library(0));
}

#[test]
fn a_device_that_only_missed_the_removal_syncs_again() {
    let mut w = World::new(3);
    w.write(0, "a.md", "one\n");
    w.round(0).expect("sent");
    w.round(1).expect("has it");
    w.remove(0, 2).expect("removed");
    for _ in 0..3 {
        w.round(1).expect("goes on");
    }
    assert_eq!(w.library(1), w.library(0));
}

#[test]
fn a_switch_of_history_cut_anywhere_is_taken_up_again() {
    for stops in [false, true] {
        for after in 0.. {
            let mut w = World::new(3);
            w.write(1, "a.md", "one\n");
            w.round(1).expect("sent");
            w.round(0).expect("has it");
            w.remove(0, 2).expect("removed");
            w.write(0, "a.md", "one\ntwo\n");
            w.round(0).expect("sent");
            let fuse = Fuse::after(after, stops);
            let _ = cut_round(&mut w, 1, &fuse, None);
            for _ in 0..3 {
                w.round(1)
                    .unwrap_or_else(|e| panic!("after {after}, stops {stops}: {e}"));
            }
            assert_eq!(w.library(1), w.library(0), "after {after}, stops {stops}");
            if !fuse.blown.load(Ordering::SeqCst) {
                break;
            }
        }
    }
}

/// The last list was stored, its reply was lost, a device was removed, and
/// sending it again is answered "busy".
#[test]
fn a_list_sent_without_an_answer_before_a_removal_is_no_rollback() {
    let mut w = World::new(3);
    w.write(1, "a.md", "one\n");
    w.h.server.lock().unwrap().lose_manifest_reply = true;
    let _ = w.round(1);
    w.remove(0, 2).expect("removed");
    w.h.refuse_manifests(Some((503, "unavailable")));
    let first = w.round(1);
    w.h.refuse_manifests(None);
    let second = w.round(1);
    let third = w.round(1);
    assert!(
        first.is_ok() && second.is_ok() && third.is_ok(),
        "{first:?} {second:?} {third:?}"
    );
}

/// An older app joining, where the feed has a change of a newer version
/// before the head the adding device gave.
#[test]
fn a_new_device_that_meets_a_newer_change_first_asks_for_the_update() {
    let mut w = World::new(2);
    w.send_newer(1);
    let newer = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows = vec![newer];
    w.write(0, "a.md", "after\n");
    w.round(0).expect("sent");
    let added = w.add(0);
    w.h.server.lock().unwrap().hidden_rows.clear();
    let report = w.with(added, |e| futures::executor::block_on(e.sync_round()));
    assert!(
        matches!(&report, Ok(report) if report.stopped_unknown_version),
        "{report:?}"
    );
}
