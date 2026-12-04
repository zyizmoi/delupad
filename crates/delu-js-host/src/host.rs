//! The engine thread: a `QuickJS` runtime driven by a current-thread tokio runtime.

use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Ctx, Function, Object, Promise};
use tokio::sync::{mpsc, oneshot};

use crate::bridge;
use crate::error::JsHostError;

/// How to start the engine.
#[derive(Clone)]
pub struct HostConfig {
    /// The bundled harness (one JS file, e.g. from `bun build`). It must define a global
    /// `run(requestJson) -> Promise<string>`, as a global, `deluAiHarness.run` (the real bundle) or `DeluHarness.run`.
    pub harness_js: Arc<str>,
    /// Transport behind the injected `fetch`.
    pub http: Arc<dyn delu_ports::HttpClient + Send + Sync>,
    /// Heap limit for the JS engine in bytes.
    pub memory_limit: usize,
    /// Deadline for one `run` call.
    pub call_timeout: Duration,
}

impl HostConfig {
    /// A config with a 64 MiB heap limit and a 120 s call deadline.
    #[must_use]
    pub fn new(
        harness_js: impl Into<Arc<str>>,
        http: Arc<dyn delu_ports::HttpClient + Send + Sync>,
    ) -> Self {
        Self {
            harness_js: harness_js.into(),
            http,
            memory_limit: 64 * 1024 * 1024,
            call_timeout: Duration::from_secs(120),
        }
    }
}

impl std::fmt::Debug for HostConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostConfig")
            .field("harness_bytes", &self.harness_js.len())
            .field("memory_limit", &self.memory_limit)
            .field("call_timeout", &self.call_timeout)
            .finish_non_exhaustive()
    }
}

struct Job {
    request: String,
    reply: oneshot::Sender<Result<String, JsHostError>>,
}

/// A running JS engine. Cheap to share by reference; dropping it stops the thread.
#[derive(Debug)]
pub struct JsHost {
    tx: mpsc::Sender<Job>,
}

impl JsHost {
    /// Starts the engine thread and loads the polyfills and the harness. Blocks until ready.
    ///
    /// # Errors
    /// [`JsHostError::Unavailable`] if the thread cannot start, [`JsHostError::Load`] if a
    /// script fails or the harness has no `run`.
    pub fn start(config: HostConfig) -> Result<Self, JsHostError> {
        let (tx, rx) = mpsc::channel::<Job>(16);
        let (ready_tx, ready_rx) = std_mpsc::channel::<Result<(), JsHostError>>();
        std::thread::Builder::new()
            .name("delu-js-host".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(JsHostError::Unavailable(e.to_string())));
                        return;
                    }
                };
                rt.block_on(engine_main(config, rx, ready_tx));
            })
            .map_err(|e| JsHostError::Unavailable(e.to_string()))?;
        ready_rx
            .recv()
            .map_err(|_| JsHostError::Unavailable("engine thread exited".into()))??;
        Ok(Self { tx })
    }

    /// Calls the harness `run` with a JSON request and returns its JSON response.
    ///
    /// # Errors
    /// [`JsHostError::Script`] if the harness throws, [`JsHostError::Timeout`] past the
    /// deadline, [`JsHostError::Unavailable`] if the engine stopped.
    pub async fn run(&self, request_json: String) -> Result<String, JsHostError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Job {
                request: request_json,
                reply,
            })
            .await
            .map_err(|_| JsHostError::Unavailable("engine stopped".into()))?;
        rx.await
            .map_err(|_| JsHostError::Unavailable("engine stopped".into()))?
    }
}

fn describe(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    match e {
        rquickjs::Error::Exception => {
            let ex = ctx.catch();
            if let Some(o) = ex.as_object() {
                let msg: String = o.get("message").unwrap_or_default();
                if !msg.is_empty() {
                    return msg;
                }
            }
            ex.as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_else(|| "uncaught exception".into())
        }
        other => other.to_string(),
    }
}

async fn engine_main(
    config: HostConfig,
    mut rx: mpsc::Receiver<Job>,
    ready: std_mpsc::Sender<Result<(), JsHostError>>,
) {
    let setup = async {
        let rt = AsyncRuntime::new().map_err(|e| JsHostError::Unavailable(e.to_string()))?;
        rt.set_memory_limit(config.memory_limit).await;
        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| JsHostError::Unavailable(e.to_string()))?;
        let http = Arc::clone(&config.http);
        let harness = Arc::clone(&config.harness_js);
        ctx.async_with(async move |ctx| {
            let load = || -> Result<(), String> {
                bridge::install(&ctx, http).map_err(|e| describe(&ctx, e))?;
                ctx.eval::<(), _>(crate::POLYFILLS_JS)
                    .map_err(|e| describe(&ctx, e))?;
                ctx.eval::<(), _>(harness.as_bytes().to_vec())
                    .map_err(|e| describe(&ctx, e))?;
                entry(&ctx).map(|_| ())
            };
            load().map_err(JsHostError::Load)
        })
        .await
        .map_err(|e| JsHostError::Load(format!("{e:?}")))??;
        Ok::<_, JsHostError>((rt, ctx))
    };
    let (rt, ctx) = match setup.await {
        Ok(v) => {
            let _ = ready.send(Ok(()));
            v
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };

    while let Some(job) = rx.recv().await {
        let deadline = config.call_timeout;
        let call = ctx.async_with(async |ctx| {
            let result: Result<String, String> = async {
                let run = entry(&ctx)?;
                let promise: Promise = run
                    .call((job.request.as_str(),))
                    .catch(&ctx)
                    .map_err(|e| e.to_string())?;
                promise
                    .into_future::<String>()
                    .await
                    .map_err(|e| describe(&ctx, e))
            }
            .await;
            result
        });
        let out = match tokio::time::timeout(deadline, call).await {
            Ok(Ok(Ok(s))) => Ok(s),
            Ok(Ok(Err(m))) => Err(JsHostError::Script(m)),
            Ok(Err(e)) => Err(JsHostError::Unavailable(format!("{e:?}"))),
            Err(_) => Err(JsHostError::Timeout),
        };
        let _ = job.reply.send(out);
    }
    let _ = rt.idle().await;
}

/// Finds the harness entry point: global `run`, else `DeluHarness.run`.
fn entry<'js>(ctx: &Ctx<'js>) -> Result<Function<'js>, String> {
    let g = ctx.globals();
    if let Ok(f) = g.get::<_, Function>("run") {
        return Ok(f);
    }
    for ns in ["deluAiHarness", "DeluHarness"] {
        if let Ok(f) = g
            .get::<_, Object>(ns)
            .and_then(|o| o.get::<_, Function>("run"))
        {
            return Ok(f);
        }
    }
    Err("harness defines no global run(), deluAiHarness.run() or DeluHarness.run()".to_string())
}
