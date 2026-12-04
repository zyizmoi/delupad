//! The raw-request hook: our cache breakpoints, written onto the JSON body exactly.
//!
//! rig 0.47 carries one cache lifetime for the whole request and, on the Anthropic wire, adds a
//! top-level `cache_control` of its own besides the per-block marks. On OpenRouter and gateways it
//! sends the top-level mark only. None of that is what our cost model assumes: two breakpoints
//! (after the system prompt and after the note), each with its own TTL, and nothing after them.
//! So for the Anthropic-style wires the transport rewrites the body just before it is sent:
//! every `cache_control` rig wrote is removed, then ours are put on the blocks they belong to.
//! (The proposed upstream change that makes this unnecessary is in `crates/delu-llm/PATCHES.md`.)

use bytes::Bytes;
use delu_ai::CacheTtl;
use serde_json::{Map, Value, json};

/// Where the system prompt and the messages live in the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Anthropic Messages: top-level `system` blocks, then `messages`.
    Messages,
    /// Chat Completions: leading `system` messages, then ours, each with content blocks.
    Chat,
}

/// Our breakpoints, by position in the request we were given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Marks {
    pub(crate) layout: Layout,
    /// False for models that do not take Anthropic-style marks: every mark is removed, none added.
    pub(crate) mark_blocks: bool,
    pub(crate) system: Option<CacheTtl>,
    /// (message index, part index, ttl) in our request.
    pub(crate) parts: Vec<(usize, usize, CacheTtl)>,
}

/// What to change in a request body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rewrite {
    pub(crate) marks: Option<Marks>,
    /// OpenRouter: only route to upstreams that honour every parameter we send.
    pub(crate) require_parameters: bool,
}

impl Rewrite {
    pub(crate) fn is_noop(&self) -> bool {
        self.marks.is_none() && !self.require_parameters
    }

    /// The rewritten body, or `None` when the body is not a JSON object (it is then sent as is).
    pub(crate) fn apply(&self, body: &[u8]) -> Option<Bytes> {
        let mut v: Value = serde_json::from_slice(body).ok()?;
        let root = v.as_object_mut()?;
        if let Some(m) = &self.marks {
            strip_marks(root);
            if m.mark_blocks {
                match m.layout {
                    Layout::Messages => mark_messages(root, m),
                    Layout::Chat => mark_chat(root, m),
                }
            }
        }
        if self.require_parameters {
            match root.get_mut("provider").and_then(Value::as_object_mut) {
                Some(p) => {
                    p.insert("require_parameters".into(), Value::Bool(true));
                }
                None => {
                    root.insert("provider".into(), json!({ "require_parameters": true }));
                }
            }
        }
        serde_json::to_vec(&v).ok().map(Bytes::from)
    }
}

fn mark(ttl: CacheTtl) -> Value {
    match ttl {
        CacheTtl::OneHour => json!({ "type": "ephemeral", "ttl": "1h" }),
        // The provider default is five minutes; the wire says nothing.
        _ => json!({ "type": "ephemeral" }),
    }
}

fn strip_marks(map: &mut Map<String, Value>) {
    map.remove("cache_control");
    map.remove("cacheControl");
    for v in map.values_mut() {
        strip_value(v);
    }
}

fn strip_value(v: &mut Value) {
    match v {
        Value::Object(m) => strip_marks(m),
        Value::Array(a) => a.iter_mut().for_each(strip_value),
        _ => {}
    }
}

/// The content as a list of blocks (a plain string becomes one text block).
fn blocks(content: &mut Value) -> Option<&mut Vec<Value>> {
    if let Value::String(s) = content {
        *content = json!([{ "type": "text", "text": s }]);
    }
    content.as_array_mut()
}

/// Marks block `index` of `content` (the last block when `index` is past the end).
fn mark_block(content: &mut Value, index: usize, ttl: CacheTtl) {
    let Some(items) = blocks(content) else {
        return;
    };
    let end = items.len().saturating_sub(1);
    if let Some(obj) = items.get_mut(index.min(end)).and_then(Value::as_object_mut) {
        obj.insert("cache_control".into(), mark(ttl));
    }
}

fn mark_messages(root: &mut Map<String, Value>, m: &Marks) {
    if let (Some(ttl), Some(system)) = (m.system, root.get_mut("system")) {
        mark_block(system, usize::MAX, ttl);
    }
    if let Some(msgs) = root.get_mut("messages").and_then(Value::as_array_mut) {
        for &(i, j, ttl) in &m.parts {
            if let Some(content) = msgs.get_mut(i).and_then(|x| x.get_mut("content")) {
                mark_block(content, j, ttl);
            }
        }
    }
}

fn is_system(msg: &Value) -> bool {
    matches!(
        msg.get("role").and_then(Value::as_str),
        Some("system" | "developer")
    )
}

