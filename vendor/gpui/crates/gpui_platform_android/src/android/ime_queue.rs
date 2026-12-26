//! The keyboard's calls on their way from the JVM main thread to the app thread, and the editor's
//! state on its way back (delu 0189). The Java side is `dev.zed.gpui.ImeActivity`: it answers
//! the keyboard from its own copy of the focused text, and sends each call here in the order made.
//! The run loop applies them one at a time to the focused input handler with
//! [`gpui::ImeSession`], then reports the editor back.
//!
//! Nothing here logs: a call holds what the person typed.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Mutex;

use anyhow::{Context as _, Result};
use gpui::ImeOp;
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    sys::{jint, jlong},
};

use super::android_app;
use super::jni_glue::with_activity;

/// How `ImeActivity` numbers a key's release and its repeat; a first press is 0.
const RELEASE: jint = 1;
const REPEAT: jint = 2;

/// One call the keyboard made.
pub(crate) enum ImeCall {
    /// A change of text or selection.
    Edit(ImeOp),
    /// A key, soft or attached, and the character it types.
    Key { code: u32, down: bool, repeat: bool, meta: u32, typed: Option<char> },
    /// `performEditorAction`: the Done, Go, Search or Send key.
    Action,
    /// The keyboard started over, so it holds no composing text.
    Restarted,
}

/// A queued call: what it was, the field it was made on and its number.
pub(crate) struct QueuedImeCall {
    pub(crate) call: ImeCall,
    pub(crate) field: i32,
    pub(crate) seq: i64,
}

/// What the keyboard is told about the focused field.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ShownField {
    /// Goes up when the focus moves to another field.
    pub(crate) field: i32,
    pub(crate) text: String,
    /// The fixed end of the selection, in UTF-16 units.
    pub(crate) anchor: usize,
    /// The caret.
    pub(crate) head: usize,
    pub(crate) composing: Option<Range<usize>>,
}

impl ShownField {
    /// The same field, text and selection: the editor changed nothing.
    pub(crate) fn same_editor(&self, other: &Self) -> bool {
        (self.field, self.anchor, self.head) == (other.field, other.anchor, other.head)
            && self.text == other.text
    }
}

static QUEUE: Mutex<VecDeque<QueuedImeCall>> = Mutex::new(VecDeque::new());

/// The oldest queued call. Called on the app thread.
pub(crate) fn pop() -> Option<QueuedImeCall> {
    QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .pop_front()
}

fn push(call: QueuedImeCall) {
    QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push_back(call);
    if let Some(app) = android_app() {
        app.create_waker().wake();
    }
}

/// The call numbered `kind` in `ImeActivity`.
fn ime_call(kind: jint, text: String, a: jint, b: jint, c: jint) -> Option<ImeCall> {
    let offset = |value: jint| usize::try_from(value).unwrap_or(0);
    let edit = match kind {
        0 => ImeOp::CommitText { text, new_cursor: a },
        1 => ImeOp::SetComposingText { text, new_cursor: a },
        2 => ImeOp::SetComposingRegion { start: offset(a), end: offset(b) },
        3 => ImeOp::FinishComposing,
        4 => ImeOp::SetSelection { start: offset(a), end: offset(b) },
        5 => ImeOp::DeleteSurrounding { before: offset(a), after: offset(b) },
        6 => ImeOp::DeleteSurroundingCodePoints { before: offset(a), after: offset(b) },
        7 => ImeOp::ReplaceText { start: offset(a), end: offset(b), text, new_cursor: c },
        8 => {
            return Some(ImeCall::Key {
                code: u32::try_from(a).ok()?,
                down: b != RELEASE,
                repeat: b == REPEAT,
                meta: c as u32,
                typed: text.chars().next(),
            });
        }
        9 => return Some(ImeCall::Action),
        10 => return Some(ImeCall::Restarted),
        _ => return None,
    };
    Some(ImeCall::Edit(edit))
}

/// JNI entry point of `dev.zed.gpui.NativeBridge.onImeCall`.
///
/// # Safety
///
/// Only ever called by the JVM through the matching `native` declaration in
/// `dev.zed.gpui.NativeBridge`, which passes a `String` for `text`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onImeCall<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    kind: jint,
    text: JString<'caller>,
    a: jint,
    b: jint,
    c: jint,
    field: jint,
    seq: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let text = text.mutf8_chars(env)?.to_str().into_owned();
        if let Some(call) = ime_call(kind, text, a, b, c) {
            push(QueuedImeCall { call, field, seq });
        }
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// Tell the keyboard's view what the editor holds, after the call numbered `seq`.
pub(crate) fn report(shown: &ShownField, oldest: i32, seq: i64, secret: bool) {
    let Some(app) = android_app() else {
        return;
    };
    let offset = |value: usize| jint::try_from(value).unwrap_or(jint::MAX);
    let composing = shown
        .composing
        .as_ref()
        .map_or((-1, -1), |range| (offset(range.start), offset(range.end)));
    let result: Result<()> = with_activity(&app, |env, activity| {
        let text = env.new_string(&shown.text).context("alloc text")?;
        env.call_method(
            activity,
            jni_str!("deluImeUpdate"),
            jni_sig!((
                seq: jlong,
                field: jint,
                oldest: jint,
                text: "java.lang.String",
                anchor: jint,
                head: jint,
                composing_start: jint,
                composing_end: jint,
                secret: jboolean
            ) -> void),
            &[
                JValue::Long(seq),
                JValue::Int(shown.field),
                JValue::Int(oldest),
                JValue::Object(&text),
                JValue::Int(offset(shown.anchor)),
                JValue::Int(offset(shown.head)),
                JValue::Int(composing.0),
                JValue::Int(composing.1),
                JValue::Bool(secret),
            ],
        )
        .context("Activity.deluImeUpdate")?;
        Ok(())
    });
    if let Err(error) = result {
        log::warn!("android keyboard: reporting the field failed: {error:#}");
    }
}
