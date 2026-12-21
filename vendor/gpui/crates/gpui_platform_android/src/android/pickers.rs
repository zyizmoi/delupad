//! Storage Access Framework (file picker) and PhotoPicker (image picker)
//! integration for [`gpui::Platform::prompt_for_paths`] and the higher-level
//! [`pick_files`] / [`pick_images`] helpers.
//!
//! Android pickers are *Activities*: you build an [`Intent`] and hand it to
//! [`Activity.startActivityForResult`], the system shows the picker UI, and
//! the chosen URI(s) come back through the host Activity's
//! [`onActivityResult`] override — asynchronously, on the JVM's main
//! thread. This module wires that round-trip:
//!
//! 1. [`pick_files`] / [`pick_images`] / [`pick_directory`] mint a fresh
//!    request code, stash a [`oneshot::Sender`] in a process-wide registry
//!    keyed by that code, build the right [`Intent`] from Rust via JNI and
//!    call [`Activity.startActivityForResult`].
//! 2. The host Activity overrides `onActivityResult(requestCode,
//!    resultCode, data)` and forwards every call to
//!    `dev.zed.gpui.NativeBridge.onActivityResult` (the static native
//!    method this module exposes — see [`Java_dev_zed_gpui_NativeBridge_onActivityResult`]).
//! 3. The JNI entry point pulls the URIs out of the [`Intent`], looks up
//!    the matching sender by request code, and resolves the receiver.
//!
//! The single Java glue class lives at
//! `dev.zed.gpui.NativeBridge` (a tiny file each host project must
//! include — see `crates/gpui/examples/android-host/app/src/main/java/dev/zed/gpui/NativeBridge.java`).
//! Choosing a fixed package + class lets us export a stable
//! `Java_dev_zed_gpui_NativeBridge_*` symbol from this crate without
//! requiring per-app `RegisterNatives` glue.
//!
//! ## URI vs path
//!
//! Android pickers return `content://` URIs, not filesystem paths. This
//! module returns those URIs as `PathBuf`s — on Unix `PathBuf` happily
//! holds arbitrary byte sequences, and stuffing the URI string in there
//! lets us satisfy the `Platform::prompt_for_paths` signature without a
//! parallel "URI" type. Callers that need an actual readable file should
//! use [`crate::android::content::copy_to_cache`] (TODO) to materialise
//! the URI's bytes into the app's cache dir.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use anyhow::{Context as _, Result, anyhow};
use futures::channel::oneshot;
use jni::{
    Env, EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JObject, JObjectArray, JValue},
    sys::{jint, jobject},
};

use super::android_app;
use super::jni_glue::{java_string_to_rust, with_activity};

/// Result type shared by all pickers — `Ok(None)` means the user
/// cancelled, `Ok(Some(_))` is a non-empty list of URIs.
type PickResult = Result<Option<Vec<PathBuf>>>;

/// What a pending request resolves: the pickers' list, or the one document the save screen made.
enum Waiting {
    Many(oneshot::Sender<PickResult>),
    One(oneshot::Sender<Result<Option<PathBuf>>>),
}

/// Request codes mint above this floor so they're unlikely to collide
/// with codes the host application is already using for its own
/// `startActivityForResult` calls.
const REQUEST_CODE_BASE: i32 = 0x6770_0000;

static REQUEST_CODE_COUNTER: AtomicI32 = AtomicI32::new(REQUEST_CODE_BASE);

static PENDING: Mutex<Option<HashMap<i32, Waiting>>> = Mutex::new(None);

fn pending() -> std::sync::MutexGuard<'static, Option<HashMap<i32, Waiting>>> {
    let mut guard = PENDING.lock().expect("picker registry poisoned");
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
}

fn register(sender: oneshot::Sender<PickResult>) -> i32 {
    register_waiting(Waiting::Many(sender))
}

