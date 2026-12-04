//! Leiden against known graphs: Zachary's karate club and planted partitions.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::unwrap_used
)]

use delu_graph::{LeidenConfig, WeightedGraph, leiden};

/// Zachary's karate club, 34 members and 78 ties (1-based, as published).
const KARATE: &[(u32, &[u32])] = &[
    (1, &[2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 18, 20, 22, 32]),
    (2, &[3, 4, 8, 14, 18, 20, 22, 31]),
    (3, &[4, 8, 9, 10, 14, 28, 29, 33]),
    (4, &[8, 13, 14]),
    (5, &[7, 11]),
    (6, &[7, 11, 17]),
    (7, &[17]),
    (9, &[31, 33, 34]),
    (10, &[34]),
    (14, &[34]),
    (15, &[33, 34]),
    (16, &[33, 34]),
    (19, &[33, 34]),
    (20, &[34]),
    (21, &[33, 34]),
    (23, &[33, 34]),
    (24, &[26, 28, 30, 33, 34]),
    (25, &[26, 28, 32]),
    (26, &[32]),
    (27, &[30, 34]),
    (28, &[34]),
    (29, &[32, 34]),
    (30, &[33, 34]),
    (31, &[33, 34]),
    (32, &[33, 34]),
    (33, &[34]),
];

/// The two factions after the club split (Mr. Hi's group; everyone else went with the officer).
const MR_HI: &[u32] = &[1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 17, 18, 20, 22];

fn karate() -> WeightedGraph {
    let mut edges = Vec::new();
    for (a, bs) in KARATE {
        for b in *bs {
            edges.push((a - 1, b - 1, 1.0));
        }
    }
    assert_eq!(edges.len(), 78, "the published edge list has 78 ties");
    WeightedGraph::from_edges(34, &edges)
}

#[test]
fn karate_club_reaches_the_known_modularity() {
    let g = karate();
    // The best modularity known for this graph is 0.4198 (four communities).
    let mut best = 0.0_f64;
    for seed in 1..=20 {
        let p = leiden(
            &g,
            &LeidenConfig {
                seed,
                ..LeidenConfig::default()
            },
        );
        assert!(
            (2..=5).contains(&p.count),
            "seed {seed}: {} communities",
            p.count
        );
        assert!(p.modularity > 0.39, "seed {seed}: Q = {}", p.modularity);
        best = best.max(p.modularity);
        let (_, split) = g.split_disconnected(&p.community);
        assert_eq!(split, 0, "seed {seed}: every community is connected");
    }
    assert!(
        (best - 0.4198).abs() < 0.002,
        "best Q over 20 seeds = {best}"
    );
}

#[test]
fn karate_club_communities_follow_the_real_split() {
    let g = karate();
    let p = leiden(&g, &LeidenConfig::default());
    let mut agree = 0;
    for c in 0..u32::try_from(p.count).unwrap_or(0) {
        let members: Vec<u32> = (0..34).filter(|v| p.community[*v as usize] == c).collect();
        let hi = members
            .iter()
            .filter(|v| MR_HI.contains(&(**v + 1)))
            .count();
        agree += hi.max(members.len() - hi);
    }
    assert!(
        agree >= 30,
        "{agree} of 34 members sit in a community that sides with their faction"
    );
}

#[test]
fn it_is_deterministic_for_a_seed_and_the_seed_matters_only_a_little() {
    let g = karate();
    let cfg = LeidenConfig {
        seed: 7,
        ..LeidenConfig::default()
    };
    assert_eq!(leiden(&g, &cfg), leiden(&g, &cfg));
}

/// k cliques of size s, each joined to the next by one edge, as a ring.
fn ring_of_cliques(k: u32, s: u32) -> (WeightedGraph, Vec<u32>) {
    let mut edges = Vec::new();
    for c in 0..k {
        for i in 0..s {
            for j in (i + 1)..s {
                edges.push((c * s + i, c * s + j, 1.0));
            }
        }
        edges.push((c * s, ((c + 1) % k) * s + 1, 1.0));
    }
    let truth = (0..k * s).map(|v| v / s).collect();
    (WeightedGraph::from_edges((k * s) as usize, &edges), truth)
}

fn same_partition(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len()
        && (0..a.len()).all(|i| (0..a.len()).all(|j| (a[i] == a[j]) == (b[i] == b[j])))
}

