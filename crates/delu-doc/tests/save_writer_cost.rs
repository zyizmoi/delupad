//! What handing a background save its copy of the library costs the window's thread, by library size. Ignored: it wants a generated vault.
//!
//!     python3 tools/perf/gen_library.py --vault 15000 "$TMPDIR/vault"
//!     DELU_COST_LIB="$TMPDIR/vault" cargo test -p delu-doc --test save_writer_cost -- --ignored --nocapture
//!
//! The vault is copied first, so the generated one stays as it was.

use delu_doc::store::Store;
use std::time::Instant;

fn rss_kb() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

#[test]
#[ignore = "needs DELU_COST_LIB, a generated vault"]
fn save_writer_cost() {
    // The real drive flush, which tests skip (delu-doc's `test-no-flush`).
    let _drive = delu_doc::flush::real();
    let Ok(src) = std::env::var("DELU_COST_LIB") else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("delu-cost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let status = std::process::Command::new("cp")
        .arg("-R")
        .arg(&src)
        .arg(&dir)
        .status()
        .expect("cp");
    assert!(status.success());
    let mut s = Store::open_at(dir.clone()).expect("open");
    let entries = s.list();
    let id = entries
        .iter()
        .find(|e| e.meta.markdown && e.meta.folder.is_none())
        .expect("a note")
        .id
        .clone();
    let n_notes = entries.len();
    drop(entries);
    let mut doc = s.load_for_edit(&id, false).expect("load");
    let rss0 = rss_kb();
    let mut times = vec![];
    for _ in 0..7 {
        let t = Instant::now();
        let w = s.save_writer(&id);
        times.push(t.elapsed().as_secs_f64() * 1e3);
        drop(w);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let held = s.save_writer(&id);
    let rss1 = rss_kb();
    let mut writer = held;
    let _ = n_notes;
    doc.title.text.push('x');
    let t = Instant::now();
    let saved = writer.save_editor_naming_later(&id, &doc);
    let job = t.elapsed().as_secs_f64() * 1e3;
    assert!(saved.is_ok(), "{saved:?}");
    println!(
        "COST notes {n_notes}: save_writer median {:.2} ms (min {:.2}, max {:.2}); extra memory while held {} KB; the job {:.1} ms",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1],
        rss1.saturating_sub(rss0),
        job
    );
    let n = s.writes();
    let t = Instant::now();
    s.adopt_saved(n, &id, writer);
    let landed = t.elapsed().as_secs_f64() * 1e3;
    println!("COST notes {n_notes}: adopt_saved on landing {landed:.2} ms");
    let _ = std::fs::remove_dir_all(&dir);
}
