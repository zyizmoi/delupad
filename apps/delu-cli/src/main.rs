//! `delu`: the command line. The commands are in the library (lib.rs). The web
//! build has no files or processes for them, so on wasm32 this binary does nothing.

#[cfg(not(target_family = "wasm"))]
fn main() {
    delu_cli::run()
}

#[cfg(target_family = "wasm")]
fn main() {}
