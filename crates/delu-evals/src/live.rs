//! The live provider for `--client live`: settings from delu-llm's provider ids, the key from the dev
//! keychain. Nothing is read from the environment or a file, and a release build never reads a key.

use delu_ai::{LlmClient, ProviderConfig};

/// A provider client the binary can run on a worker thread.
pub(crate) type Client = Box<dyn LlmClient + Send + Sync>;

/// The settings for provider `id` and `model`.
#[cfg(feature = "live")]
pub(crate) fn config(id: &str, model: &str) -> Result<ProviderConfig, String> {
    delu_llm::config_for_id(id, model).ok_or_else(|| {
        format!(
            "unknown provider {id:?}; use one of: {}",
            delu_llm::DEV_PROVIDER_IDS.join(", ")
        )
    })
}

/// The settings for provider `id` and `model` (this build has no live providers).
#[cfg(not(feature = "live"))]
pub(crate) fn config(_: &str, _: &str) -> Result<ProviderConfig, String> {
    Err("this build has no live providers (the `live` feature is off)".to_owned())
}

/// A client for `config`, with the dev key of provider `id`. Debug builds only.
#[cfg(all(feature = "live", debug_assertions))]
pub(crate) fn client(config: &ProviderConfig, id: &str) -> Result<Client, String> {
    use std::sync::Arc;

    use delu_ports::{MemorySecretStore, SecretStore, SecretValue};

    let name = delu_native::dev_key_name(id).map_err(|e| e.to_string())?;
    let key = delu_native::DevKeys::new()
        .get(name)
        .map_err(|e| format!("could not read the dev key for {name}: {e}"))?
        .ok_or_else(|| {
            format!("no dev key for {name}; add it with: scripts/dev-keys.sh set {name}")
        })?;
    let secrets = Arc::new(MemorySecretStore::new());
    let slot = format!("provider/{}", delu_llm::credential_id(&config.provider));
    futures::executor::block_on(secrets.set(&slot, SecretValue::new(key.expose())))
        .map_err(|e| e.to_string())?;
    delu_llm::client_for(
        config,
        secrets,
        concat!("delu-evals/", env!("CARGO_PKG_VERSION")),
    )
    .map_err(|e| e.to_string())
}

/// A client for `config` (a release build never reads dev keys).
#[cfg(all(feature = "live", not(debug_assertions)))]
pub(crate) fn client(_: &ProviderConfig, _: &str) -> Result<Client, String> {
    Err(
        "live runs need a debug build: release builds never read dev keys (use --replay)"
            .to_owned(),
    )
}

/// A client for `config` (this build has no live providers).
#[cfg(not(feature = "live"))]
pub(crate) fn client(_: &ProviderConfig, _: &str) -> Result<Client, String> {
    Err("this build has no live providers (the `live` feature is off)".to_owned())
}

/// The decision model's HTTP client and its dev key, for `--gate jev` (debug builds only).
#[cfg(all(feature = "live", debug_assertions))]
pub(crate) fn jev_http() -> Result<
    (
        Box<dyn delu_ports::HttpClient + Send + Sync>,
        delu_ports::SecretValue,
    ),
    String,
> {
    use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture, SecretValue};

    /// `NativeHttp` run on a runtime of its own, so any executor can poll it.
    struct RtHttp {
        rt: tokio::runtime::Runtime,
        inner: delu_llm::NativeHttp,
    }

    impl HttpClient for RtHttp {
        fn send(&self, req: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            let inner = self.inner.clone();
            let task = self.rt.spawn(async move { inner.send(req).await });
            Box::pin(async move {
                task.await
                    .map_err(|e| PortError::Io(format!("the request task failed: {e}")))?
            })
        }
    }

    let name = delu_native::dev_key_name("opencode-go").map_err(|e| e.to_string())?;
    let key = delu_native::DevKeys::new()
        .get(name)
        .map_err(|e| format!("could not read the dev key for {name}: {e}"))?
        .ok_or_else(|| {
            format!("no dev key for {name}; add it with: scripts/dev-keys.sh set {name}")
        })?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let http = RtHttp {
        rt,
        inner: delu_llm::NativeHttp::new(),
    };
    Ok((Box::new(http), SecretValue::new(key.expose())))
}

/// The decision model's HTTP client (a release build never reads dev keys).
#[cfg(all(feature = "live", not(debug_assertions)))]
pub(crate) fn jev_http() -> Result<
    (
        Box<dyn delu_ports::HttpClient + Send + Sync>,
        delu_ports::SecretValue,
    ),
    String,
> {
    Err(
        "live runs need a debug build: release builds never read dev keys (use --jev-replay)"
            .to_owned(),
    )
}

/// The decision model's HTTP client (this build has no live providers).
#[cfg(not(feature = "live"))]
pub(crate) fn jev_http() -> Result<
    (
        Box<dyn delu_ports::HttpClient + Send + Sync>,
        delu_ports::SecretValue,
    ),
    String,
> {
    Err("this build has no live providers (the `live` feature is off)".to_owned())
}
