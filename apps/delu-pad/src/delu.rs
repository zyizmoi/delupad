//! Delupad switches. The fork is Markdown-only: Feishu DocxXML (.xml) documents cannot be created
//! from the UI. The code stays compiled so upstream merges stay small; flip a flag
//! to bring a feature back.

/// Feishu DocxXML documents: Import DocxXML. Every new note is a Markdown file either way.
pub(crate) const XML_DOCS: bool = false;