fn register_waiting(waiting: Waiting) -> i32 {
    let code = REQUEST_CODE_COUNTER.fetch_add(1, Ordering::SeqCst);
    pending()
        .as_mut()
        .expect("registry initialised")
        .insert(code, waiting);
    code
}

fn complete(code: i32, result: PickResult) {
    let waiting = pending().as_mut().and_then(|map| map.remove(&code));
    match waiting {
        // A dropped receiver means the caller cancelled the future before the picker resolved.
        // Benign; nothing to do.
        Some(Waiting::Many(sender)) => drop(sender.send(result)),
        Some(Waiting::One(sender)) => {
            // The save screen makes one document: the first URI, or none when it was cancelled.
            let one = result.map(|picked| picked.and_then(|v| v.into_iter().next()));
            drop(sender.send(one));
        }
        None => log::warn!("Activity result for unknown request code {code}"),
    }
}

/// Best-effort send of a synchronous error onto a freshly-created
/// picker channel. The only way `send` can fail here is if the caller
/// dropped the receiver before we ran (a race that's effectively
/// impossible from the same task), so we log instead of swallowing.
fn report_launch_error(sender: oneshot::Sender<PickResult>, error: anyhow::Error) {
    let message = format!("{error:#}");
    match sender.send(Err(error)) {
        Ok(()) => {}
        Err(_) => log::warn!("picker launch error dropped: {message}"),
    }
}

/// Launch a Storage Access Framework file picker
/// (`Intent.ACTION_OPEN_DOCUMENT`) configured for the given MIME types.
/// Pass an empty `mime_types` slice to allow any file (`*/*`).
pub fn pick_files(
    multiple: bool,
    mime_types: &[&str],
) -> oneshot::Receiver<PickResult> {
    let (tx, rx) = oneshot::channel();
    let Some(app) = android_app() else {
        report_launch_error(tx, anyhow!("AndroidApp not registered"));
        return rx;
    };
    let code = register(tx);
    if let Err(error) = with_activity(&app, |env, activity| {
        launch_open_document(env, activity, code, multiple, mime_types)
    }) {
        complete(code, Err(error));
    }
    rx
}

/// Launch the system save screen (`Intent.ACTION_CREATE_DOCUMENT`, delu 0182): the person
/// names and places a new document and the answer is its `content://` URI, or `None` when
/// they backed out. `suggested_name` is `EXTRA_TITLE` and its extension picks the MIME type.
/// The URI holds a write grant for this task only (no persistable flag): a saved file is one
/// write, not a folder the app keeps. The provider never replaces an existing document: it adds
/// `(1)` to the name.
///
/// <https://developer.android.com/training/data-storage/shared/documents-files#create>
pub fn create_document(suggested_name: &str) -> oneshot::Receiver<Result<Option<PathBuf>>> {
    let (tx, rx) = oneshot::channel();
    let Some(app) = android_app() else {
        drop(tx.send(Err(anyhow!("AndroidApp not registered"))));
        return rx;
    };
    let code = register_waiting(Waiting::One(tx));
    let mime = super::platform_values::mime_for(suggested_name);
    if let Err(error) = with_activity(&app, |env, activity| {
        launch_create_document(env, activity, code, suggested_name, mime)
    }) {
        log::warn!("save screen launch failed: {error:#}");
        complete(code, Err(error));
    }
    rx
}

/// Launch a Storage Access Framework directory picker
/// (`Intent.ACTION_OPEN_DOCUMENT_TREE`). Returns at most one URI.
pub fn pick_directory() -> oneshot::Receiver<PickResult> {
    let (tx, rx) = oneshot::channel();
    let Some(app) = android_app() else {
        report_launch_error(tx, anyhow!("AndroidApp not registered"));
        return rx;
    };
    let code = register(tx);
    if let Err(error) =
        with_activity(&app, |env, activity| launch_open_document_tree(env, activity, code))
    {
        // The app reads a picker error as "no folder picked", so without
        // this line a launch failure is invisible (delu).
        log::warn!("directory picker launch failed: {error:#}");
        complete(code, Err(error));
    }
    rx
}

