//! Delu Pad switches. The fork is Markdown-only: Feishu DocxXML (.xml) documents cannot be created
//! from the UI. The code stays compiled so upstream merges stay small; flip a flag
//! to bring a feature back.

/// Feishu DocxXML documents: New document (as .xml) and Import DocxXML. Off means
/// every new document is a Markdown file.
pub(crate) const XML_DOCS: bool = false;
