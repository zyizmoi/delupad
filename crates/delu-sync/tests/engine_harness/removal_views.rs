//! A dishonest server's change feeds: one per device, each append-only and
//! numbered in order, so a device sees no history go back. What goes into a
//! feed, when and in what order, is the server's choice: it withholds rows,
//! shows them late and shuffled, and shows one again under a new number.

use std::collections::{BTreeMap, BTreeSet};

use delu_crypt::{BlobId, VaultId};
use delu_sync_server::{MemoryStore, Store};

use super::LcgRandom;
use delu_ports::RandomSource;

/// Feed numbers start here, above any the store gives, so that the store
/// never takes a removal for one made from an old view.
const BASE: usize = 1_000_000;

pub(super) struct Views {
    pub(super) vault_id: VaultId,
    feeds: BTreeMap<String, Vec<(BlobId, u8)>>,
    /// Rows a device is not shown until it is released.
    held: BTreeMap<String, BTreeSet<BlobId>>,
    order: LcgRandom,
    /// Whether rows the server has since lost stay listed, their content gone.
    lists_lost: bool,
}

impl Views {
    pub(super) fn new(vault_id: VaultId, seed: u64) -> Self {
        Self {
            vault_id,
            feeds: BTreeMap::new(),
            held: BTreeMap::new(),
            order: LcgRandom::new(seed.wrapping_mul(7919) + 3),
            lists_lost: seed % 2 == 1,
        }
    }

    fn pick(&mut self, below: usize) -> usize {
        let mut bytes = [0; 8];
        self.order.fill(&mut bytes).expect("random");
        usize::try_from(u64::from_le_bytes(bytes) % below.max(1) as u64).expect("small")
    }

    pub(super) fn hold(&mut self, device: &str, blobs: impl IntoIterator<Item = BlobId>) {
        self.held.entry(device.into()).or_default().extend(blobs);
    }

    pub(super) fn release(&mut self, device: &str) {
        self.held.remove(device);
    }

    pub(super) fn release_all(&mut self) {
        self.held.clear();
    }

    /// Shows `device` a row it was shown before, under a new number.
    pub(super) fn again(&mut self, device: &str) -> bool {
        let len = self.feeds.get(device).map_or(0, Vec::len);
        if len == 0 {
            return false;
        }
        let at = self.pick(len);
        let feed = self.feeds.entry(device.into()).or_default();
        let row = feed[at];
        feed.push(row);
        true
    }

    /// The reply to a feed read, with this device's rows in place of the
    /// store's.
    pub(super) fn page(
        &mut self,
        store: &MemoryStore,
        device: &str,
        path: &str,
        reply: Vec<u8>,
    ) -> Vec<u8> {
        let Some((_, query)) = path.split_once("/changes?since=") else {
            return reply;
        };
        let since: usize = query
            .split('&')
            .next()
            .and_then(|s| s.parse().ok())
            .expect("a cursor");
        // A cursor from before this feed counted as the store does.
        let since = since.checked_sub(BASE).unwrap_or(since);
        let (rows, _) = store.changes(&self.vault_id, 0, 100_000);
        let seen: BTreeSet<BlobId> = self
            .feeds
            .get(device)
            .into_iter()
            .flatten()
            .map(|(blob, _)| *blob)
            .collect();
        let held = self.held.get(device).cloned().unwrap_or_default();
        let mut news: Vec<(BlobId, u8)> = rows
            .iter()
            .filter(|row| !seen.contains(&row.blob_id) && !held.contains(&row.blob_id))
            .map(|row| (row.blob_id, row.kind))
            .collect();
        for i in (1..news.len()).rev() {
            let j = self.pick(i + 1);
            news.swap(i, j);
        }
        let feed = self.feeds.entry(device.into()).or_default();
        feed.extend(news);
        let from = since.min(feed.len());
        let to = (from + 500).min(feed.len());
        // Reordered and held back, never made up. In even seeds a row the server
        // has since lost is not listed again, its number left unused.
        let there: BTreeSet<BlobId> = rows.iter().map(|row| row.blob_id).collect();
        let changes: Vec<serde_json::Value> = (BASE + from + 1..)
            .zip(&feed[from..to])
            .filter(|(_, (blob, _))| self.lists_lost || there.contains(blob))
            .map(|(seq, (blob, kind))| {
                serde_json::json!({
                    "seq": seq, "blob_id": blob.to_string(), "size": 0, "kind": kind,
                })
            })
            .collect();
        let mut page: serde_json::Value = serde_json::from_slice(&reply).expect("a page");
        page["changes"] = changes.into();
        page["next_cursor"] = (BASE + to).to_string().into();
        page["has_more"] = (to < feed.len()).into();
        page.to_string().into_bytes()
    }
}
