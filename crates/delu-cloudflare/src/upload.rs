//! The upload of the finished server: the same Durable Object, limits and compatibility date
//! as `crates/delu-sync-server/wrangler.toml` (a test holds the two together).

use delu_ports::SecretValue;
use serde_json::json;

use crate::ServerFiles;
use crate::api::PASSWORD_SECRET;

pub(crate) const COMPATIBILITY_DATE: &str = "2025-09-03";
pub(crate) const CLASS: &str = "VaultObject";
/// Name, namespace id and requests a minute.
pub(crate) const LIMITS: [(&str, &str, u32); 3] = [
    ("SLOT_CHALLENGE_LIMITER", "771001", 60),
    ("PAIRING_LIMITER", "771002", 120),
    ("SIGNED_LIMITER", "771003", 120),
];

/// The upload of the server. With a password it is a first one: the secret is set and the
/// storage made. Without, it is an update: the secrets the Worker has are kept
/// (`keep_bindings`) and so is its storage. Logging stays off: the server's addresses carry
/// the library's id. `None` when the files the build carries are damaged.
pub(crate) fn body(
    files: ServerFiles,
    password: Option<&SecretValue>,
    boundary: &str,
) -> Option<Vec<u8>> {
    let inflate = |packed| miniz_oxide::inflate::decompress_to_vec_zlib(packed).ok();
    let script = inflate(files.script)?;
    let wasm = inflate(files.wasm)?;
    let mut bindings = vec![json!({
        "type": "durable_object_namespace", "name": "VAULTS", "class_name": CLASS,
    })];
    bindings.extend(LIMITS.map(|(name, namespace_id, limit)| {
        json!({
            "type": "ratelimit", "name": name, "namespace_id": namespace_id,
            "simple": { "limit": limit, "period": 60 },
        })
    }));
    let mut metadata = json!({
        "main_module": "index.js",
        "compatibility_date": COMPATIBILITY_DATE,
        "observability": { "enabled": false },
    });
    if let Some(password) = password {
        bindings.push(json!({
            "type": "secret_text", "name": PASSWORD_SECRET, "text": password.expose(),
        }));
        metadata["migrations"] = json!({ "new_tag": "v1", "new_sqlite_classes": [CLASS] });
    } else {
        metadata["keep_bindings"] = json!(["secret_text"]);
    }
    metadata["bindings"] = bindings.into();
    let metadata = metadata.to_string();

    let mut body = Vec::with_capacity(script.len() + wasm.len() + 2048);
    for (name, file, kind, bytes) in [
        (
            "metadata",
            "metadata.json",
            "application/json",
            metadata.as_bytes(),
        ),
        (
            "index.js",
            "index.js",
            "application/javascript+module",
            &script[..],
        ),
        (
            "index_bg.wasm",
            "index_bg.wasm",
            "application/wasm",
            &wasm[..],
        ),
    ] {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: {kind}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_version_is_the_servers_own() {
        let handler = include_str!("../../delu-sync-server/src/handler.rs");
        let line = format!("pub const SERVER_VERSION: u32 = {};", crate::SERVER_VERSION);
        assert!(handler.contains(&line), "{line}");
    }

    #[test]
    fn the_upload_is_set_up_like_wrangler_toml() {
        let toml = include_str!("../../delu-sync-server/wrangler.toml");
        for line in [
            format!("compatibility_date = \"{COMPATIBILITY_DATE}\""),
            format!("class_name = \"{CLASS}\""),
            format!("new_sqlite_classes = [\"{CLASS}\"]"),
            "[observability]\nenabled = false".to_owned(),
        ] {
            assert!(toml.contains(&line), "{line}");
        }
        for (name, id, limit) in LIMITS {
            let block = format!(
                "name = \"{name}\"\nnamespace_id = \"{id}\"\n\n[ratelimits.simple]\nlimit = {limit}\nperiod = 60"
            );
            assert!(toml.contains(&block), "{name}");
        }
        assert_eq!(toml.matches("[[ratelimits]]").count(), LIMITS.len());
    }
}
