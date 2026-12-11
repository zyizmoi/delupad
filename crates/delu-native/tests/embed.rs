//! Loading the embedding model from a folder.

use std::fs;

use delu_embed::{EmbedError, Embedder};
use delu_native::{VOCAB_FILE, WEIGHTS_FILE, lazy_static_model, load_static_model};

/// A 3-token, 2-dimension safetensors file.
fn weights() -> Vec<u8> {
    let data: Vec<u8> = [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let header = format!(
        r#"{{"embeddings":{{"dtype":"F32","shape":[3,2],"data_offsets":[0,{}]}}}}"#,
        data.len()
    );
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend(header.bytes());
    out.extend(data);
    out
}

#[test]
fn a_model_folder_loads_lazily_and_embeds() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(WEIGHTS_FILE), weights()).unwrap();
    fs::write(dir.path().join(VOCAB_FILE), "[UNK]\ncats\ndogs\n").unwrap();
    let lazy = lazy_static_model(dir.path());
    assert!(!lazy.is_loaded());
    assert_eq!(lazy.dim(), 2);
    assert!(lazy.is_loaded());
    assert_eq!(lazy.embed("dogs"), vec![0.0, 1.0]);
}

#[test]
fn a_missing_or_broken_model_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        load_static_model(dir.path()),
        Err(EmbedError::Unavailable(_))
    ));
    fs::write(dir.path().join(WEIGHTS_FILE), b"junk").unwrap();
    fs::write(dir.path().join(VOCAB_FILE), "a\n").unwrap();
    assert!(matches!(
        load_static_model(dir.path()),
        Err(EmbedError::Weights(_))
    ));
    fs::write(dir.path().join(WEIGHTS_FILE), weights()).unwrap();
    fs::write(dir.path().join(VOCAB_FILE), [0xff_u8, 0xfe]).unwrap();
    assert!(matches!(
        load_static_model(dir.path()),
        Err(EmbedError::Vocab(_))
    ));
}
#[test]
fn a_truncated_model_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = weights();
    w.truncate(w.len() - 4);
    fs::write(dir.path().join(WEIGHTS_FILE), w).unwrap();
    fs::write(dir.path().join(VOCAB_FILE), "[UNK]\ncats\ndogs\n").unwrap();
    assert!(matches!(
        load_static_model(dir.path()),
        Err(EmbedError::Weights(_))
    ));
    // A header length claiming more than the file holds.
    let mut bad = weights();
    bad[..8].copy_from_slice(&u64::MAX.to_le_bytes());
    fs::write(dir.path().join(WEIGHTS_FILE), bad).unwrap();
    assert!(matches!(
        load_static_model(dir.path()),
        Err(EmbedError::Weights(_))
    ));
}
