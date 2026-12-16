//! Shared fixture: a small linked vault.
#![allow(dead_code, reason = "each test binary uses a different part")]

use delu_core::{VaultPath, Workspace};
use delu_ports::{FixedClock, MemoryVault, SeqUlidGen};
use futures::executor::block_on;

pub type Ws = Workspace<MemoryVault, FixedClock, SeqUlidGen>;

pub const ESSAY: &str = "---\ntags: [housing, policy]\n---\n# Parking Essay\n\nDevelopers will build exactly as much parking as their tenants are willing to pay for. Scrap the mandates.\n\nSecond paragraph about [[Zoning]] and [[Missing Note]].\n";
pub const QUOTE: &str = "exactly as much parking";

pub fn fixture() -> MemoryVault {
    let v = MemoryVault::new();
    let files = [
        (
            "Home.md",
            "# Home\n\nStart with [[Parking Essay]] and [[ideas/Zoning|zoning notes]]. Also [[zoning]].\n\n#index\n",
        ),
        ("Essays/Parking Essay.md", ESSAY),
        (
            "Zoning.md",
            "# Zoning\n\nRoot zoning note. See [[parking essay#Intro|the essay]]. #housing\n",
        ),
        (
            "ideas/Zoning.md",
            "# Zoning ideas\n\nA deeper note. Back to [[Home]].\n",
        ),
        ("Old Name.md", "# Old Name\n\nSome text about cities.\n"),
        (
            "Reading List.md",
            "# Reading List\n\nRead [[Old Name]] next.\n",
        ),
        (
            "Journal/2026-01-01.md",
            "# Day one\n\nStarted. [next](2026-01-02.md)\n",
        ),
        (
            "Journal/2026-01-02.md",
            "# Day two\n\nBack to [prev](2026-01-01.md) and [home](../Home.md).\n",
        ),
        // Not notes:
        (".obsidian/workspace.md", "# Ignored"),
        (".git/notes.md", "# Ignored"),
        (".delu/annotations/stray.md", "# Ignored"),
        ("data.txt", "not markdown"),
    ];
    for (p, t) in files {
        v.put(p, t).unwrap();
    }
    v
}

pub fn open(vault: MemoryVault) -> Ws {
    block_on(Workspace::open(
        vault,
        FixedClock::new(1_000),
        SeqUlidGen::new(),
    ))
    .unwrap()
}

pub fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

/// Char range of the first occurrence of `quote` in `text`.
pub fn span(text: &str, quote: &str) -> (usize, usize) {
    let byte = text.find(quote).unwrap();
    let start = text[..byte].chars().count();
    (start, start + quote.chars().count())
}

/// Index of the block whose text contains `needle`.
pub fn block_with(text: &str, needle: &str) -> usize {
    delu_md::parse(text)
        .blocks()
        .iter()
        .position(|b| b.text.contains(needle))
        .unwrap()
}
