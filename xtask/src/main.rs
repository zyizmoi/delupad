//! Developer commands, run as `cargo xtask <command>` (alias in .cargo/config.toml).
mod vendor;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("vendor") => vendor::run(&args[1..]),
        _ => Err(anyhow::anyhow!("usage: cargo xtask vendor <sync|check|save|refresh>")),
    };
    if let Err(e) = result {
        eprintln!("xtask: {e:#}");
        std::process::exit(1);
    }
}
