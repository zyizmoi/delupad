//! Deterministic synthetic notes.

/// Embedding width (matches the spec's 256-dim embeddings).
pub const EMBED_DIM: usize = 256;

/// xorshift64* generator.
#[derive(Clone, Debug)]
pub struct SimpleRng(u64);

impl SimpleRng {
    /// New generator; a zero seed is replaced.
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }
    /// Next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: u32) -> u32 {
        u32::try_from(self.next_u64() % u64::from(n.max(1))).unwrap_or(0)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// One note.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Node id (0..n).
    pub id: u32,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// L2-normalised embedding of `EMBED_DIM` floats.
    pub embedding: Vec<f32>,
}

/// Edge type, without payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelKind {
    /// Wikilink.
    LinksTo,
    /// Embedding similarity with a score.
    SimilarTo,
    /// Two passages pull against each other.
    Contradicts,
    /// The same question asked twice.
    SameQuestion,
    /// Note to tag.
    Tagged,
}

/// A typed edge with its payload.
#[derive(Clone, Debug, PartialEq)]
pub enum Edge {
    /// from links to to.
    LinksTo { from: u32, to: u32 },
    /// Similar, with a score in 0..1.
    SimilarTo { from: u32, to: u32, score: f32 },
    /// Contradiction with one verbatim quote from each note.
    Contradicts {
        from: u32,
        to: u32,
        quote_from: String,
        quote_to: String,
    },
    /// Same question.
    SameQuestion { a: u32, b: u32 },
    /// Note carries tag (tag ids start at the note count).
    Tagged { note: u32, tag: u32 },
}

impl Edge {
    /// The kind.
    pub fn kind(&self) -> RelKind {
        match self {
            Edge::LinksTo { .. } => RelKind::LinksTo,
            Edge::SimilarTo { .. } => RelKind::SimilarTo,
            Edge::Contradicts { .. } => RelKind::Contradicts,
            Edge::SameQuestion { .. } => RelKind::SameQuestion,
            Edge::Tagged { .. } => RelKind::Tagged,
        }
    }
    /// Endpoints as (source, target).
    pub fn ends(&self) -> (u32, u32) {
        match *self {
            Edge::LinksTo { from, to }
            | Edge::SimilarTo { from, to, .. }
            | Edge::Contradicts { from, to, .. } => (from, to),
            Edge::SameQuestion { a, b } => (a, b),
            Edge::Tagged { note, tag } => (note, tag),
        }
    }
}

/// Everything to load.
#[derive(Clone, Debug)]
pub struct Dataset {
    /// Notes with ids 0..n.
    pub notes: Vec<Note>,
    /// Number of tag nodes; tag ids are n..n+tags.
    pub tags: u32,
    /// All edges.
    pub edges: Vec<Edge>,
}

/// A changed note plus its new outgoing edges.
#[derive(Clone, Debug)]
pub struct NoteUpdate {
    /// New content (same id).
    pub note: Note,
    /// New LINKS_TO targets.
    pub links: Vec<u32>,
    /// New SIMILAR_TO targets with scores.
    pub similar: Vec<(u32, f32)>,
}

fn word(rng: &mut SimpleRng, vocab: u32) -> String {
    // Zipf-ish: cube of a uniform number skews to small indices.
    let u = rng.unit();
    let mut i = (u * u * u * vocab as f32) as u32;
    let mut w = String::from("k");
    loop {
        w.push((b'a' + (i % 26) as u8) as char);
        i /= 26;
        if i == 0 {
            break;
        }
    }
    w
}

fn sentence(rng: &mut SimpleRng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&word(rng, 4000));
    }
    s
}

fn embedding(rng: &mut SimpleRng, centroid: &[f32]) -> Vec<f32> {
    let mut v: Vec<f32> = centroid
        .iter()
        .map(|c| c + (rng.unit() - 0.5) * 0.9)
        .collect();
    normalise(&mut v);
    v
}

fn normalise(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= n);
}

impl Dataset {
    /// `n` notes in n/40 topic clusters, about 7 edges per note.
    pub fn generate(n: u32, seed: u64) -> Self {
        let mut rng = SimpleRng::new(seed);
        let clusters = (n / 40).max(4);
        let centroids: Vec<Vec<f32>> = (0..clusters)
            .map(|_| (0..EMBED_DIM).map(|_| rng.unit() - 0.5).collect())
            .collect();
        let cluster_of: Vec<u32> = (0..n).map(|_| rng.below(clusters)).collect();
        let notes: Vec<Note> = (0..n)
            .map(|id| Note {
                id,
                title: sentence(&mut rng, 5),
                body: sentence(&mut rng, 60),
                embedding: embedding(&mut rng, &centroids[cluster_of[id as usize] as usize]),
            })
            .collect();
        let tags = n / 20 + 5;
        let mut edges = Vec::new();
        let pick_near = |rng: &mut SimpleRng, id: u32| -> u32 {
            // 60%: a note id close by (cheap locality), else anywhere.
            if rng.below(10) < 6 {
                let off = rng.below(60);
                (id + off + 1) % n
            } else {
                rng.below(n)
            }
        };
        for id in 0..n {
            for _ in 0..3 {
                let to = pick_near(&mut rng, id);
                if to != id {
                    edges.push(Edge::LinksTo { from: id, to });
                }
            }
            for _ in 0..2 {
                let to = pick_near(&mut rng, id);
                if to != id {
                    edges.push(Edge::SimilarTo {
                        from: id,
                        to,
                        score: 0.6 + rng.unit() * 0.35,
                    });
                }
            }
            if rng.below(20) == 0 {
                let to = pick_near(&mut rng, id);
                if to != id {
                    edges.push(Edge::Contradicts {
                        from: id,
                        to,
                        quote_from: sentence(&mut rng, 12),
                        quote_to: sentence(&mut rng, 12),
                    });
                }
            }
            if rng.below(25) == 0 {
                let b = pick_near(&mut rng, id);
                if b != id {
                    edges.push(Edge::SameQuestion { a: id, b });
                }
            }
            for _ in 0..(1 + rng.below(2)) {
                edges.push(Edge::Tagged {
                    note: id,
                    tag: n + rng.below(tags),
                });
            }
        }
        Dataset { notes, tags, edges }
    }

    /// A replacement for note `id`: new text, a nudged embedding, three links, two similar.
    pub fn make_update(&self, id: u32, seed: u64) -> NoteUpdate {
        let mut rng = SimpleRng::new(seed ^ (u64::from(id) << 17));
        let n = self.notes.len() as u32;
        let old = &self.notes[id as usize];
        let mut e = old.embedding.clone();
        e.iter_mut().for_each(|x| *x += (rng.unit() - 0.5) * 0.05);
        normalise(&mut e);
        NoteUpdate {
            note: Note {
                id,
                title: sentence(&mut rng, 5),
                body: sentence(&mut rng, 60),
                embedding: e,
            },
            links: (0..3).map(|_| (id + 1 + rng.below(n - 1)) % n).collect(),
            similar: (0..2)
                .map(|_| ((id + 1 + rng.below(n - 1)) % n, 0.6 + rng.unit() * 0.35))
                .collect(),
        }
    }
}

/// A single long chain of `n` notes (LINKS_TO i to i+1): the stack-depth torture case.
pub fn chain_dataset(n: u32) -> Dataset {
    let mut ds = Dataset::generate(n.max(2), 7);
    ds.tags = 0;
    ds.edges = (0..n.saturating_sub(1))
        .map(|i| Edge::LinksTo { from: i, to: i + 1 })
        .collect();
    ds
}
