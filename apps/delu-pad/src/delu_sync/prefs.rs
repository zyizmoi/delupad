//! What the sync section of Settings saves: its own file (`delu-sync.json`) in the settings
//! folder, apart from the main preferences. The access token is not here: it lives in the
//! system keychain (see `secrets.rs`).

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use super::dsync::DeluStop;
use super::model::CardLine;

static PREFS: RwLock<Option<SyncPrefs>> = RwLock::new(None);

#[cfg(test)]
thread_local! {
    /// Per-test-thread override of `meaning_search` (the slice D live tests flip it
    /// without racing the process-global saved preference).
    static TEST_MEANING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    static TEST_STARTED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

// What a press saved on this thread. The saved file is one for the whole test process, and
// the switch decides which links exist, so a press must not reach the tests running beside it.
#[cfg(test)]
thread_local! {
    static TEST_SAVED_MEANING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

// Who is owed the files, per test thread: a yes in one test must not start a download in the
// tests running beside it.
#[cfg(test)]
thread_local! {
    static TEST_OWED: std::cell::Cell<Owed> = const { std::cell::Cell::new(Owed::No) };
}

/// Sets who is owed the files on one test thread.
#[cfg(test)]
pub(crate) fn set_owed_for_test(owed: Owed) {
    TEST_OWED.with(|c| c.set(owed));
}

/// Overrides "the similar-notes files were asked for" for one test thread. None restores.
#[cfg(test)]
pub(crate) fn set_started_for_test(value: Option<bool>) {
    TEST_STARTED.with(|c| c.set(value));
}

/// Overrides the saved meaning-search switch for one test thread. None restores.
#[cfg(test)]
pub(crate) fn set_meaning_for_test(value: Option<bool>) {
    TEST_MEANING.with(|c| c.set(value));
}
/// Who asked for the similar-notes files that are not here yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Owed {
    /// Nobody: nothing is fetched by itself.
    #[default]
    No,
    /// The consent sheet's yes, which named the size: waits for Wi-Fi.
    ByYes,
    /// A press on Turn on or the row: fetches on any connection.
    ByPress,
}

/// The sync and earlier-note-search settings. Git sync is off until turned
/// on; earlier-note search defaults on for new saves (Option A: the wish
/// defaults on, the download waits for an explicit tap — see `embed_armed`).
/// Saved files keep whatever they saved, including an explicit off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SyncPrefs {
    /// Built-in git sync of one library folder.
    pub(crate) enabled: bool,
    /// The library folder that is synced (absolute path), set when the switch is turned on.
    pub(crate) root: String,
    /// The remote address (an HTTPS or SSH address).
    pub(crate) remote: String,
    /// The user name sent with the access token; empty means `git`.
    pub(crate) user: String,
    /// This device's name, for conflict copies; empty means a default from the system.
    pub(crate) device: String,
    /// When the last sync worked, Unix seconds (0: never).
    pub(crate) last_sync_secs: u64,
    /// Earlier-note search by meaning (a local embedding model, downloaded on first use).
    pub(crate) meaning_search: bool,
    /// A press once asked for the similar-notes files, or they were found on this device.
    /// Without it a switch that is on but has no files shows off: it was never fetched.
    pub(crate) similar_started: bool,
    /// Who is still owed the similar-notes files, so a restart does not forget a download
    /// that waits for Wi-Fi or a connection.
    pub(crate) similar_owed: Owed,
    /// Delu Sync (encrypted sync) of one library folder; see `dsync` in this module.
    pub(crate) delu_enabled: bool,
    /// The library folder Delu Sync is on for (absolute path), set when it is turned on.
    pub(crate) delu_root: String,
    /// The Delu Sync vault id (Crockford text); empty until created, joined or recovered.
    pub(crate) delu_vault_id: String,
    /// The origin this vault was created, joined or recovered on. While a
    /// vault id is bound, every round signs for this origin only — editing
    /// the server field can never silently repoint a live vault (M3).
    pub(crate) delu_vault_origin: String,
    /// The person's own Delu Sync server, typed in the server row; empty means no server is set up.
    pub(crate) delu_server_own: String,
    /// Delu Sync paused for this library because git sync is also on (mockup section 8).
    pub(crate) delu_paused: bool,
    /// The person chose "Keep both on" at the git-on warning (mockup section 8).
    pub(crate) delu_keep_both: bool,
    /// The person chose "Keep both on" at the other-sync-tool warning.
    pub(crate) delu_keep_external: bool,
    /// When the last Delu Sync round worked, Unix seconds (0: never).
    pub(crate) delu_last_sync_secs: u64,
    /// The vault on the server is soft-deleting (7-day grace; mockup section 4b).
    pub(crate) delu_deleting: bool,
    /// When that delete purges the copy, Unix milliseconds (0: not known).
    pub(crate) delu_delete_at: i64,
    /// That delete was asked for with the recovery key: only the key cancels it.
    pub(crate) delu_delete_by_key: bool,
    /// "Start over" with the recovery key has not deleted the old synced copy yet: its id
    /// (empty: nothing waits). Kept so that a quit halfway is said at the next start.
    pub(crate) delu_old_copy: String,
    /// The bound library was recovered only up to a record that does not open.
    pub(crate) delu_newer_missing: bool,
    /// A join (1) or recovery (2) bound the vault and the person has not yet said yes to its
    /// first sync (0: nothing waits). Kept so "Not now" asks again, after a restart too.
    pub(crate) delu_consent_pending: u8,
    /// "Start over" has not finished: the id of the new synced copy. Set before the old one is
    /// asked to go, so a quit at any step leaves a way on (empty: nothing waits). No round runs
    /// while it is set.
    pub(crate) delu_starting_over: String,
    /// Why Delu Sync waits for the person, until a round works again or they
    /// turn it on or off themselves (`None`: it waits for nothing).
    pub(crate) delu_stop: Option<DeluStop>,
    /// What the sync card says until the person closes the line (`None`: nothing).
    pub(crate) delu_line: Option<CardLine>,
    /// Sync set up half-way: a server is there and sync is not on yet (`None`: not begun).
    /// It holds no secret: the recovery key is in the keychain, under `vault`.
    pub(crate) delu_half: Option<HalfWay>,
    /// A copy whose kept key is to be deleted and has not been yet (empty: none). The
    /// keychain can refuse, and nothing else would find the key again.
    pub(crate) delu_key_owed: String,
    /// The server Delupad made at Cloudflare, for later changes to it (`None`: none known).
    pub(crate) delu_made: Option<Made>,
    /// The servers ([`server_name`]) whose setup password was saved, so that saying so
    /// reads no key.
    pub(crate) delu_password_servers: Vec<String>,
    /// The build that last read or wrote the sync keys on a Mac (`after_update`).
    pub(crate) delu_key_build: String,
}

