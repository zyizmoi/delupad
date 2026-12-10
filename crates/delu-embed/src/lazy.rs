//! Loading the model only when something asks for an embedding.

use std::sync::{Arc, OnceLock};

use crate::{EmbedError, Embedder};

type Loader = Box<dyn Fn() -> Result<Arc<dyn Embedder>, EmbedError> + Send + Sync>;

/// An [`Embedder`] that loads its model on first use.
///
/// The loader is the platform's job (read two files, or fetch them): it runs once, on the first
/// call to [`available`](Embedder::available), [`dim`](Embedder::dim) or
/// [`embed`](Embedder::embed), and never if nothing asks. Callers that turn contradiction
/// search off simply never touch it, so the model's memory is never paid. A failed load is
/// remembered (see [`error`](Self::error)) and not retried.
///
/// ```
/// use std::sync::Arc;
/// use delu_embed::{EmbedError, Embedder, HashingEmbedder, LazyEmbedder};
///
/// let lazy = LazyEmbedder::new(|| Ok(Arc::new(HashingEmbedder::new(64))));
/// assert!(!lazy.is_loaded());
/// assert_eq!(lazy.embed("parking mandates").len(), 64);
/// assert!(lazy.is_loaded());
///
/// let broken = LazyEmbedder::new(|| Err(EmbedError::Unavailable("no model".into())));
/// assert!(!broken.available());
/// assert!(broken.embed("anything").is_empty());
/// assert!(broken.error().is_some());
/// ```
pub struct LazyEmbedder {
    loader: Loader,
    cell: OnceLock<Result<Arc<dyn Embedder>, EmbedError>>,
}

impl std::fmt::Debug for LazyEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyEmbedder")
            .field("loaded", &self.is_loaded())
            .finish_non_exhaustive()
    }
}

impl LazyEmbedder {
    /// Wraps a loader. Nothing runs yet.
    pub fn new(
        loader: impl Fn() -> Result<Arc<dyn Embedder>, EmbedError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            loader: Box::new(loader),
            cell: OnceLock::new(),
        }
    }

    /// True once the loader has run (whether or not it worked).
    pub fn is_loaded(&self) -> bool {
        self.cell.get().is_some()
    }

    fn get(&self) -> &Result<Arc<dyn Embedder>, EmbedError> {
        self.cell.get_or_init(|| (self.loader)())
    }

    /// Why the model could not be loaded, if it could not. Loads the model if needed.
    pub fn error(&self) -> Option<&EmbedError> {
        self.get().as_ref().err()
    }
}

impl Embedder for LazyEmbedder {
    fn dim(&self) -> usize {
        self.get().as_ref().map_or(0, |m| m.dim())
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        self.get()
            .as_ref()
            .map_or_else(|_| Vec::new(), |m| m.embed(text))
    }

    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        match self.get().as_ref() {
            Ok(m) => m.embed_into(text, out),
            Err(_) => out.clear(),
        }
    }

    fn available(&self) -> bool {
        self.get().is_ok()
    }
}