/// Launch the system PhotoPicker via `MediaStore.ACTION_PICK_IMAGES`
/// (Android 13+) or the
/// [`PickVisualMedia`](https://developer.android.com/reference/androidx/activity/result/contract/ActivityResultContracts.PickVisualMedia)
/// equivalent shape. On older platforms Android implicitly falls back to a
/// document picker filtered to images.
pub fn pick_images(multiple: bool) -> oneshot::Receiver<PickResult> {
    let (tx, rx) = oneshot::channel();
    let Some(app) = android_app() else {
        report_launch_error(tx, anyhow!("AndroidApp not registered"));
        return rx;
    };
    let code = register(tx);
    if let Err(error) =
        with_activity(&app, |env, activity| launch_pick_images(env, activity, code, multiple))
    {
        complete(code, Err(error));
    }
    rx
}

fn launch_open_document<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    request_code: i32,
    multiple: bool,
    mime_types: &[&str],
) -> Result<()> {
    let intent = build_intent(env, "android.intent.action.OPEN_DOCUMENT")?;
    add_category(env, &intent, "android.intent.category.OPENABLE")?;
    // Per the SDK docs, EXTRA_MIME_TYPES is honoured only when the
    // primary type is set to `*/*` — so set it as the wildcard up front
    // and put the real list (if any) into the array extra.
    set_intent_type(env, &intent, "*/*")?;
    if !mime_types.is_empty() {
        put_extra_string_array(
            env,
            &intent,
            "android.intent.extra.MIME_TYPES",
            mime_types,
        )?;
    }
    if multiple {
        put_extra_bool(env, &intent, "android.intent.extra.ALLOW_MULTIPLE", true)?;
    }
    start_activity_for_result(env, activity, &intent, request_code)
}

fn launch_create_document<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    request_code: i32,
    suggested_name: &str,
    mime: &str,
) -> Result<()> {
    let intent = build_intent(env, "android.intent.action.CREATE_DOCUMENT")?;
    add_category(env, &intent, "android.intent.category.OPENABLE")?;
    set_intent_type(env, &intent, mime)?;
    put_extra_string(env, &intent, "android.intent.extra.TITLE", suggested_name)?;
    start_activity_for_result(env, activity, &intent, request_code)
}

fn launch_open_document_tree<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    request_code: i32,
) -> Result<()> {
    let intent = build_intent(env, "android.intent.action.OPEN_DOCUMENT_TREE")?;
    // Read, write, persistable and prefix: the picked folder stays ours across restarts, so the
    // app can rescan it whenever it opens (the shared-folder vault mode, BRIEF section 4).
    env.call_method(
        &intent,
        jni_str!("addFlags"),
        jni_sig!((flags: jint) -> "android.content.Intent"),
        &[JValue::Int(0x1 | 0x2 | 0x40 | 0x80)],
    )
    .context("Intent.addFlags")?;
    // delu: start at the primary volume (picker_initial.rs), the intent
    // StorageVolume.createOpenDocumentTreeIntent builds. Without an
    // initial URI the picker falls back to the device root, which on
    // Android 16 lists no folders and refuses the root itself, so no
    // folder can be picked.
    put_extra_uri(
        env,
        &intent,
        super::picker_initial::EXTRA_INITIAL_URI,
        super::picker_initial::tree_picker_initial_uri(),
    )?;
    put_extra_bool(
        env,
        &intent,
        super::picker_initial::EXTRA_SHOW_ADVANCED,
        true,
    )?;
    start_activity_for_result(env, activity, &intent, request_code)
}

