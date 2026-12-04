//! Layout: it settles, it is stable, and areas stay apart.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::float_cmp,
    clippy::assert_is_empty,
    clippy::items_after_statements
)]

use delu_graph::{
    Compass, Layout, LayoutConfig, LayoutInput, LayoutProgress, Point, decode_positions,
    encode_positions,
};

/// Clusters of `size` notes in a ring, each a dense blob with a few links to the next.
type Cluster = (usize, Vec<(u32, u32, f32)>, Vec<Option<u32>>);

fn clusters(k: usize, size: usize) -> Cluster {
    let n = k * size;
    let mut e = Vec::new();
    for c in 0..k {
        for i in 0..size {
            let a = (c * size + i) as u32;
            e.push((a, (c * size + (i + 1) % size) as u32, 1.0));
            e.push((a, (c * size + (i + 3) % size) as u32, 0.8));
        }
        e.push(((c * size) as u32, (((c + 1) % k) * size + 1) as u32, 0.3));
    }
    let area = (0..n).map(|i| Some((i / size) as u32)).collect();
    (n, e, area)
}

fn settle(l: &mut Layout) -> u64 {
    while l.step(10) != LayoutProgress::Settled {
        assert!(l.ticks() < 2_000, "did not settle");
    }
    l.ticks()
}

