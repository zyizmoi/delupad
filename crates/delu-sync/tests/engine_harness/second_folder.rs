//! What a device remembers of its last sync is one folder's. Shown another
//! folder, a copy, or an older backup, it must remember nothing: a file the
//! folder lacks would otherwise be deleted on the other devices.

use super::*;

const NOTES: usize = 10;

/// A laptop and a phone that hold the same ten notes.
struct Pair {
    h: Harness,
    s: Stores,
    names: Vec<String>,
    created: delu_sync::client::PreparedVault,
}

fn text(path: &str) -> String {
    format!("the note {path}\n")
}

fn paired() -> Pair {
    let h = Harness::new();
    let mut s = Stores::new();
    let names = notes(NOTES);
    for path in &names {
        seed(&s.vault_a, path, text(path).as_bytes());
    }
    let mut client = h.client(&s.secrets_a, &mut s.rng_a, "Laptop");
    let mut created = create_sync(&mut client);
    pair_b(
        &h,
        &s.secrets_a,
        &s.secrets_b,
        &mut s.rng_a,
        &mut s.rng_b,
        &mut created.session,
    );
    Pair {
        h,
        s,
        names,
        created,
    }
}

/// One round of a device in `vault`, with a session and an engine of its
/// own, as the app makes them for every round.
fn sync<V: Vault + Sync>(
    h: &Harness,
    secrets: &MemorySecretStore,
    vault: &V,
    state: &(dyn SyncStateStore + Send + Sync),
    vault_id: VaultId,
) -> Result<(), String> {
    h.wait_a_minute();
    let mut rng = LcgRandom::new(u64::try_from(h.clock.now_ms()).unwrap_or(1));
    let session =
        futures::executor::block_on(h.client(secrets, &mut rng, "Device").load_session(vault_id))
            .expect("the key store")
            .expect("enrolled");
    let mut engine = engine(
        h,
        secrets,
        vault,
        state,
        &mut rng,
        RecordingHistory::default(),
        "Device",
        session,
    );
    futures::executor::block_on(engine.sync_round())
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

impl Pair {
    fn laptop<V: Vault + Sync>(&self, vault: &V) -> Result<(), String> {
        sync(
            &self.h,
            &self.s.secrets_a,
            vault,
            &self.s.state_a,
            self.created.session.vault_id,
        )
    }

    fn phone(&self) {
        sync(
            &self.h,
            &self.s.secrets_b,
            &self.s.vault_b,
            &self.s.state_b,
            self.created.session.vault_id,
        )
        .expect("the phone's round");
    }

    /// Every one of the ten notes is still on the phone, with its own text.
    fn assert_the_phone_lost_nothing(&self) {
        let gone: Vec<&str> = self
            .names
            .iter()
            .filter(|path| !read_text(&self.s.vault_b, path).contains(&text(path)))
            .map(String::as_str)
            .collect();
        assert!(gone.is_empty(), "lost or replaced on the phone: {gone:?}");
    }
}

fn files(vault: &MemoryVault) -> Vec<(VaultPath, Vec<u8>)> {
    futures::executor::block_on(async {
        let mut all = Vec::new();
        for path in vault.list("").await.unwrap() {
            let bytes = vault.read(&path).await.unwrap();
            all.push((path, bytes));
        }
        all
    })
}

/// Everything in `from`, the folder's own hidden files too.
fn copy_of(from: &MemoryVault) -> MemoryVault {
    let to = MemoryVault::new();
    for (path, bytes) in files(from) {
        futures::executor::block_on(to.write(&path, &bytes)).unwrap();
    }
    to
}

fn remove(vault: &MemoryVault, path: &str) {
    futures::executor::block_on(vault.remove(&VaultPath::new(path).unwrap())).unwrap();
}

/// A folder at a place on the device, beside the other folders there.
struct Placed<'a> {
    inner: &'a MemoryVault,
    place: &'a str,
    others: &'a [(&'a str, &'a MemoryVault)],
}