/// A server Delupad made: what names it in the person's account. No secret is here, and the
/// ids reach no log.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Made {
    /// The server's address: the record holds for this server only.
    pub(crate) address: String,
    /// The account's name, as the person knows it.
    pub(crate) account: String,
    /// Cloudflare's ids of the account and of the Worker.
    pub(crate) account_id: String,
    pub(crate) worker_id: String,
    /// The Worker's name.
    pub(crate) worker: String,
    /// The server was there already, and this device took it over: others may sync with it.
    pub(crate) adopted: bool,
    /// The folders this device has synced with it. Never sent.
    pub(crate) libraries: Vec<String>,
}

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Made")
            .field("account", &self.account)
            .field("worker", &self.worker)
            .field("adopted", &self.adopted)
            .finish_non_exhaustive()
    }
}

/// Where a set-up stopped, and the one place that says which server, which library and which
/// key it is for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HalfWay {
    /// The server's address.
    pub(crate) server: String,
    /// Delupad made the server, at Cloudflare.
    pub(crate) cloudflare: bool,
    /// The folder that will sync.
    pub(crate) library: String,
    /// The library ID of the prepared copy whose recovery key was shown (empty: none yet).
    pub(crate) vault: String,
    /// How the person said they kept that key, as the sheet words it (empty: not yet).
    pub(crate) kept: String,
}

