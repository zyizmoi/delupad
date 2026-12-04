//! Runs the mock server alone (so benchmarks measure their own process only).
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]
#[path = "../mock/mod.rs"]
mod mock;

fn main() {
    let s = mock::MockServer::start();
    println!("{}", s.base);
    std::thread::sleep(std::time::Duration::from_secs(900));
}
