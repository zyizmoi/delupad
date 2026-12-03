//! The one future alias used by every async port.

/// Boxed future returned by port methods.
///
/// On native targets it is `Send` so adapters can run on any executor; on wasm32 it is not,
/// because browser objects (JS handles) are single-threaded.
#[cfg(not(target_arch = "wasm32"))]
pub type PortFuture<'a, T> = futures::future::BoxFuture<'a, T>;

/// Boxed future returned by port methods (wasm32: not `Send`).
#[cfg(target_arch = "wasm32")]
pub type PortFuture<'a, T> = futures::future::LocalBoxFuture<'a, T>;
