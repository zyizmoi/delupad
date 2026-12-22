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
//!
//! Read-only share links are on in a build with the `share` feature (`scripts/build.sh`), with
//! limits set by `DELU_SHARE_*`. `list` and `remove` work on the data folder of any build, also
//! while the server runs.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use delu_share::LinkId;
use delu_sync_server::adapter_support::{parse_challenge_secret, parse_cors_origins};
use delu_sync_server::disk::{DataDir, Secret};
use delu_sync_server::http_axum::{AxumState, OsRandomSource, router};
use delu_sync_server::share::{Listed, ShareLimits, ShareStore};
use delu_sync_server::{CreationGate, Limits, ServerConfig};

const USAGE: &str = "usage: delu-sync-server --data FOLDER [--addr HOST:PORT]
       delu-sync-server list --data FOLDER
       delu-sync-server remove --data FOLDER LINK";

/// The owner's commands on share links.
#[derive(Debug, PartialEq, Eq)]
enum ShareCommand {
    List { data: PathBuf },
    Remove { data: PathBuf, link: LinkId },
}

/// The link's id, from the id itself or the whole link.
fn link_argument(text: &str) -> Result<LinkId, String> {
    let address = text.split(['#', '?']).next().unwrap_or_default();
    let id = address.trim_end_matches('/').rsplit('/').next();
    id.unwrap_or_default()
        .parse()
        .map_err(|_| "that is not a link or a link id".into())
}

fn parse_share_command(args: &[String]) -> Option<Result<ShareCommand, String>> {
    let remove = match args.first()?.as_str() {
        "list" => false,
        "remove" => true,
        _ => return None,
    };
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    Some(match (remove, rest.as_slice()) {
        (false, ["--data", data]) => Ok(ShareCommand::List { data: data.into() }),
        (true, ["--data", data, link]) => link_argument(link).map(|link| ShareCommand::Remove {
            data: data.into(),
            link,
        }),
        _ => Err("wrong arguments".into()),
    })
}