impl Default for SyncPrefs {
    fn default() -> Self {
        Self {
            meaning_search: true,
            ..Self::zero()
        }
    }
}

impl SyncPrefs {
    fn zero() -> Self {
        Self {
            enabled: false,
            root: String::new(),
            remote: String::new(),
            user: String::new(),
            device: String::new(),
            last_sync_secs: 0,
            meaning_search: false,
            similar_started: false,
            similar_owed: Owed::No,
            delu_enabled: false,
            delu_root: String::new(),
            delu_vault_id: String::new(),
            delu_vault_origin: String::new(),
            delu_server_own: String::new(),
            delu_paused: false,
            delu_keep_both: false,
            delu_keep_external: false,
            delu_last_sync_secs: 0,
            delu_deleting: false,
            delu_delete_at: 0,
            delu_delete_by_key: false,
            delu_old_copy: String::new(),
            delu_newer_missing: false,
            delu_consent_pending: 0,
            delu_starting_over: String::new(),
            delu_stop: None,
            delu_line: None,
            delu_half: None,
            delu_key_owed: String::new(),
            delu_made: None,
            delu_password_servers: Vec::new(),
            delu_key_build: String::new(),
        }
    }
}

impl SyncPrefs {
    /// These settings with every typed text that holds a recovery key left
    /// empty.
    fn without_keys(&self) -> Self {
        let mut clean = self.clone();
        for typed in [
            &mut clean.remote,
            &mut clean.user,
            &mut clean.device,
            &mut clean.delu_server_own,
            &mut clean.delu_vault_origin,
        ] {
            if super::recovery_page::holds_a_key(typed) {
                typed.clear();
            }
        }
        clean
    }

    /// The device name sync carries: in the device list and on conflict copies. It leaves
    /// the device sealed.
    pub(crate) fn device_name(&self) -> String {
        named(&self.device, model().as_deref())
    }

    /// The name git sync writes into each commit, where the git host reads it: a typed name,
    /// else the kind of device. Never the model.
    pub(crate) fn git_device(&self) -> String {
        in_the_clear(&self.device, model().as_deref())
    }

    /// The user name sent with the token.
    pub(crate) fn user_name(&self) -> &str {
        let u = self.user.trim();
        if u.is_empty() { "git" } else { u }
    }
    /// The Delu Sync server origin in use. A bound vault always signs for the
    /// origin it was enrolled on (`delu_vault_origin`), never for whatever the
    /// server field currently says (M3); before enrolment, the server the person
    /// typed. Delu has no server of its own, so with neither this is empty: Delu
    /// Sync is not set up (see `delu_has_server`).
    pub(crate) fn delu_server_origin(&self) -> String {
        let bound = self.delu_vault_origin.trim().trim_end_matches('/');
        if !bound.is_empty() {
            return bound.to_owned();
        }
        self.delu_server_own.trim().trim_end_matches('/').to_owned()
    }

    /// The record of the server in use, when it is one Delupad made.
    pub(crate) fn made(&self) -> Option<&Made> {
        self.made_at(&self.delu_server_origin())
    }

    /// The record of the server at `address`, when Delupad made it.
    pub(crate) fn made_at(&self, address: &str) -> Option<&Made> {
        let address = address.trim().trim_end_matches('/');
        self.delu_made
            .as_ref()
            .filter(|made| made.address.trim_end_matches('/') == address)
    }

    /// Keeps, on the record of a server Delupad made, that the bound folder syncs with it.
    pub(crate) fn note_library_of_the_server(&mut self) {
        let origin = self.delu_server_origin();
        let root = self.delu_root.clone();
        if let Some(made) = self.delu_made.as_mut()
            && made.address.trim_end_matches('/') == origin
            && !made.libraries.contains(&root)
        {
            made.libraries.push(root);
        }
    }

    /// Whether this device saved the setup password of the server in use.
    pub(crate) fn password_stored(&self) -> bool {
        server_name(&self.delu_server_origin())
            .is_some_and(|server| self.delu_password_servers.contains(&server))
    }

