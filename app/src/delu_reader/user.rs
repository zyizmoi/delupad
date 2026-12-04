//! The writer's own highlights and notes: what the selection bar's Highlight and Note, the
//! keyboard toolbar's highlight key and Cmd/Ctrl+Shift+Y and K do. The words of a note are the
//! writer's; this code never produces text.

use delu_annot::Kind;
use gpui::Context;

use crate::app::Workspace;
use crate::model::BlockId;

impl Workspace {
    /// Highlights (`body` empty) or notes (`body` the writer's own words) each selected range.
    /// Returns how many were added.
    pub(crate) fn reader_add_user(&mut self, ranges: &[(BlockId, std::ops::Range<usize>)], body: &str, cx: &mut Context<Self>) -> usize {
        let (Some(path), Some(ed)) = (self.reader.path.clone(), self.editor.clone()) else { return 0 };
        let kind = if body.trim().is_empty() { Kind::Highlight } else { Kind::Comment };
        let mut n = 0;
        for (block, r) in ranges {
            let Some(text) = ed.read(cx).touch_block_text(*block) else { continue };
            let (Some(quote), Some(prefix)) = (text.get(r.clone()), text.get(..r.start)) else { continue };
            let Some(b) = self.reader.bridge.as_mut() else { break };
            match b.add_user(&path, quote, prefix, kind, body.trim()) {
                Ok(_) => n += 1,
                Err(e) => self.reader.error = Some(e.to_string()),
            }
        }
        if n > 0 {
            self.reader_refresh(cx);
        }
        n
    }

    /// The writer's own highlights and notes of the open note: (kind, quote, body).
    pub(crate) fn reader_user_notes(&self) -> Vec<(Kind, String, String)> {
        let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_ref()) else { return vec![] };
        b.annotations(path).into_iter().filter(|a| a.kind.is_user()).map(|a| (a.kind, a.anchor.exact.clone(), a.body.clone())).collect()
    }
}