/// `2026-12-23` for Unix milliseconds (Howard Hinnant's `civil_from_days`).
fn day(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let march = (5 * of_year + 2) / 153;
    let date = of_year - (153 * march + 2) / 5 + 1;
    let month = if march < 10 { march + 3 } else { march - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

fn line(link: &Listed) -> String {
    let ends = link.expires_at.map_or_else(
        || "until stopped".to_owned(),
        |at| format!("ends {}", day(at)),
    );
    format!(
        "{}  {} KiB  sent {}  {ends}",
        link.id,
        link.bytes.div_ceil(1024),
        day(link.updated_at)
    )
}

/// Runs `list` or `remove` and says what to print. Neither needs the server stopped.
fn share_command(command: &ShareCommand, now_ms: i64) -> Result<String, String> {
    let (ShareCommand::List { data } | ShareCommand::Remove { data, .. }) = command;
    // Every data folder has this file; a mistyped path must not be filled with folders.
    if !data.join("format").is_file() {
        return Err(format!("{} is not a server's data folder", data.display()));
    }
    let failed = |e: std::io::Error| format!("the share folder: {}", e.kind());
    let store = ShareStore::open(data, ShareLimits::default()).map_err(failed)?;
    match command {
        ShareCommand::List { .. } => {
            let links = store.list(now_ms).map_err(failed)?;
            Ok(if links.is_empty() {
                "no share links".to_owned()
            } else {
                links.iter().map(line).collect::<Vec<_>>().join("\n")
            })
        }
        ShareCommand::Remove { link, .. } => {
            if !store.knows(*link) {
                return Err(format!("there is no link {link}"));
            }
            store.stop(*link).map_err(failed)?;
            Ok(format!("removed {link}; it is refused from now on"))
        }
    }
}

/// Sharing with the reader page built in.
#[cfg(feature = "share")]
fn with_sharing(
    state: AxumState,
    data: &Path,
    origin: &str,
    rng: &mut OsRandomSource,
) -> Result<AxumState, String> {
    use delu_sync_server::share::{ReaderFiles, Sharing};

    // Made by scripts/build.sh, which names the folder.
    const FILES: ReaderFiles = ReaderFiles {
        glue: include_bytes!(concat!(env!("DELU_SHARE_READER"), "/reader.js")),
        wasm: include_bytes!(concat!(env!("DELU_SHARE_READER"), "/reader_bg.wasm")),
    };
    let limits = ShareLimits::from_vars(env)?;
    let store = ShareStore::open(data, limits)
        .map_err(|e| format!("cannot open the share folder: {}", e.kind()))?;
    let password = store
        .publish_password(rng)
        .map_err(|e| format!("cannot read the publish password: {}", e.kind()))?;
    eprintln!(
        "delu-sync-server: sharing is on; the publish password is in {}",
        store.password_path().display()
    );
    Ok(state.with_sharing(Sharing::new(store, &password, origin, FILES)))
}

#[cfg(not(feature = "share"))]
#[allow(clippy::unnecessary_wraps, reason = "the same shape as with sharing")]
fn with_sharing(
    state: AxumState,
    _: &Path,
    _: &str,
    _: &mut OsRandomSource,
) -> Result<AxumState, String> {
    Ok(state)
}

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
    let state = with_sharing(state, &args.data, &origin, &mut rng)?;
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
    if let Some(command) = parse_share_command(&raw_args) {
        let now_ms = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        return match command.and_then(|command| share_command(&command, now_ms)) {
            Ok(said) => {
                println!("{said}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("delu-sync-server: {message}");
                ExitCode::from(2)
            }
        };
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
    fn share_commands_take_an_id_or_a_whole_link() {
        let id = "0123456789ABCDEFGHJKMNPQRS";
        let parse = |values: &[&str]| {
            let owned: Vec<String> = values.iter().map(|v| (*v).to_owned()).collect();
            parse_share_command(&owned)
        };
        let link: LinkId = id.parse().unwrap();
        for typed in [
            id,
            &format!("https://notes.example/s/{id}#1.key"),
            &format!("/s/{id}/"),
        ] {
            let command = parse(&["remove", "--data", "d", typed]).unwrap().unwrap();
            assert_eq!(
                command,
                ShareCommand::Remove {
                    data: "d".into(),
                    link
                }
            );
        }
        assert!(
            parse(&["remove", "--data", "d", "nonsense"])
                .unwrap()
                .is_err()
        );
        assert!(parse(&["remove", "--data", "d"]).unwrap().is_err());
        assert!(parse(&["list"]).unwrap().is_err());
        assert!(parse(&["--data", "d"]).is_none());
    }

    #[test]
    fn remove_takes_a_link_down_beside_a_running_server() {
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        let link: LinkId = "0123456789ABCDEFGHJKMNPQRS".parse().unwrap();
        let remove = ShareCommand::Remove {
            data: data.clone(),
            link,
        };
        // Not a data folder: nothing is made there.
        assert!(share_command(&remove, 0).is_err());
        assert!(!data.exists());
        // The server holds the folder's lock all along.
        let _server = DataDir::open(&data).unwrap();
        assert!(share_command(&remove, 0).is_err(), "no such link");
        let store = ShareStore::open(&data, ShareLimits::default()).unwrap();
        store
            .put_piece(link, &"0".repeat(26), b"sealed", "key", 0)
            .unwrap();
        assert!(share_command(&remove, 0).unwrap().starts_with("removed"));
        assert!(!data.join("shares/links").join(link.to_string()).exists());
        assert!(
            store
                .put_piece(link, &"0".repeat(26), b"sealed", "key", 0)
                .is_err()
        );
        let list = ShareCommand::List { data };
        assert_eq!(share_command(&list, 0).unwrap(), "no share links");
    }

    #[test]
    fn days_are_written_as_dates() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(1_800_000_000_000), "2027-01-15");
        assert_eq!(day(951_782_400_000), "2000-02-29");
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