    /// Notes that the setup password of `server` was saved, or is gone.
    pub(crate) fn note_password(&mut self, server: &str, stored: bool) {
        self.delu_password_servers.retain(|s| s != server);
        if stored {
            self.delu_password_servers.push(server.to_owned());
        }
    }

    /// Whether a server is set up: a bound vault's, or one the person typed.
    pub(crate) fn delu_has_server(&self) -> bool {
        !self.delu_server_origin().is_empty()
    }

    /// The host of the Delu Sync server in use, for copy; empty when none is set up.
    pub(crate) fn delu_host(&self) -> String {
        server_name(&self.delu_server_origin()).unwrap_or_default()
    }
}

/// What a server is called: the host and port of its address, without user info.
/// The one rule for the words on screen and for what its creation secret is
/// saved under, so two servers on one machine never share one.
pub(crate) fn server_name(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let name = authority.rsplit('@').next()?;
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// A device name when the person has not given one: the hardware model ("MacBook Air",
/// "Pixel 7"), else a plain word for the kind of device. Never the computer's own name, which
/// may hold its owner's.
pub(crate) fn default_device() -> String {
    named("", model().as_deref())
}

/// `typed`, else `model`, else the kind of device.
fn named(typed: &str, model: Option<&str>) -> String {
    match typed.trim() {
        "" => model.map_or_else(kind_of_device, str::to_owned),
        typed => typed.to_owned(),
    }
}

/// [`named`] for where others read it unencrypted. The model is left out also where it
/// stands as typed: the join sheet puts it in the box.
fn in_the_clear(typed: &str, model: Option<&str>) -> String {
    match typed.trim() {
        typed if typed.is_empty() || Some(typed) == model => kind_of_device(),
        typed => typed.to_owned(),
    }
}

/// This device's model as the system says it, read once. Tests have none, so that they do
/// not depend on the computer they run on.
fn model() -> Option<String> {
    static MODEL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if cfg!(test) {
        return None;
    }
    MODEL.get_or_init(read_model).clone()
}

/// `product-name` of the device tree, which Apple silicon has: "MacBook Air (13-inch, M4,
/// 2025)". An Intel Mac has none.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "IOKit, which no crate in the build has a safe binding for"
)]
fn read_model() -> Option<String> {
    use core_foundation::base::{CFAllocatorRef, CFType, CFTypeRef, TCFType as _};
    use core_foundation::data::CFData;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IORegistryEntryFromPath(port: u32, path: *const std::ffi::c_char) -> u32;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: CFStringRef,
            allocator: CFAllocatorRef,
            options: u32,
        ) -> CFTypeRef;
        fn IOObjectRelease(object: u32) -> i32;
    }

    let key = CFString::from_static_string("product-name");
    // SAFETY: the path is a C string and port 0 is the default one. The entry is released
    // once, and the property comes back owned (the create rule) or null.
    let value = unsafe {
        let entry = IORegistryEntryFromPath(0, c"IODeviceTree:/product".as_ptr());
        if entry == 0 {
            return None;
        }
        let value =
            IORegistryEntryCreateCFProperty(entry, key.as_concrete_TypeRef(), std::ptr::null(), 0);
        IOObjectRelease(entry);
        if value.is_null() {
            return None;
        }
        CFType::wrap_under_create_rule(value)
    };
    model_from(value.downcast::<CFData>()?.bytes())
}

/// The model's name out of the device tree's bytes: up to the NUL, without the bracket.
#[cfg(any(target_os = "macos", test))]
fn model_from(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes.split(|&b| b == 0).next()?).ok()?;
    let name = text.split('(').next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// `Build.MODEL`.
#[cfg(target_os = "android")]
fn read_model() -> Option<String> {
    use gpui_platform_android::{android_app, java_string_to_rust, with_activity};
    use jni::{jni_sig, jni_str};

    let read = with_activity(&android_app()?, |env, _| {
        let build = env.find_class(jni_str!("android/os/Build"))?;
        let model = env
            .get_static_field(&build, jni_str!("MODEL"), jni_sig!(java.lang.String))?
            .l()?;
        java_string_to_rust(env, model)
    });
    read.ok().filter(|name| !name.trim().is_empty())
}