fn launch_pick_images<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    request_code: i32,
    multiple: bool,
) -> Result<()> {
    // `MediaStore.ACTION_PICK_IMAGES` was added in Android 13; on older
    // platforms the resolved Activity is the system picker shim that
    // routes back through the document UI. The action string is the one
    // public constant the framework recognises in all places, so passing
    // it as a literal works without an SDK-version check.
    let intent = build_intent(env, "android.provider.action.PICK_IMAGES")?;
    set_intent_type(env, &intent, "image/*")?;
    if multiple {
        // `MediaStore.EXTRA_PICK_IMAGES_MAX` caps the count; passing the
        // platform max (`MediaStore.getPickImagesMaxLimit()`) is what
        // `PickVisualMedia.PickMultipleVisualMedia()` does. We bake in
        // the conservative documented maximum (100) instead of an
        // additional JNI roundtrip.
        put_extra_int(env, &intent, "android.provider.extra.PICK_IMAGES_MAX", 100)?;
    }
    start_activity_for_result(env, activity, &intent, request_code)
}

fn build_intent<'local>(env: &mut Env<'local>, action: &str) -> Result<JObject<'local>> {
    let action_jstr = env.new_string(action).context("alloc Intent action")?;
    let intent_class = env
        .find_class(jni_str!("android/content/Intent"))
        .context("FindClass android.content.Intent")?;
    env.new_object(
        &intent_class,
        jni_sig!((action: "java.lang.String") -> void),
        &[JValue::Object(&action_jstr)],
    )
    .context("new Intent(action)")
}

fn add_category<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    category: &str,
) -> Result<()> {
    let cat_jstr = env.new_string(category).context("alloc Intent category")?;
    env.call_method(
        intent,
        jni_str!("addCategory"),
        jni_sig!((category: "java.lang.String") -> "android.content.Intent"),
        &[JValue::Object(&cat_jstr)],
    )
    .context("Intent.addCategory")?;
    Ok(())
}

fn set_intent_type<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    mime_type: &str,
) -> Result<()> {
    let type_jstr = env.new_string(mime_type).context("alloc Intent type")?;
    env.call_method(
        intent,
        jni_str!("setType"),
        jni_sig!((mime: "java.lang.String") -> "android.content.Intent"),
        &[JValue::Object(&type_jstr)],
    )
    .context("Intent.setType")?;
    Ok(())
}

fn put_extra_bool<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    name: &str,
    value: bool,
) -> Result<()> {
    let name_jstr = env.new_string(name).context("alloc extra name")?;
    env.call_method(
        intent,
        jni_str!("putExtra"),
        jni_sig!((name: "java.lang.String", value: bool) -> "android.content.Intent"),
        &[JValue::Object(&name_jstr), JValue::Bool(value)],
    )
    .context("Intent.putExtra(boolean)")?;
    Ok(())
}

fn put_extra_string<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    name: &str,
    value: &str,
) -> Result<()> {
    let name_jstr = env.new_string(name).context("alloc extra name")?;
    let value_jstr = env.new_string(value).context("alloc extra value")?;
    env.call_method(
        intent,
        jni_str!("putExtra"),
        jni_sig!(
            (name: "java.lang.String", value: "java.lang.String") -> "android.content.Intent"
        ),
        &[JValue::Object(&name_jstr), JValue::Object(&value_jstr)],
    )
    .context("Intent.putExtra(String, String)")?;
    Ok(())
}

fn put_extra_int<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    name: &str,
    value: i32,
) -> Result<()> {
    let name_jstr = env.new_string(name).context("alloc extra name")?;
    env.call_method(
        intent,
        jni_str!("putExtra"),
        jni_sig!((name: "java.lang.String", value: jint) -> "android.content.Intent"),
        &[JValue::Object(&name_jstr), JValue::Int(value)],
    )
    .context("Intent.putExtra(int)")?;
    Ok(())
}

