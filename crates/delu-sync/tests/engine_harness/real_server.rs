//! The restore as a person does it: the self-host server over its data
//! folder on loopback, the folder copied while the server is stopped, used,
//! and put back.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use delu_sync_server::disk::DataDir;
use delu_sync_server::http_axum::{AxumState, router};

use super::*;

/// One request over its own connection.
pub(crate) fn send(addr: SocketAddr, request: &HttpRequest) -> Result<HttpResponse, PortError> {
    let io = |e: std::io::Error| PortError::Io(e.to_string());
    let path = request.url.strip_prefix(ORIGIN).unwrap_or(&request.url);
    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Delete => "DELETE",
        _ => "PATCH",
    };
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        request.body.len()
    );
    if !request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        head.push_str("Content-Type: application/json\r\n");
    }
    for (name, value) in &request.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    let mut stream = TcpStream::connect(addr).map_err(io)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(io)?;
    stream.write_all(head.as_bytes()).map_err(io)?;
    stream.write_all(&request.body).map_err(io)?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).map_err(io)?;
    let end = reply
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| PortError::Io("short reply".into()))?;
    let text = String::from_utf8_lossy(&reply[..end]);
    let mut lines = text.lines();
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| PortError::Io("no status".into()))?;
    let headers = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Ok(HttpResponse {
        status,
        headers,
        body: reply[end + 4..].to_vec(),
    })
}

/// A running server over `folder`; dropping it stops it.
pub(super) struct Running(Option<tokio::runtime::Runtime>);

impl Running {
    /// Starts the server and points the harness at it.
    pub(super) fn start(h: &Harness, folder: &Path) -> Self {
        let (config, now) = {
            let server = h.server.lock().unwrap();
            (server.config.clone(), server.now.clone())
        };
        let data = DataDir::open(folder).expect("data folder");
        let state = AxumState::durable(config, data)
            .expect("server")
            .with_clock(move || *now.lock().unwrap());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .expect("loopback");
        let addr = listener.local_addr().expect("address");
        let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
        runtime.spawn(async move { axum::serve(listener, service).await });
        h.server.lock().unwrap().real = Some(addr);
        Self(Some(runtime))
    }

    /// Stops it and waits until the folder is free again.
    fn stop(mut self, folder: &Path) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_timeout(Duration::from_secs(10));
        }
        for _ in 0..500 {
            if DataDir::open(folder).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the data folder is still in use");
    }
}

/// `cp -r` of a stopped server's folder.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folder");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn text(vault: &MemoryVault, path: &str) -> String {
    read_text(vault, path)
}

#[test]
fn a_data_folder_restored_from_its_copy_is_merged_by_both_devices() {
    let dir = tempfile::tempdir().expect("temp");
    let (folder, backup) = (dir.path().join("data"), dir.path().join("backup"));
    let h = Harness::new();
    let server = Running::start(&h, &folder);
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let (mut rng_a, mut rng_b) = (LcgRandom::new(11), LcgRandom::new(22));
    for path in ["a.md", "b.md", "c.md"] {
        seed(&vault_a, path, format!("the note {path}\n").as_bytes());
    }
    let mut client = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut a = engine(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let mut b = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut a);
    round(&mut b);

    server.stop(&folder);
    copy(&folder, &backup);
    let server = Running::start(&h, &folder);
    seed(&vault_a, "a.md", b"laptop, after the copy\n");
    seed(&vault_a, "d.md", b"written after the copy\n");
    futures::executor::block_on(vault_a.remove(&VaultPath::new("c.md").unwrap())).expect("remove");
    round(&mut a);
    round(&mut b);
    seed(&vault_b, "b.md", b"phone, after the copy\n");
    round(&mut b);

    server.stop(&folder);
    std::fs::remove_dir_all(&folder).expect("drop the folder");
    copy(&backup, &folder);
    let server = Running::start(&h, &folder);
    for device in [&mut a, &mut b] {
        let refused = futures::executor::block_on(device.sync_round());
        assert!(
            matches!(refused, Err(delu_sync::engine::EngineError::Rollback)),
            "{refused:?}"
        );
        futures::executor::block_on(device.merge_with_server()).expect("merge");
        round(device);
    }
    round(&mut a);
    round(&mut b);
    for vault in [&vault_a, &vault_b] {
        assert_eq!(text(vault, "a.md"), "laptop, after the copy\n");
        assert_eq!(text(vault, "b.md"), "phone, after the copy\n");
        assert_eq!(text(vault, "d.md"), "written after the copy\n");
        assert!(!has_conflict_copy(vault));
    }
    // c.md was deleted after the copy. Neither device held it at the press,
    // so the restored server's copy of it comes back.
    assert_eq!(text(&vault_a, "c.md"), "the note c.md\n");
    assert_eq!(text(&vault_b, "c.md"), "the note c.md\n");
    server.stop(&folder);
}