impl Vault for Placed<'_> {
    fn place(&self) -> Option<String> {
        Some(self.place.to_owned())
    }
    fn read_at<'a>(
        &'a self,
        place: &'a str,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        let there = self.others.iter().find(|(at, _)| *at == place);
        Box::pin(async move {
            match there {
                Some((_, vault)) => match vault.read(path).await {
                    Ok(bytes) => Ok(Some(bytes)),
                    Err(PortError::NotFound(_)) => Ok(None),
                    Err(error) => Err(error),
                },
                None => Ok(None),
            }
        })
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
        self.inner.write(path, bytes)
    }
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.append(path, bytes)
    }
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.remove(path)
    }
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.rename(from, to)
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
}

/// A copy taken after the last round holds the same mark. While the original
/// is still there, it is not the folder.
#[test]
fn a_copy_of_the_folder_is_not_the_folder() {
    let p = paired();
    let original = &p.s.vault_a;
    p.laptop(&Placed {
        inner: original,
        place: "a",
        others: &[],
    })
    .unwrap();
    p.phone();

    let copy = copy_of(original);
    remove(&copy, &p.names[0]);
    remove(&copy, &p.names[1]);
    let there = [("a", original)];
    p.laptop(&Placed {
        inner: &copy,
        place: "b",
        others: &there,
    })
    .unwrap();
    p.phone();
    p.assert_the_phone_lost_nothing();
}

/// A folder moved or renamed keeps its record, under a new identity too: what
/// was deleted in it since is still a deletion, and does not come back.
#[test]
fn a_moved_folder_keeps_its_record() {
    let p = paired();
    p.laptop(&Placed {
        inner: &p.s.vault_a,
        place: "a",
        others: &[],
    })
    .unwrap();
    p.phone();

    let moved = copy_of(&p.s.vault_a);
    remove(&moved, &p.names[0]);
    // Shown again with the key: the device gets a new identity.
    let mut rng = LcgRandom::new(33);
    let mut client = p.h.client(&p.s.secrets_a, &mut rng, "Laptop");
    futures::executor::block_on(
        client.recover(p.created.session.vault_id, &p.created.recovery_key),
    )
    .expect("key");
    p.laptop(&Placed {
        inner: &moved,
        place: "b",
        others: &[],
    })
    .unwrap();
    p.phone();
    assert_eq!(read(&p.s.vault_b, &p.names[0]), None);
    assert_eq!(read(&moved, &p.names[0]), None);
}

/// The folder put back from a backup made before its last rounds: the notes
/// added since are not deleted, and the newer texts are not replaced.
#[test]
fn a_folder_restored_from_an_older_backup_deletes_nothing() {
    let p = paired();
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    let backup = files(&p.s.vault_a);

    seed(&p.s.vault_a, "added.md", b"added since\n");
    seed(&p.s.vault_a, &p.names[0], b"written since\n");
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    assert_eq!(read_text(&p.s.vault_b, "added.md"), "added since\n");

    for (path, _) in files(&p.s.vault_a) {
        remove(&p.s.vault_a, path.as_str());
    }
    for (path, bytes) in backup {
        futures::executor::block_on(p.s.vault_a.write(&path, &bytes)).unwrap();
    }
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();

    assert_eq!(read_text(&p.s.vault_b, "added.md"), "added since\n");
    let held: Vec<String> = files(&p.s.vault_b)
        .into_iter()
        .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    assert!(held.iter().any(|t| t.contains("written since")), "{held:?}");
}

/// A state store that does not take the record, as if the app was stopped
/// before the end of a round: the journal stays.
struct NoRecord<'a>(&'a MemorySyncStateStore);

impl SyncStateStore for NoRecord<'_> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.0.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        if key.starts_with("state/") {
            return Box::pin(async { Err(PortError::Io("stopped".into())) });
        }
        self.0.put(key, bytes)
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.0.delete(key)
    }
}