/// `intent.putExtra(name, Uri.parse(value))` for extras like
/// `DocumentsContract.EXTRA_INITIAL_URI`, which DocumentsUI reads back as a
/// `Uri` parcelable. There is no `(String, Uri)` overload on Intent: the
/// call goes through `(String, Parcelable)`, and the bundle still holds the
/// `Uri` itself.
fn put_extra_uri<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    name: &str,
    value: &str,
) -> Result<()> {
    let name_jstr = env.new_string(name).context("alloc extra name")?;
    let value_jstr = env.new_string(value).context("alloc extra value")?;
    let uri_class = env
        .find_class(jni_str!("android/net/Uri"))
        .context("FindClass android.net.Uri")?;
    let uri = env
        .call_static_method(
            &uri_class,
            jni_str!("parse"),
            jni_sig!((s: "java.lang.String") -> "android.net.Uri"),
            &[JValue::Object(&value_jstr)],
        )
        .context("Uri.parse")?
        .l()
        .context("Uri.parse returned non-object")?;
    env.call_method(
        intent,
        jni_str!("putExtra"),
        jni_sig!(
            (name: "java.lang.String", value: "android.os.Parcelable")
                -> "android.content.Intent"
        ),
        &[JValue::Object(&name_jstr), JValue::Object(&uri)],
    )
    .context("Intent.putExtra(Uri)")?;
    Ok(())
}

fn put_extra_string_array<'local>(
    env: &mut Env<'local>,
    intent: &JObject<'local>,
    name: &str,
    values: &[&str],
) -> Result<()> {
    let name_jstr = env.new_string(name).context("alloc extra name")?;
    let array = string_array(env, values)?;
    // Picks the `(String, String[])` overload via the explicit
    // `[Ljava/lang/String;` parameter type — without it JNI tries to
    // resolve to `(String, Serializable)` and `EXTRA_MIME_TYPES` reads
    // back as `null`.
    env.call_method(
        intent,
        jni_str!("putExtra"),
        jni_sig!(
            (name: "java.lang.String", values: ["java.lang.String"])
                -> "android.content.Intent"
        ),
        &[JValue::Object(&name_jstr), JValue::Object(&array)],
    )
    .context("Intent.putExtra(String, String[])")?;
    Ok(())
}

fn string_array<'local>(
    env: &mut Env<'local>,
    items: &[&str],
) -> Result<JObjectArray<'local>> {
    let initial = env.new_string("").context("alloc empty initial string")?;
    let array = env
        .new_object_array(items.len() as jint, jni_str!("java/lang/String"), &initial)
        .context("alloc String[]")?;
    for (i, item) in items.iter().enumerate() {
        let jstr = env.new_string(item).context("alloc array element")?;
        array
            .set_element(env, i, &jstr)
            .context("String[i] = …")?;
    }
    Ok(array)
}

fn start_activity_for_result<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    intent: &JObject<'local>,
    request_code: i32,
) -> Result<()> {
    env.call_method(
        activity,
        jni_str!("startActivityForResult"),
        jni_sig!((intent: "android.content.Intent", code: jint) -> void),
        &[JValue::Object(intent), JValue::Int(request_code)],
    )
    .context("Activity.startActivityForResult")?;
    Ok(())
}