fn dist(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

#[test]
fn it_settles_and_is_deterministic_for_a_seed() {
    let (n, e, area) = clusters(5, 20);
    let run = |seed| {
        let mut l = Layout::start(
            &LayoutInput {
                n,
                edges: &e,
                area_of: &area,
                saved: &[],
                seed,
            },
            LayoutConfig::default(),
        );
        settle(&mut l);
        l.positions().to_vec()
    };
    assert_eq!(run(4), run(4));
    let flat = |seed| {
        let mut l = Layout::start(
            &LayoutInput {
                n,
                edges: &e,
                area_of: &[],
                saved: &[],
                seed,
            },
            LayoutConfig::default(),
        );
        settle(&mut l);
        l.positions().to_vec()
    };
    assert_ne!(flat(4), flat(5), "the seed changes the single-level start");
    assert!(run(4).iter().all(|p| p[0].is_finite() && p[1].is_finite()));
}

#[test]
fn areas_stay_apart() {
    let (n, e, area) = clusters(6, 25);
    let mut l = Layout::start(
        &LayoutInput {
            n,
            edges: &e,
            area_of: &area,
            saved: &[],
            seed: 1,
        },
        LayoutConfig::default(),
    );
    settle(&mut l);
    let p = l.positions();
    let (mut intra, mut ni, mut inter, mut nx) = (0.0, 0, 0.0, 0);
    for i in (0..n).step_by(3) {
        for j in ((i + 1)..n).step_by(3) {
            if area[i] == area[j] {
                intra += dist(p[i], p[j]);
                ni += 1;
            } else {
                inter += dist(p[i], p[j]);
                nx += 1;
            }
        }
    }
    let (intra, inter) = (intra / ni as f32, inter / nx as f32);
    assert!(intra * 2.0 < inter, "intra {intra} inter {inter}");
}

#[test]
fn adding_a_note_moves_the_others_very_little_and_starts_it_near_its_neighbours() {
    let (n, e, area) = clusters(5, 20);
    let mut l = Layout::start(
        &LayoutInput {
            n,
            edges: &e,
            area_of: &area,
            saved: &[],
            seed: 1,
        },
        LayoutConfig::default(),
    );
    settle(&mut l);
    let before: Vec<Point> = l.positions().to_vec();
    let saved: Vec<Option<Point>> = before.iter().map(|p| Some(*p)).chain([None]).collect();
    let mut e2 = e.clone();
    e2.push((n as u32, 3, 1.0));
    e2.push((n as u32, 7, 1.0));
    let mut area2 = area.clone();
    area2.push(Some(0));
    let warm = Layout::start(
        &LayoutInput {
            n: n + 1,
            edges: &e2,
            area_of: &area2,
            saved: &saved,
            seed: 1,
        },
        LayoutConfig::default(),
    );
    let start = warm.positions()[n];
    let mid = [
        f32::midpoint(before[3][0], before[7][0]),
        f32::midpoint(before[3][1], before[7][1]),
    ];
    assert!(
        dist(start, mid) < 40.0,
        "new note starts near its neighbours: {}",
        dist(start, mid)
    );
    let mut warm = warm;
    let ticks = settle(&mut warm);
    let extent = before
        .iter()
        .map(|p| p[0].abs().max(p[1].abs()))
        .fold(0.0, f32::max);
    let moved: f32 = (0..n)
        .map(|i| dist(before[i], warm.positions()[i]))
        .sum::<f32>()
        / n as f32;
    assert!(
        moved < extent * 0.05,
        "mean move {moved} vs extent {extent}"
    );
    assert!(ticks < 260, "warm start is short: {ticks}");
}

#[test]
fn a_chain_of_new_notes_is_placed_from_the_ones_already_placed() {
    let saved = vec![Some([0.0, 0.0]), Some([30.0, 0.0]), None, None];
    let e = [(1, 2, 1.0), (2, 3, 1.0)];
    let l = Layout::start(
        &LayoutInput {
            n: 4,
            edges: &e,
            area_of: &[],
            saved: &saved,
            seed: 2,
        },
        LayoutConfig::default(),
    );
    assert!(dist(l.positions()[2], [30.0, 0.0]) < 40.0);
    assert!(dist(l.positions()[3], [30.0, 0.0]) < 60.0);
    assert_eq!(
        l.positions()[0],
        [0.0, 0.0],
        "saved positions are the start, untouched"
    );
}

#[test]
fn degenerate_inputs_do_not_panic() {
    let none = Layout::start(
        &LayoutInput {
            n: 0,
            edges: &[],
            area_of: &[],
            saved: &[],
            seed: 0,
        },
        LayoutConfig::default(),
    );
    assert!(none.is_settled() && none.positions().is_empty());
    let one = Layout::start(
        &LayoutInput {
            n: 1,
            edges: &[(0, 0, 1.0), (0, 9, 1.0), (3, 0, f32::NAN)],
            area_of: &[Some(7)],
            saved: &[Some([f32::NAN, 1.0])],
            seed: 0,
        },
        LayoutConfig::default(),
    );
    let mut one = one;
    settle(&mut one);
    assert!(one.positions()[0][0].is_finite());
    // Everything on one spot.
    let same = vec![Some([5.0, 5.0]); 50];
    let mut l = Layout::start(
        &LayoutInput {
            n: 50,
            edges: &[],
            area_of: &[],
            saved: &same,
            seed: 0,
        },
        LayoutConfig::default(),
    );
    settle(&mut l);
    assert!(
        l.positions()
            .iter()
            .all(|p| p[0].is_finite() && p[1].is_finite())
    );
}

#[test]
fn reheat_wakes_a_settled_layout_and_it_settles_again() {
    let (n, e, area) = clusters(3, 10);
    let mut l = Layout::start(
        &LayoutInput {
            n,
            edges: &e,
            area_of: &area,
            saved: &[],
            seed: 1,
        },
        LayoutConfig::default(),
    );
    settle(&mut l);
    l.reheat(0.3);
    assert!(!l.is_settled());
    settle(&mut l);
}

#[test]
fn positions_round_trip_and_compass_is_deterministic() {
    let p = vec![[1.0, 2.0], [-3.5, 4.25]];
    assert_eq!(decode_positions(&encode_positions(&p)).unwrap(), p);
    let items: Vec<(Compass, usize)> = (0..12)
        .map(|i| {
            (
                if i % 2 == 0 {
                    Compass::West
                } else {
                    Compass::South
                },
                i,
            )
        })
        .collect();
    let a = delu_graph::compass_layout(&items, 100.0);
    assert_eq!(a, delu_graph::compass_layout(&items, 100.0));
    let mut uniq = a.clone();
    uniq.sort_by(|x, y| x.partial_cmp(y).unwrap());
    uniq.dedup();
    assert_eq!(uniq.len(), a.len(), "no two neighbours share a place");
}