/// A round stopped after it applied leaves records in the journal. Another
/// folder does not take them for its own.
#[test]
fn another_folders_journal_is_not_replayed() {
    let p = paired();
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    seed(&p.s.vault_b, "one.md", b"one\n");
    seed(&p.s.vault_b, "two.md", b"two\n");
    p.phone();

    let stopped = sync(
        &p.h,
        &p.s.secrets_a,
        &p.s.vault_a,
        &NoRecord(&p.s.state_a),
        p.created.session.vault_id,
    );
    assert!(stopped.is_err());
    assert_eq!(read_text(&p.s.vault_a, "one.md"), "one\n");

    let second = MemoryVault::new();
    for path in &p.names {
        seed(&second, path, text(path).as_bytes());
    }
    p.laptop(&second).unwrap();
    p.phone();
    assert_eq!(read_text(&p.s.vault_b, "one.md"), "one\n");
    assert_eq!(read_text(&p.s.vault_b, "two.md"), "two\n");
}

/// The folder is marked before the record is saved. A stop between the two
/// leaves the record that is there still the folder's: what was deleted since
/// stays deleted.
#[test]
fn a_stop_between_the_mark_and_the_record_keeps_the_record() {
    let p = paired();
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    remove(&p.s.vault_a, &p.names[0]);
    let stopped = sync(
        &p.h,
        &p.s.secrets_a,
        &p.s.vault_a,
        &NoRecord(&p.s.state_a),
        p.created.session.vault_id,
    );
    assert!(stopped.is_err());

    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    assert_eq!(read(&p.s.vault_a, &p.names[0]), None);
    assert_eq!(read(&p.s.vault_b, &p.names[0]), None);
}

/// Stopped while a second folder was taking the record over: the mark it was
/// left with is not the first folder's, so the record there is not read as its.
#[test]
fn a_second_folder_stopped_while_taking_over_remembers_nothing() {
    let p = paired();
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();

    let second = MemoryVault::new();
    seed(&second, &p.names[0], text(&p.names[0]).as_bytes());
    let stopped = sync(
        &p.h,
        &p.s.secrets_a,
        &second,
        &NoRecord(&p.s.state_a),
        p.created.session.vault_id,
    );
    assert!(stopped.is_err());
    p.laptop(&second).unwrap();
    p.phone();
    p.assert_the_phone_lost_nothing();
}

/// Another sync tool that copies a folder between two devices copies both
/// marks: each device reads its own.
#[test]
fn a_mark_another_device_brought_is_left_alone() {
    let p = paired();
    p.laptop(&p.s.vault_a).unwrap();
    p.phone();
    for (path, bytes) in files(&p.s.vault_a) {
        if path.as_str().starts_with(".delu/library/sync-mark-") {
            futures::executor::block_on(p.s.vault_b.write(&path, &bytes)).unwrap();
        }
    }
    remove(&p.s.vault_b, &p.names[0]);
    p.phone();
    p.laptop(&p.s.vault_a).unwrap();
    assert_eq!(read(&p.s.vault_a, &p.names[0]), None, "the delete arrived");
}

/// Review 3: the original renamed away or unplugged, a copy thinned by hand
/// afterwards cannot be told from the folder moved. It is opened on purpose,
/// and the other device keeps every note.
#[test]
fn review_a_thinned_copy_whose_original_is_away_deletes_nothing() {
    let p = paired();
    let original = &p.s.vault_a;
    p.laptop(&Placed {
        inner: original,
        place: "a",
        others: &[],
    })
    .unwrap();
    p.phone();

    let copy = copy_of(original);
    for path in &p.names[..4] {
        remove(&copy, path);
    }
    seed(&copy, &p.names[4], b"an older text\n");
    // Nothing is at "a" any more.
    p.laptop(&Placed {
        inner: &copy,
        place: "b",
        others: &[],
    })
    .unwrap();
    p.phone();
    p.assert_the_phone_lost_nothing();
}
