//! The lock code of the reader page: `delu-share` as the browser calls it. No logic lives
//! here; `boot.js` fetches and this opens.
#![allow(unsafe_code, reason = "the exports wasm-bindgen writes")]

use delu_share::{LinkId, Opening, ReadingKey};
use wasm_bindgen::prelude::*;

/// Whether what follows `#` in the address is a whole key.
#[wasm_bindgen]
#[must_use]
pub fn whole_link(fragment: &str) -> bool {
    ReadingKey::from_fragment(fragment).is_ok()
}

/// One version of a shared note being opened.
#[wasm_bindgen]
pub struct Reading(Opening);

fn said(error: &delu_share::Error) -> JsError {
    JsError::new(&error.to_string())
}

#[wasm_bindgen]
impl Reading {
    /// Opens the manifest of `link` with the key in `fragment`.
    ///
    /// # Errors
    /// If the link or key is not whole, or the manifest does not open with it.
    #[wasm_bindgen(constructor)]
    pub fn new(link: &str, fragment: &str, manifest: &[u8]) -> Result<Reading, JsError> {
        let link: LinkId = link.parse().map_err(|e| said(&e))?;
        let key = ReadingKey::from_fragment(fragment).map_err(|e| said(&e))?;
        Opening::new(&key, link, manifest)
            .map(Self)
            .map_err(|e| said(&e))
    }

    /// The pieces to fetch.
    #[must_use]
    pub fn needed(&self) -> Vec<String> {
        self.0.needed().iter().map(ToString::to_string).collect()
    }

    /// Takes one fetched piece.
    ///
    /// # Errors
    /// If it is not that piece of this link.
    pub fn add(&mut self, piece: &str, bytes: &[u8]) -> Result<(), JsError> {
        let id = piece.parse().map_err(|_| JsError::new("not a piece id"))?;
        self.0.add(id, bytes).map_err(|e| said(&e))
    }

    /// The note as a document.
    ///
    /// # Errors
    /// While pieces are still missing.
    pub fn page(&self) -> Result<String, JsError> {
        self.0.page().map_err(|e| said(&e))
    }
}