/// Decode an `Intent` returned via `onActivityResult` into the list of
/// URIs the user picked. Handles three cases:
///
/// - Single-pick: the URI is in `intent.getData()`.
/// - Multi-pick: each URI is an `intent.getClipData().getItemAt(i).getUri()`.
/// - Cancelled / null intent: returns `Ok(None)`.
fn collect_uris<'local>(env: &mut Env<'local>, intent: &JObject<'local>) -> Result<Vec<String>> {
    let mut uris = Vec::new();

    // ClipData first — when the picker returned multiple items it sets
    // ClipData and `getData()` is null. (The system picker emits both
    // for backwards compat sometimes; if so, prefer ClipData.)
    let clip_data = env
        .call_method(
            intent,
            jni_str!("getClipData"),
            jni_sig!(() -> "android.content.ClipData"),
            &[],
        )
        .context("Intent.getClipData")?
        .l()
        .context("getClipData returned non-object")?;
    if !clip_data.is_null() {
        let count = env
            .call_method(&clip_data, jni_str!("getItemCount"), jni_sig!(() -> jint), &[])
            .context("ClipData.getItemCount")?
            .i()
            .context("getItemCount returned non-int")?;
        for i in 0..count {
            let item = env
                .call_method(
                    &clip_data,
                    jni_str!("getItemAt"),
                    jni_sig!((index: jint) -> "android.content.ClipData$Item"),
                    &[JValue::Int(i)],
                )
                .context("ClipData.getItemAt")?
                .l()
                .context("getItemAt returned non-object")?;
            let uri = env
                .call_method(&item, jni_str!("getUri"), jni_sig!(() -> "android.net.Uri"), &[])
                .context("ClipData.Item.getUri")?
                .l()
                .context("getUri returned non-object")?;
            if !uri.is_null() {
                uris.push(uri_to_string(env, uri)?);
            }
        }
        if !uris.is_empty() {
            return Ok(uris);
        }
    }

    let data = env
        .call_method(intent, jni_str!("getData"), jni_sig!(() -> "android.net.Uri"), &[])
        .context("Intent.getData")?
        .l()
        .context("getData returned non-object")?;
    if !data.is_null() {
        uris.push(uri_to_string(env, data)?);
    }

    Ok(uris)
}

fn uri_to_string<'local>(env: &mut Env<'local>, uri: JObject<'local>) -> Result<String> {
    let s = env
        .call_method(&uri, jni_str!("toString"), jni_sig!(() -> "java.lang.String"), &[])
        .context("Uri.toString")?
        .l()
        .context("toString returned non-object")?;
    java_string_to_rust(env, s)
}

fn handle_result<'local>(
    env: &mut Env<'local>,
    request_code: i32,
    result_code: i32,
    data: &JObject<'local>,
) {
    // Activity.RESULT_OK = -1; RESULT_CANCELED = 0.
    const RESULT_OK: i32 = -1;
    if result_code != RESULT_OK || data.is_null() {
        complete(request_code, Ok(None));
        return;
    }
    match collect_uris(env, data) {
        Ok(uris) if uris.is_empty() => complete(request_code, Ok(None)),
        Ok(uris) => {
            let paths = uris.into_iter().map(PathBuf::from).collect();
            complete(request_code, Ok(Some(paths)));
        }
        Err(error) => complete(request_code, Err(error)),
    }
}

/// JNI entry point invoked by the host Activity's `onActivityResult`
/// override.
///
/// The fixed `Java_dev_zed_gpui_NativeBridge_*` symbol name lets us bind
/// without per-app `RegisterNatives` glue — every host project just needs
/// to ship the matching `dev/zed/gpui/NativeBridge.java` shim.
///
/// # Safety
///
/// This function is only ever called by the JVM through the matching
/// `native` declaration in `dev.zed.gpui.NativeBridge`. The JVM is
/// responsible for passing a valid `JNIEnv` and a `data` `jobject` that
/// is either null or a local reference owned by the calling Java frame.
/// `EnvUnowned::with_env` re-acquires the frame's lifetime and
/// `JObject::from_raw` (used inside the closure) wraps the raw `jobject`
/// without taking ownership.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onActivityResult<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    request_code: jint,
    result_code: jint,
    data: jobject,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        // Wrap the raw Intent jobject in a transient JObject so we can use
        // jni-rs's safe call machinery. The local ref's lifetime is tied
        // to this native frame, so we don't need to delete it.
        // SAFETY: `data` is a local reference owned by the caller's JNI
        // frame; android-activity's JVM guarantees the frame outlives our
        // `with_env` closure.
        let intent = unsafe { JObject::from_raw(env, data) };
        handle_result(env, request_code as i32, result_code as i32, &intent);
        Ok(())
    });
    outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
