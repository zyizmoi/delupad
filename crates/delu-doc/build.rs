//! Embed the welcome notes (apps/delu-pad/welcome) into `welcome` (src/welcome.rs):
//! the app and `delu` both bring them along.

use std::fmt::Write;
use std::path::Path;

fn main() {
    let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    // Read at run time: a compile-time path goes stale when the checkout moves.
    let root = Path::new(&manifest).join("../../apps/delu-pad/welcome");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = vec![];
    collect(&root, &root, &mut files);
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in files {
        let _ = writeln!(out, "    ({rel:?}, include_bytes!({abs:?})),");
    }
    out.push_str("];\n");
    if let Ok(dir) = std::env::var("OUT_DIR") {
        let _ = std::fs::write(Path::new(&dir).join("welcome.rs"), out);
    }
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for e in read.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(root, &p, out);
            continue;
        }
        let Ok(rel) = p.strip_prefix(root) else {
            continue;
        };
        out.push((
            rel.to_string_lossy().replace('\\', "/"),
            p.to_string_lossy().into_owned(),
        ));
    }
}