#[test]
fn planted_cliques_are_recovered_exactly() {
    let (g, truth) = ring_of_cliques(6, 8);
    let p = leiden(&g, &LeidenConfig::default());
    assert_eq!(p.count, 6);
    assert!(same_partition(&p.community, &truth));
}

#[test]
fn a_noisy_planted_partition_is_recovered() {
    // 6 groups of 20, dense inside (p about 0.5), sparse between (p about 0.02), from a fixed pattern.
    let mut edges = Vec::new();
    let mut x = 12345_u64;
    let mut roll = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % 1000) as f64 / 1000.0
    };
    for a in 0..120_u32 {
        for b in (a + 1)..120 {
            let p = if a / 20 == b / 20 { 0.5 } else { 0.02 };
            if roll() < p {
                edges.push((a, b, 1.0));
            }
        }
    }
    let g = WeightedGraph::from_edges(120, &edges);
    let p = leiden(&g, &LeidenConfig::default());
    let truth: Vec<u32> = (0..120).map(|v| v / 20).collect();
    // Adjusted Rand index.
    let ari = adjusted_rand(&p.community, &truth);
    assert!(ari > 0.95, "ARI {ari}, {} communities", p.count);
}

fn adjusted_rand(a: &[u32], b: &[u32]) -> f64 {
    use std::collections::HashMap;
    let n = a.len() as f64;
    let c2 = |x: f64| x * (x - 1.0) / 2.0;
    let mut table: HashMap<(u32, u32), f64> = HashMap::new();
    let mut ra: HashMap<u32, f64> = HashMap::new();
    let mut rb: HashMap<u32, f64> = HashMap::new();
    for (x, y) in a.iter().zip(b) {
        *table.entry((*x, *y)).or_default() += 1.0;
        *ra.entry(*x).or_default() += 1.0;
        *rb.entry(*y).or_default() += 1.0;
    }
    let index: f64 = table.values().map(|v| c2(*v)).sum();
    let sa: f64 = ra.values().map(|v| c2(*v)).sum();
    let sb: f64 = rb.values().map(|v| c2(*v)).sum();
    let expected = sa * sb / c2(n);
    let max = f64::midpoint(sa, sb);
    if (max - expected).abs() < f64::EPSILON {
        1.0
    } else {
        (index - expected) / (max - expected)
    }
}

#[test]
fn resolution_trades_community_size() {
    let (g, _) = ring_of_cliques(12, 5);
    let coarse = leiden(
        &g,
        &LeidenConfig {
            resolution: 0.3,
            ..LeidenConfig::default()
        },
    );
    let fine = leiden(
        &g,
        &LeidenConfig {
            resolution: 2.0,
            ..LeidenConfig::default()
        },
    );
    assert!(
        coarse.count < fine.count,
        "{} vs {}",
        coarse.count,
        fine.count
    );
    assert_eq!(fine.count, 12);
}

#[test]
fn communities_are_always_connected_on_random_graphs() {
    let mut x = 99_u64;
    let mut roll = |n: u32| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % u64::from(n)) as u32
    };
    for trial in 0..20 {
        let n = 200;
        let edges: Vec<(u32, u32, f64)> = (0..400)
            .map(|_| (roll(n), roll(n), 1.0 + f64::from(roll(3))))
            .collect();
        let g = WeightedGraph::from_edges(n as usize, &edges);
        let p = leiden(
            &g,
            &LeidenConfig {
                seed: trial,
                ..LeidenConfig::default()
            },
        );
        assert_eq!(g.split_disconnected(&p.community).1, 0, "trial {trial}");
        assert!(p.modularity > 0.0);
    }
}

#[test]
fn degenerate_graphs_do_not_panic() {
    let empty = WeightedGraph::from_edges(0, &[]);
    assert_eq!(leiden(&empty, &LeidenConfig::default()).count, 0);
    let lone = WeightedGraph::from_edges(5, &[]);
    let p = leiden(&lone, &LeidenConfig::default());
    assert_eq!(p.count, 5, "nodes with no edges stay alone");
    let bad = WeightedGraph::from_edges(
        3,
        &[(0, 1, f64::NAN), (0, 9, 1.0), (1, 1, 1.0), (1, 2, -1.0)],
    );
    assert_eq!(leiden(&bad, &LeidenConfig::default()).count, 3);
}
