//! A round cut at each of its writes and requests, once as a single failure and once as a
//! device that stops there, on two and three devices, on disks that fold names and on ones
//! that do not. Every text written stays on every device, no list holds two spellings of one
//! name, and the rename is not taken back.

use std::sync::atomic::AtomicBool;

use delu_sync::engine::RoundReport;

use super::*;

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
    w.h.wait_a_minute();
    let session = w.session(device);
    let mut rng = w.rng();
    let kept = &w.devices[device];
    let http = Cut {
        inner: &w.h.http,
        fuse,
        types: None,
    };
    let vault = Cut {
        inner: &kept.vault,
        fuse,
        types,
    };
    let state = Cut {
        inner: &kept.state,
        fuse,
        types: None,
    };
    let mut engine = SyncEngine::new(
        &http,
        &kept.secrets,
        &vault,
        &state,
        &w.h.clock,
        &mut rng,
        RecordingHistory::default(),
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

/// Devices in step on a note and a file listed after it, the first `folding` of them on a
/// disk that takes two spellings for one file.
fn world(devices: usize, folding: usize) -> World {
    let mut w = World::new(devices);
    for device in w.devices.iter_mut().take(folding) {
        let disk = MemoryVault::folding(delu_sync::fold);
        for path in futures::executor::block_on(device.vault.list("")).expect("lists") {
            let bytes = read(&device.vault, path.as_str()).expect("reads");
            seed(&disk, path.as_str(), &bytes);
        }
        device.vault = disk;
    }
    w.write(0, "dir/trial.md", "one\n\ntwo\n\nthree\n");
    w.write(0, "z.md", "zed\n");
    for device in (0..devices).chain(0..devices) {
        w.round(device).expect("shared");
    }
    w
}

fn rename_note(w: &World, device: usize, to: &str) {
    futures::executor::block_on(w.devices[device].vault.rename(
        &VaultPath::new("dir/trial.md").expect("a path"),
        &VaultPath::new(to).expect("a path"),
    ))
    .expect("renamed");
}

fn edit(w: &World, device: usize, path: &str, from: &str, to: &str) {
    let text = w.read(device, path).replace(from, to);
    w.write(device, path, &text);
}

/// What was done before the round that is cut, and what has to be there afterwards.
struct Story {
    device: usize,
    name: &'static str,
    texts: &'static [&'static str],
}

/// The second device renames; the first one's edits reach it under the old name.
fn renamed_here(w: &mut World) -> Story {
    rename_note(w, 1, "Dir/Trial.md");
    edit(w, 0, "dir/trial.md", "one", "one from the first");
    edit(w, 0, "z.md", "zed", "zed from the first");
    w.round(0).expect("sends");
    Story {
        device: 1,
        name: "Dir/Trial.md",
        texts: &["one from the first", "zed from the first"],
    }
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
    Story {
        device: 1,
        name: "Dir/Trial.md",
        texts: &[
            "one from the first",
            "three from the second",
            "zed from the first",
        ],
    }
}

/// The first renames and the second edits, neither seeing the other: two heads, merged by
/// the third.
fn two_heads(w: &mut World) -> Story {
    rename_note(w, 0, "Dir/Trial.md");
    edit(w, 1, "dir/trial.md", "three", "three from the second");
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
    Story {
        device: 2,
        name: "Dir/Trial.md",
        texts: &["three from the second"],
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
    let files = [story.name, "z.md"];
    for device in 0..devices {
        let here = files_in(&w.devices[device].vault);
        let state = w.saved_state(device);
        let synced = state["snapshot"].as_object().expect("a list");
        spelled_once(
            synced.keys().map(String::as_str),
            &format!("{cut}: device {device}'s list"),
        );
        assert_eq!(here, files, "{cut}: device {device}");
        let all = w.all_of(device);
        for text in story.texts {
            assert!(
                all.contains(text),
                "{cut}: device {device} lost {text}: {all}"
            );
        }
        assert_eq!(all, w.all_of(0), "{cut}: device {device}");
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
                            told.name = "Dir/TRIAL.md";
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
                            told.name = "Dir/triAL.md";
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