#[cfg(not(any(target_os = "macos", target_os = "android")))]
fn read_model() -> Option<String> {
    None
}

fn kind_of_device() -> String {
    if cfg!(target_family = "wasm") {
        "Browser"
    } else if cfg!(target_os = "macos") {
        "Mac"
    } else if cfg!(target_os = "windows") {
        "Windows PC"
    } else if cfg!(target_os = "android") {
        "Android"
    } else {
        "Linux PC"
    }
    .to_owned()
}

fn path() -> std::path::PathBuf {
    crate::store::Store::settings_dir().join("delu-sync.json")
}

/// The saved settings (read from disk the first time).
pub(crate) fn get() -> SyncPrefs {
    #[cfg_attr(
        not(test),
        expect(unused_mut, reason = "only the test overrides write it")
    )]
    let mut saved = get_saved();
    #[cfg(test)]
    {
        if let Some(m) = TEST_SAVED_MEANING.with(|c| c.get()) {
            saved.meaning_search = m;
        }
        if let Some(m) = TEST_MEANING.with(|c| c.get()) {
            saved.meaning_search = m;
        }
        if let Some(s) = TEST_STARTED.with(|c| c.get()) {
            saved.similar_started = s;
        }
        saved.similar_owed = TEST_OWED.with(|c| c.get());
    }
    saved
}

fn get_saved() -> SyncPrefs {
    if let Ok(p) = PREFS.read()
        && let Some(p) = p.as_ref()
    {
        return p.clone();
    }
    let loaded = load(&path());
    if let Ok(mut p) = PREFS.write() {
        *p = Some(loaded.clone());
    }
    loaded
}

/// The settings in `file`, or the defaults. One that does not parse is set aside, so the next
/// save does not replace it.
fn load(file: &std::path::Path) -> SyncPrefs {
    crate::settings::read_json_or_set_aside(file).unwrap_or_default()
}

/// The saved stop alone, for the sign that asks on every frame it draws.
pub(crate) fn delu_stop() -> Option<DeluStop> {
    if let Ok(p) = PREFS.read()
        && let Some(p) = p.as_ref()
    {
        return p.delu_stop.clone();
    }
    get_saved().delu_stop
}

/// Drops the settings read into memory, so the next look reads the saved file,
/// as after a restart.
#[cfg(test)]
pub(crate) fn forget_for_test() {
    if let Ok(mut p) = PREFS.write() {
        *p = None;
    }
}

/// Saves `next`. No text that holds a recovery key is kept, whatever box
/// put it there.
pub(crate) fn put(next: &SyncPrefs) -> std::io::Result<()> {
    let next = &next.without_keys();
    #[cfg(test)]
    let next = &{
        TEST_SAVED_MEANING.with(|c| c.set(Some(next.meaning_search)));
        TEST_OWED.with(|c| c.set(next.similar_owed));
        SyncPrefs {
            meaning_search: true,
            similar_owed: Owed::No,
            ..next.clone()
        }
    };
    if let Ok(mut p) = PREFS.write() {
        *p = Some(next.clone());
    }
    let bytes = serde_json::to_vec_pretty(next).map_err(std::io::Error::other)?;
    let path = path();
    if let Some(dir) = path.parent() {
        delu_doc::vfs::create_private_dir_all(dir)?;
    }
    delu_doc::vfs::write_private(&path, bytes)
}

