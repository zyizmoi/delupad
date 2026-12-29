//! What the server may clear (sync-clearing.md §3) leaves nothing a new
//! device or the recovery key needs.

use super::*;

impl World {
    /// Takes from the server all content no file of device 0 names. Returns how
    /// many objects went.
    fn clear_old_content(&mut self) -> usize {
        let state = self.saved_state(0);
        let current: BTreeSet<String> = state["snapshot"]
            .as_object()
            .expect("files")
            .values()
            .flat_map(|entry| entry["b"].as_array().expect("blobs"))
            .map(|blob| blob.as_str().expect("id").to_owned())
            .collect();
        let old: Vec<BlobId> = self
            .rows_after(0)
            .into_iter()
            .map(|(_, blob)| blob)
            .filter(|blob| {
                let sealed = self.h.stored_blob(&self.vault_id, blob);
                parse_header(&sealed).expect("envelope").kind_byte == Kind::DataBlob.byte()
                    && !current.contains(&blob.to_string())
            })
            .collect();
        let gone = old.iter().map(|blob| (*blob, None));
        self.h.server.lock().unwrap().served.extend(gone);
        old.len()
    }

    /// Enough changes that a summary follows.
    fn past_a_summary(&mut self, round: usize) {
        for n in 0..103 {
            self.write(0, "busy.md", &format!("line {round} {n}\n"));
            self.round(0).expect("sent");
        }
    }
}

#[test]
fn with_all_old_content_gone_a_new_device_and_the_recovery_key_open_the_library() {
    for removal in [false, true] {
        let mut w = World::new(3);
        w.ballast();
        w.write(0, "gone.md", "deleted later\n");
        w.past_a_summary(0);
        w.round(1).expect("reads");
        if removal {
            w.remove(1, 2).expect("removed");
            w.round(0).expect("follows");
        }
        futures::executor::block_on(
            w.devices[0]
                .vault
                .remove(&VaultPath::new("gone.md").expect("path")),
        )
        .expect("deleted");
        w.past_a_summary(1);
        assert!(w.clear_old_content() > 0);

        let added = w.add(0);
        w.round(added).expect("joins");
        assert_eq!(w.library(added), w.library(0), "removal {removal}");
        w.round(0).expect("round");
        assert!(!w.library(0).iter().any(|(path, _)| path == "gone.md"));
        let back = w.recover().expect("recovers");
        w.round(back).expect("reads");
        assert_eq!(w.library(back), w.library(0), "removal {removal}");
    }
}
