//! Loading the static embedding model from a folder, only when something asks for it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use delu_embed::{EmbedError, Embedder, LazyEmbedder, StaticModel};

/// Name of the weights file in a model folder.
pub const WEIGHTS_FILE: &str = "model.safetensors";
/// Name of the vocabulary file in a model folder.
pub const VOCAB_FILE: &str = "vocab.txt";

/// Reads a model2vec model (`model.safetensors` and `vocab.txt`) from `dir`.
///
/// # Errors
/// [`EmbedError::Unavailable`] if a file is missing or unreadable, and the model's own errors if
/// the files are not a usable model.
pub fn load_static_model(dir: &Path) -> Result<StaticModel, EmbedError> {
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read(&path)
            .map_err(|e| EmbedError::Unavailable(format!("{}: {e}", path.display())))
    };
    let weights = read(WEIGHTS_FILE)?;
    let vocab = String::from_utf8(read(VOCAB_FILE)?)
        .map_err(|_| EmbedError::Vocab(format!("{VOCAB_FILE} is not UTF-8")))?;
    StaticModel::from_parts(&weights, &vocab)
}

/// An embedder that reads the model in `dir` the first time it is asked to embed something.
///
/// Nothing is read (and no memory is used) until then, so hand it to the reader only while
/// contradiction search is on. If the folder has no model, [`available`](Embedder::available)
/// is false and the reader falls back to keywords.
///
/// ```
/// use delu_embed::Embedder;
///
/// let lazy = delu_native::lazy_static_model("/no/such/model");
/// assert!(!lazy.is_loaded());
/// assert!(!lazy.available()); // the load is tried here, and fails
/// assert!(lazy.error().is_some());
/// ```
pub fn lazy_static_model(dir: impl Into<PathBuf>) -> LazyEmbedder {
    let dir = dir.into();
    LazyEmbedder::new(move || load_static_model(&dir).map(|m| Arc::new(m) as Arc<dyn Embedder>))
}
