//! Self-host binary for the axum adapter (feature `axum` only): one binary
//! and one data folder. How to run it: `docs/sync-server.md`.
//!
//! Configuration (the secrets are never logged):
//! - `DELU_SYNC_ORIGIN`: the address people type in the app, bound into
//!   request signatures. Defaults to the listen address when that is
//!   loopback with a fixed port.
//! - `DELU_SYNC_CHALLENGE_SECRET` (64 hex characters) and
//!   `DELU_SYNC_CREATION_SECRET` replace the files the server makes in the
//!   data folder. An empty creation secret closes vault creation.
//! - `DELU_SYNC_TRUSTED_PROXY`: the one reverse-proxy IP whose
//!   `X-Forwarded-For` is honoured as the throttle source (unset: the socket
//!   peer is the source, so behind a proxy every client shares one bucket).
//! - `DELU_SYNC_CORS_ORIGINS`: extra web origins, comma separated.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use delu_sync_server::adapter_support::{parse_challenge_secret, parse_cors_origins};
use delu_sync_server::disk::{DataDir, Secret};
use delu_sync_server::http_axum::{AxumState, OsRandomSource, router};
use delu_sync_server::{CreationGate, Limits, ServerConfig};

const USAGE: &str = "usage: delu-sync-server --data FOLDER [--addr HOST:PORT]";

struct Args {
    data: PathBuf,
    addr: SocketAddr,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut data = None;
    let mut addr = SocketAddr::from(([127, 0, 0, 1], 8787));
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data" => {
                let value = iter.next().filter(|v| !v.is_empty());
                data = Some(PathBuf::from(value.ok_or("--data needs a folder")?));
            }
            "--addr" => {
                let value = iter.next().ok_or("--addr needs a value")?;
                addr = value.parse().map_err(|_| "invalid --addr value")?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let data = data.ok_or("--data is required: the folder that keeps the vaults")?;
    Ok(Args { data, addr })
}

/// The public origin bound into signatures. Without `DELU_SYNC_ORIGIN` the
/// listen address is only usable when it is loopback with a fixed port. The
/// server speaks plain http, so it listens beyond loopback only when clients
/// are told to reach it over https (a proxy in front).
fn resolve_origin(addr: &SocketAddr, env_origin: Option<&str>) -> Result<String, String> {
    let loopback = addr.ip().is_loopback();
    match env_origin {
        Some(origin) if loopback || origin.starts_with("https://") => Ok(origin.to_owned()),
        None if loopback && addr.port() != 0 => Ok(format!("http://{addr}")),
        _ if loopback => Err("DELU_SYNC_ORIGIN is required with port 0".into()),
        _ => Err(format!(
            "--addr {addr} is reachable from other machines: put a TLS proxy in front and set \
             DELU_SYNC_ORIGIN to its https address"
        )),
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Everything that can refuse to start, before a socket is opened.
fn prepare(args: &Args) -> Result<(AxumState, String), String> {
    let origin = resolve_origin(&args.addr, env("DELU_SYNC_ORIGIN").as_deref())?;
    let trusted_proxy = env("DELU_SYNC_TRUSTED_PROXY")
        .map(|value| value.trim().parse::<IpAddr>())
        .transpose()
        .map_err(|_| "invalid DELU_SYNC_TRUSTED_PROXY value")?;
    let data = DataDir::open(&args.data).map_err(|e| e.to_string())?;
    let mut rng = OsRandomSource::new();
    let challenge = match env("DELU_SYNC_CHALLENGE_SECRET") {
        Some(value) => value,
        None => data
            .secret(Secret::Challenge, &mut rng)
            .map_err(|e| e.to_string())?,
    };
    let challenge_secret =
        parse_challenge_secret(&challenge).map_err(|e| format!("invalid challenge secret: {e}"))?;
    // Set but empty closes creation, so it is read without the filter.
    let (creation, creation_from) = match std::env::var("DELU_SYNC_CREATION_SECRET") {
        Ok(value) => (value, "DELU_SYNC_CREATION_SECRET".to_owned()),
        Err(_) => (
            data.secret(Secret::Creation, &mut rng)
                .map_err(|e| e.to_string())?,
            args.data
                .join(Secret::Creation.file_name())
                .display()
                .to_string(),
        ),
    };
    let creation_gate = if creation.is_empty() {
        eprintln!("delu-sync-server: creating vaults is closed");
        CreationGate::Closed
    } else {
        eprintln!("delu-sync-server: the creation secret is in {creation_from}");
        CreationGate::Secret(creation)
    };
    let config = ServerConfig {
        origin: origin.clone(),
        creation_gate,
        limits: Limits::default(),
        challenge_secret,
    };
    let cors =
        env("DELU_SYNC_CORS_ORIGINS").map_or_else(Vec::new, |value| parse_cors_origins(&value));
    let state = AxumState::durable(config, data)
        .map_err(|e| format!("cannot start: {}", e.kind()))?
        .with_trusted_proxy(trusted_proxy)
        .with_cors_origins(cors);
    Ok((state, origin))
}

async fn serve(state: AxumState, addr: SocketAddr, origin: String) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("could not listen on {addr}: {}", e.kind()))?;
    let bound = listener.local_addr().unwrap_or(addr);
    eprintln!("delu-sync-server: listening on {bound}; in the app, type {origin}");
    tokio::spawn(state.clone().sweep_forever());
    let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
        .await
        .map_err(|e| format!("stopped: {}", e.kind()))
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args = match parse_args(&raw_args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("delu-sync-server: {message}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (state, origin) = match prepare(&args) {
        Ok(ready) => ready,
        Err(message) => {
            eprintln!("delu-sync-server: {message}");
            return ExitCode::from(2);
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        eprintln!("delu-sync-server: failed to build runtime");
        return ExitCode::FAILURE;
    };
    match runtime.block_on(serve(state, args.addr, origin)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("delu-sync-server: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(values: &[&str]) -> Result<Args, String> {
        let owned: Vec<String> = values.iter().map(|v| (*v).to_owned()).collect();
        parse_args(&owned)
    }

    #[test]
    fn a_data_folder_is_required() {
        assert!(run(&[]).is_err());
        assert!(run(&["--addr", "127.0.0.1:9000"]).is_err());
        assert!(run(&["--ephemeral"]).is_err());
        let args = run(&["--data", "d", "--addr", "127.0.0.1:9000"]).unwrap();
        assert_eq!(args.data, PathBuf::from("d"));
        assert_eq!(args.addr.port(), 9000);
        assert!(run(&["--data", "d"]).unwrap().addr.ip().is_loopback());
        assert!(run(&["--data"]).is_err());
        assert!(run(&["--data", "d", "--bogus"]).is_err());
        assert!(run(&["--data", "d", "--addr", "nope"]).is_err());
    }

    #[test]
    fn plain_http_stays_on_this_machine() {
        let loopback: SocketAddr = "127.0.0.1:8787".parse().unwrap();
        assert_eq!(
            resolve_origin(&loopback, None).unwrap(),
            "http://127.0.0.1:8787"
        );
        let wildcard: SocketAddr = "0.0.0.0:8787".parse().unwrap();
        assert!(resolve_origin(&wildcard, None).is_err());
        assert!(resolve_origin(&wildcard, Some("http://sync.example")).is_err());
        assert_eq!(
            resolve_origin(&wildcard, Some("https://sync.example")).unwrap(),
            "https://sync.example"
        );
        let any_port: SocketAddr = "127.0.0.1:0".parse().unwrap();
        assert!(resolve_origin(&any_port, None).is_err());
    }
}