/// Changes the settings with `f` and saves them. One change at a time: the background
/// notes a saved password while the window changes other settings.
pub(crate) fn update(f: impl FnOnce(&mut SyncPrefs)) -> std::io::Result<SyncPrefs> {
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _changing = CHANGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut p = get();
    f(&mut p);
    put(&p)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meaning_search_on_by_default_and_old_files_still_load() {
        let d = SyncPrefs::default();
        assert!(!d.enabled && d.meaning_search);
        let p: SyncPrefs =
            serde_json::from_str(r#"{"enabled":true,"remote":"https://h/x.git","future":1}"#)
                .unwrap();
        assert!(p.enabled && p.root.is_empty());
        assert_eq!(p.user_name(), "git");
    }

    /// A quit must not silence a stop: it is read back from the saved file.
    #[test]
    fn a_stop_survives_the_round_trip() {
        use crate::delu_sync::dsync::DeluFailure;
        for why in [
            DeluFailure::VaultGone,
            DeluFailure::MassDeletePaused(12),
            DeluFailure::Unreachable,
        ] {
            let p = SyncPrefs {
                delu_stop: Some(DeluStop {
                    why,
                    root: "/library".to_owned(),
                }),
                ..SyncPrefs::default()
            };
            let saved = serde_json::to_vec(&p).unwrap();
            assert_eq!(serde_json::from_slice::<SyncPrefs>(&saved).unwrap(), p);
        }
    }

    #[test]
    fn damaged_sync_settings_are_set_aside_not_overwritten() {
        let dir = delu_doc::test_dir::test_dir("delu-sync-prefs-damaged");
        let file = dir.join("delu-sync.json");
        let torn = br#"{"enabled":true,"remote":"https://h/x.git""#;
        std::fs::write(&file, torn).unwrap();
        assert_eq!(load(&file), SyncPrefs::default());
        let aside = dir.join("delu-sync.json.bad");
        assert_eq!(std::fs::read(&aside).unwrap(), torn);
        assert!(!file.exists(), "nothing left to write over");
    }

    proptest::proptest! {
        /// A server is its host and port, however the address is written around them.
        #[test]
        fn a_server_is_named_by_host_and_port(
            scheme in "https?",
            user in proptest::option::of("[a-z]{1,6}"),
            host in "[A-Za-z0-9][A-Za-z0-9.-]{0,20}",
            port in proptest::option::of(1u16..),
            path in "(/[a-z0-9/]{0,8})?",
        ) {
            let user = user.map(|u| format!("{u}@")).unwrap_or_default();
            let port = port.map(|p| format!(":{p}")).unwrap_or_default();
            let url = format!(" {scheme}://{user}{host}{port}{path} ");
            proptest::prop_assert_eq!(
                server_name(&url),
                Some(format!("{host}{port}").to_ascii_lowercase())
            );
        }
    }

    #[test]
    fn names_fall_back() {
        let mut p = SyncPrefs::default();
        let kind = if cfg!(target_os = "macos") {
            "Mac"
        } else if cfg!(target_os = "windows") {
            "Windows PC"
        } else {
            "Linux PC"
        };
        assert_eq!(p.device_name(), kind);
        p.device = "  laptop ".into();
        p.user = "me".into();
        assert_eq!((p.device_name().as_str(), p.user_name()), ("laptop", "me"));
    }

    #[test]
    fn a_device_is_named_after_its_model_and_git_never_learns_it() {
        let tree = b"MacBook Air (13-inch, M4, 2025)\0";
        let model = model_from(tree);
        assert_eq!(model.as_deref(), Some("MacBook Air"));
        assert_eq!(model_from(b"\0"), None);
        let model = model.as_deref();
        let kind = kind_of_device();
        assert_eq!(named("", model), "MacBook Air");
        assert_eq!(named(" Desk ", model), "Desk");
        assert_eq!(named("", None), kind);
        // What git writes into a commit.
        assert_eq!(in_the_clear("", model), kind);
        assert_eq!(
            in_the_clear("MacBook Air", model),
            kind,
            "put there by the app"
        );
        assert_eq!(in_the_clear("Desk", model), "Desk", "typed by the person");
    }

    #[test]
    fn no_typed_text_that_holds_a_recovery_key_is_kept() {
        let key = delu_crypt::RecoveryKey::from_bytes([7; 16]).to_string();
        let page = format!("Recovery key: {key}");
        let typed = SyncPrefs {
            remote: key.clone(),
            user: page.clone(),
            device: page.clone(),
            delu_server_own: key.clone(),
            delu_vault_origin: page,
            ..SyncPrefs::default()
        };
        assert_eq!(typed.without_keys(), SyncPrefs::default());
        let plain = SyncPrefs {
            device: "Studio Mac".into(),
            delu_server_own: "https://sync.example.com".into(),
            ..SyncPrefs::default()
        };
        assert_eq!(plain.without_keys(), plain);
    }
}
