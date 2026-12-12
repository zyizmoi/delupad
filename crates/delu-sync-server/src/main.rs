//! Self-host binary for the axum adapter (feature `axum` only).
//!
//! Refuses to start unless `--ephemeral` is passed: slice 5's axum adapter
//! keeps the vault store in memory, and a self-hoster must never lose a
//! vault on restart without knowing it. The startup line repeats the word.
//!
//! Configuration (never logged): `DELU_SYNC_CHALLENGE_SECRET` — required,
//! exactly 64 hex chars decoding to 32 non-zero bytes; one stable value
//! across all instances (a per-instance secret breaks stateless recovery
//! challenges). `DELU_SYNC_ORIGIN` — the public origin bound into request
//! signatures (defaults to the listen addr as an http origin).
//! `DELU_SYNC_CREATION_SECRET` — when set and non-empty, vault creation
//! requires it (`Secret` gate); otherwise creation is closed.
//! `DELU_SYNC_TRUSTED_PROXY` — optional single reverse-proxy IP whose
//! `X-Forwarded-For` is honoured as the throttle source (unset: the
//! socket peer is the source and forwarded headers are ignored, so
//! behind any other proxy every client shares one throttle bucket).

use std::net::SocketAddr;
use std::process::ExitCode;

use delu_sync_server::adapter_support::{parse_challenge_secret, parse_cors_origins};
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::{CreationGate, Limits, ServerConfig};

struct Args {
    ephemeral: bool,
    addr: SocketAddr,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut ephemeral = false;
    let mut addr: SocketAddr = "127.0.0.1:8787".parse().expect("static addr parses");
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--ephemeral" => ephemeral = true,
            "--addr" => {
                let value = iter.next().ok_or("--addr needs a value")?;
                addr = value.parse().map_err(|_| "invalid --addr value")?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if !ephemeral {
        return Err(
            "refusing to start: the slice-5 axum adapter stores vaults in memory \
             (ephemeral). Pass --ephemeral to acknowledge that a restart loses every vault."
                .into(),
        );
    }
    Ok(Args { ephemeral, addr })
}

/// The public origin bound into signatures. An explicit
/// `DELU_SYNC_ORIGIN` always wins; without one the listen address is
/// only a usable origin when it is loopback with a fixed port —
/// anything else (0.0.0.0, port 0) would sign for an origin no client
/// uses and every signed call would fail 401 with no hint.
fn resolve_origin(addr: &SocketAddr, env_origin: Option<&str>) -> Result<String, String> {
    if let Some(origin) = env_origin {
        return Ok(origin.to_owned());
    }
    if addr.ip().is_loopback() && addr.port() != 0 {
        return Ok(format!("http://{addr}"));
    }
    Err(format!(
        "DELU_SYNC_ORIGIN is required: --addr {addr} is not a loopback address with a fixed port, \
         so there is no usable default origin for clients to sign for"
    ))
}
fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&raw_args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("delu-sync-server: {message}");
            eprintln!("usage: delu-sync-server --ephemeral [--addr HOST:PORT]");
            return ExitCode::from(2);
        }
    };
    debug_assert!(args.ephemeral);
    let Some(secret_hex) = std::env::var("DELU_SYNC_CHALLENGE_SECRET")
        .ok()
        .filter(|v| !v.trim().is_empty())
    else {
        eprintln!("delu-sync-server: DELU_SYNC_CHALLENGE_SECRET is required (64 hex chars)");
        return ExitCode::from(2);
    };
    let challenge_secret = match parse_challenge_secret(&secret_hex) {
        Ok(secret) => secret,
        Err(message) => {
            eprintln!("delu-sync-server: invalid DELU_SYNC_CHALLENGE_SECRET: {message}");
            return ExitCode::from(2);
        }
    };
    let origin_env = std::env::var("DELU_SYNC_ORIGIN")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let origin = match resolve_origin(&args.addr, origin_env.as_deref()) {
        Ok(origin) => origin,
        Err(message) => {
            eprintln!("delu-sync-server: {message}");
            return ExitCode::from(2);
        }
    };
    let trusted_proxy = if let Ok(value) = std::env::var("DELU_SYNC_TRUSTED_PROXY") {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
            Some(ip)
        } else {
            eprintln!("delu-sync-server: invalid DELU_SYNC_TRUSTED_PROXY value");
            return ExitCode::from(2);
        }
    } else {
        None
    };
    let creation_gate = match std::env::var("DELU_SYNC_CREATION_SECRET") {
        Ok(value) if !value.is_empty() => CreationGate::Secret(value),
        _ => CreationGate::Closed,
    };
    let config = ServerConfig {
        origin,
        creation_gate,
        limits: Limits::default(),
        challenge_secret,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        eprintln!("delu-sync-server: failed to build runtime");
        return ExitCode::FAILURE;
    };
    runtime.block_on(async move {
        let cors_extra = std::env::var("DELU_SYNC_CORS_ORIGINS").map_or_else(
            |_| Vec::new(),
            |value| parse_cors_origins(&value),
        );
        let state =
            AxumState::with_trusted_proxy(config, trusted_proxy).with_cors_origins(cors_extra);
        let Ok(listener) = tokio::net::TcpListener::bind(args.addr).await else {
            eprintln!("delu-sync-server: could not bind {}", args.addr);
            return ExitCode::FAILURE;
        };
        let bound = listener.local_addr().unwrap_or(args.addr);
        eprintln!(
            "delu-sync-server listening on {bound} (ephemeral in-memory store: vaults are lost on restart; pass no flag in production once the durable store lands)"
        );
        let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
        match axum::serve(listener, service).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(values: &[&str]) -> Result<Args, String> {
        let owned: Vec<String> = values.iter().map(|v| (*v).to_owned()).collect();
        parse_args(&owned)
    }

    #[test]
    fn refuses_to_start_without_ephemeral_acknowledgement() {
        assert!(run(&[]).is_err());
        assert!(run(&["--addr", "127.0.0.1:9000"]).is_err());
        let args = run(&["--ephemeral", "--addr", "127.0.0.1:9000"]).unwrap();
        assert!(args.ephemeral);
        assert_eq!(args.addr.port(), 9000);
        assert!(run(&["--ephemeral", "--bogus"]).is_err());
        assert!(run(&["--ephemeral", "--addr"]).is_err());
        assert!(run(&["--ephemeral", "--addr", "nope"]).is_err());
    }

    #[test]
    fn origin_defaults_only_for_loopback_fixed_port() {
        let loopback: SocketAddr = "127.0.0.1:8787".parse().unwrap();
        assert_eq!(
            resolve_origin(&loopback, None).unwrap(),
            "http://127.0.0.1:8787"
        );
        let wildcard: SocketAddr = "0.0.0.0:8787".parse().unwrap();
        assert!(resolve_origin(&wildcard, None).is_err());
        assert_eq!(
            resolve_origin(&wildcard, Some("https://sync.example")).unwrap(),
            "https://sync.example"
        );
        let ephemeral: SocketAddr = "127.0.0.1:0".parse().unwrap();
        assert!(resolve_origin(&ephemeral, None).is_err());
    }
}
