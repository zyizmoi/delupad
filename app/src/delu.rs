//! Delu Pad switches. The fork is Markdown-only: databases (.sqlite tables), boards
//! (.excalidraw whiteboards) and Feishu DocxXML (.xml) documents cannot be created
//! from the UI. The code stays compiled so upstream merges stay small; flip a flag
//! to bring a feature back.

/// Databases (data tables): New database, New database from CSV.
pub(crate) const DATABASES: bool = false;
/// Boards (whiteboards): New board.
pub(crate) const BOARDS: bool = false;
/// Feishu DocxXML documents: New document (as .xml) and Import DocxXML. Off means
/// every new document is a Markdown file.
pub(crate) const XML_DOCS: bool = false;
