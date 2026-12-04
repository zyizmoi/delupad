//! Runs the mock server alone, for the browser test: `mock_serve [port]` (default: any free port).
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]
#[path = "../mock/mod.rs"]
mod mock;
#[path = "../scenarios/mod.rs"]
mod scenarios;

fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(0);
    let s = mock::MockServer::start_on(port);
    println!("{}", s.base);
    std::thread::sleep(std::time::Duration::from_secs(1800));
}
