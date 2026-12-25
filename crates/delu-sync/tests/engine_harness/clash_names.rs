//! What a device is told when a clash pair is written into one of its notes
//! (docs/spec/sync-clash-and-caret.md §2.4): what the note read before, and who
//! else is in the library. The devices talk to the self-host server on loopback.

use delu_crypt::device_fingerprint_text;
use delu_sync::client::RemovedDevice;
use delu_sync::{OwnVersion, own_versions};

use super::*;

/// One device and what it keeps between rounds.
struct Device {
    name: &'static str,
    secrets: MemorySecretStore,
    state: MemorySyncStateStore,
    vault: MemoryVault,
    history: RecordingHistory,
}

impl Device {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            secrets: MemorySecretStore::new(),
            state: MemorySyncStateStore::new(),
            vault: MemoryVault::new(),
            history: RecordingHistory::default(),
        }
    }

    /// The last clash written here: what it read before, what it read after,
    /// and the devices it was told.
    fn written(&self) -> ClashWrite {
        self.history
            .written
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a clash was written")
    }

    /// What this device takes for its own words in that write.
    fn own(&self) -> Vec<OwnVersion> {
        let (old, new, devices) = self.written();
        own_versions(&old, &new, devices.never_a_third)
    }
}

/// A library and the devices in it, the first the one that made it.
struct Library {
    h: Harness,
    vault_id: VaultId,
    seeds: u64,
    _server: real_server::Running,
    _folder: tempfile::TempDir,
}

impl Library {
    /// Every device holds "line" and is in the others' lists.
    fn new(devices: &mut [&mut Device]) -> Self {
        let h = Harness::new();
        let folder = tempfile::tempdir().expect("a data folder");
        let server = real_server::Running::start(&h, folder.path());
        let mut rng = LcgRandom::new(11);
        let first = &*devices[0];
        seed(&first.vault, "a.md", b"line\n");
        let mut client = h.client(&first.secrets, &mut rng, first.name);
        let created = create_sync(&mut client);
        let mut library = Self {
            h,
            vault_id: created.session.vault_id,
            seeds: 100,
            _server: server,
            _folder: folder,
        };
        library.round(devices[0]);
        for joining in 1..devices.len() {
            let mut session = library.session(devices[0]);
            let (mut rng_a, mut rng_b) = (library.rng(), library.rng());
            pair_b(
                &library.h,
                &devices[0].secrets,
                &devices[joining].secrets,
                &mut rng_a,
                &mut rng_b,
                &mut session,
            );
            library.round(devices[joining]);
        }
        for device in devices.iter() {
            library.round(device);
        }
        library
    }

    fn rng(&mut self) -> LcgRandom {
        self.seeds += 1;
        LcgRandom::new(self.seeds * 2 + 5001)
    }

    fn session(&mut self, device: &Device) -> VaultSession {
        let mut rng = self.rng();
        let mut client = self.h.client(&device.secrets, &mut rng, device.name);
        futures::executor::block_on(client.load_session(self.vault_id))
            .expect("load")
            .expect("enrolled")
    }

    fn round(&mut self, device: &Device) {
        self.h.wait_a_minute();
        let session = self.session(device);
        let mut rng = self.rng();
        round(&mut engine(
            &self.h,
            &device.secrets,
            &device.vault,
            &device.state,
            &mut rng,
            device.history.clone(),
            device.name,
            session,
        ));
    }

    /// Both rewrite the line; `first` sends, `merger` merges and `first` pulls.
    fn clash(&mut self, first: &Device, merger: &Device) {
        for device in [first, merger] {
            seed(
                &device.vault,
                "a.md",
                format!("from {}\n", device.name).as_bytes(),
            );
        }
        self.round(first);
        self.round(merger);
        self.round(first);
    }
}

fn own(mine: &str, theirs: &str) -> OwnVersion {
    OwnVersion {
        mine: format!("from {mine}"),
        theirs: format!("from {theirs}"),
    }
}

fn two(other: &str, never_a_third: bool) -> LibraryDevices {
    LibraryDevices {
        other: Some(other.to_owned()),
        never_a_third,
    }
}

#[test]
fn the_pulling_device_knows_its_own_words() {
    for (first, merger) in [("Laptop", "Phone"), ("Phone", "Laptop")] {
        let (mut a, mut b) = (Device::new(first), Device::new(merger));
        let mut library = Library::new(&mut [&mut a, &mut b]);
        library.clash(&a, &b);
        assert_eq!(a.own(), [own(first, merger)], "the pulling device");
        assert_eq!(a.written().2, two(merger, true));
        assert_eq!(b.own(), [own(merger, first)], "the merging device");
        assert_eq!(b.written().2, two(first, true));
    }
}

#[test]
fn a_write_without_a_clash_is_not_told() {
    let (mut a, mut b) = (Device::new("Laptop"), Device::new("Phone"));
    let mut library = Library::new(&mut [&mut a, &mut b]);
    seed(&a.vault, "a.md", b"changed\n");
    library.round(&a);
    library.round(&b);
    assert_eq!(read_text(&b.vault, "a.md"), "changed\n");
    assert!(b.history.written.lock().unwrap().is_empty());
}

#[test]
fn a_third_device_names_nobody() {
    let (mut a, mut b, mut c) = (
        Device::new("Laptop"),
        Device::new("Phone"),
        Device::new("Tablet"),
    );
    let mut library = Library::new(&mut [&mut a, &mut b, &mut c]);
    library.clash(&a, &b);
    library.round(&c);
    assert_eq!(c.written().2, LibraryDevices::default());
    assert_eq!(c.own(), [], "it wrote neither version");
}

#[test]
fn with_three_devices_no_name_is_guessed() {
    let (mut a, mut b, mut c) = (
        Device::new("Laptop"),
        Device::new("Phone"),
        Device::new("Tablet"),
    );
    let mut library = Library::new(&mut [&mut a, &mut b, &mut c]);
    library.clash(&a, &b);
    assert_eq!(a.written().2, LibraryDevices::default());
    assert_eq!(
        a.own(),
        [own("Laptop", "Phone")],
        "its words are still known"
    );
    // The third goes: two devices again, but there was a third.
    let gone = RemovedDevice {
        fingerprint: device_fingerprint_text(&library.session(&c).identity.ed_pub()),
        name: "Tablet".into(),
    };
    library.h.wait_a_minute();
    let session = library.session(&a);
    let mut rng = library.rng();
    futures::executor::block_on(
        engine(
            &library.h,
            &a.secrets,
            &a.vault,
            &a.state,
            &mut rng,
            a.history.clone(),
            a.name,
            session,
        )
        .remove_devices(&[gone]),
    )
    .expect("removed");
    library.round(&b);
    library.clash(&a, &b);
    assert_eq!(a.written().2, two("Phone", false));
    assert_eq!(b.written().2, two("Laptop", false));
}