fn mark_chat(root: &mut Map<String, Value>, m: &Marks) {
    let Some(msgs) = root.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    let lead = msgs.iter().take_while(|x| is_system(x)).count();
    if let Some(ttl) = m.system
        && lead > 0
        && let Some(content) = msgs.get_mut(lead - 1).and_then(|x| x.get_mut("content"))
    {
        mark_block(content, usize::MAX, ttl);
    }
    for &(i, j, ttl) in &m.parts {
        if let Some(content) = msgs
            .get_mut(lead.saturating_add(i))
            .and_then(|x| x.get_mut("content"))
        {
            mark_block(content, j, ttl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(layout: Layout) -> Marks {
        Marks {
            layout,
            mark_blocks: true,
            system: Some(CacheTtl::OneHour),
            parts: vec![(0, 0, CacheTtl::FiveMinutes)],
        }
    }

    fn run(r: &Rewrite, v: &Value) -> Value {
        let out = r.apply(v.to_string().as_bytes()).expect("rewritten");
        serde_json::from_slice(&out).expect("json")
    }

    fn count(v: &Value) -> usize {
        match v {
            Value::Object(m) => {
                usize::from(m.contains_key("cache_control")) + m.values().map(count).sum::<usize>()
            }
            Value::Array(a) => a.iter().map(count).sum(),
            _ => 0,
        }
    }

    #[test]
    fn anthropic_loses_the_top_level_mark_and_gets_a_ttl_per_breakpoint() {
        let body = json!({
            "cache_control": {"type": "ephemeral", "ttl": "1h"},
            "system": [{"type": "text", "text": "rules", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "note", "cache_control": {"type": "ephemeral", "ttl": "1h"}},
                {"type": "text", "text": "tail"}]}]
        });
        let r = Rewrite {
            marks: Some(marks(Layout::Messages)),
            require_parameters: false,
        };
        let out = run(&r, &body);
        assert_eq!(count(&out), 2);
        assert!(out.get("cache_control").is_none());
        assert_eq!(
            out["system"][0]["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
        assert_eq!(
            out["messages"][0]["content"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert!(
            out["messages"][0]["content"][1]
                .get("cache_control")
                .is_none()
        );
    }

    #[test]
    fn chat_wires_get_per_block_marks_after_the_leading_system_messages() {
        let body = json!({
            "cache_control": {"type": "ephemeral"},
            "messages": [
                {"role": "system", "content": "rules"},
                {"role": "user", "content": [{"type": "text", "text": "note"}, {"type": "text", "text": "tail"}]}]
        });
        let r = Rewrite {
            marks: Some(marks(Layout::Chat)),
            require_parameters: true,
        };
        let out = run(&r, &body);
        assert_eq!(count(&out), 2, "{out}");
        assert_eq!(
            out["messages"][0]["content"][0]["cache_control"]["ttl"],
            "1h"
        );
        assert_eq!(
            out["messages"][1]["content"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert_eq!(out["provider"]["require_parameters"], true);
    }

    #[test]
    fn other_models_lose_every_mark_and_get_none() {
        let body = json!({"cache_control": {"type": "ephemeral"},
            "messages": [{"role": "user", "content": [{"type": "text", "text": "x"}]}]});
        let mut m = marks(Layout::Chat);
        m.mark_blocks = false;
        let out = run(
            &Rewrite {
                marks: Some(m),
                require_parameters: false,
            },
            &body,
        );
        assert_eq!(count(&out), 0);
    }

    #[test]
    fn require_parameters_merges_into_an_existing_provider_object() {
        let body = json!({"provider": {"order": ["x"]}});
        let out = run(
            &Rewrite {
                marks: None,
                require_parameters: true,
            },
            &body,
        );
        assert_eq!(
            out["provider"],
            json!({"order": ["x"], "require_parameters": true})
        );
    }

    #[test]
    fn surprising_bodies_are_left_alone_not_panicked_on() {
        let r = Rewrite {
            marks: Some(marks(Layout::Messages)),
            require_parameters: false,
        };
        assert!(r.apply(b"not json").is_none());
        assert!(r.apply(b"[1,2]").is_none());
        let odd = json!({"system": 7, "messages": [{"content": 3}, 5]});
        let out = run(&r, &odd);
        assert_eq!(out, odd);
        let missing = json!({"messages": []});
        assert_eq!(run(&r, &missing), missing);
    }

    #[test]
    fn a_part_index_past_the_end_marks_the_last_block() {
        let body = json!({"messages": [{"role": "user", "content": "just one string"}]});
        let mut m = marks(Layout::Messages);
        m.system = None;
        m.parts = vec![(0, 5, CacheTtl::OneHour)];
        let out = run(
            &Rewrite {
                marks: Some(m),
                require_parameters: false,
            },
            &body,
        );
        assert_eq!(
            out["messages"][0]["content"][0]["cache_control"]["ttl"],
            "1h"
        );
    }
}
