//! Self-update: the opt-in release-feed updater, built but shipped off.
//!
//! `newer()` below is always compiled (the "what's new" card uses it). Everything else in
//! this module sits behind the `updater` cargo feature, which is off in every shipped
//! build until Delupad is signed with an Apple Developer ID and notarised (owner decision,
//! 14 Dec 2026; `cargo xtask guard no-updater` proves the shipped graphs keep it off, so a
//! beta or release binary contains no update check, no Settings row and no Sparkle path).
//! Dev recipes and tests may turn the feature on. The design is
//! `docs/spec/specs/release-feed.md`: a Settings switch that is off by default, one HTTPS
//! host from `cicd/network-allowlist.txt`, an Ed25519 signature check on the feed and on
//! every artifact, at most one automatic check a day from launch events, and the host
//! listed in `docs/architecture/network.md`. The feed URL and the release public key are
//! injected at build time from an untracked local config (see build.rs); no host literal
//! lives in this file.
//!
//! Until the feature ships, testers update by installing the new disk image or rerunning
//! the beta installer, exactly as `docs/beta/tester-guide.md` says.

/// `a` is a later version than `b`, by SemVer 2.0.0 precedence (semver.org §11), via the
/// `semver` crate (already in the tree through `rustc_version`; MIT/Apache-2.0 passes
/// `cargo deny`): numeric core first, then dot-separated pre-release identifiers compared
/// numerically or lexically (numbers below words, a longer list above its own prefix), a
/// release above every pre-release of it, build metadata after `+` ignored. That gives the
/// channel order in docs/spec/VERSIONING.md §7 (`-alpha.N` < `-beta.N` < `-rc.N` < release,
/// `-nightly.YYYYMMDD` between beta and rc of the same core, and a pre-release of the next
/// core above the last stable). Anything that is not strict SemVer (a short core like `0.2`,
/// a leading zero like `0.2.0-beta.01`) is never newer, in either direction. Used by the
/// "what's new" card; nothing here touches the network.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    // `cmp_precedence`, not `Ord`: the crate's `Ord` breaks ties on build metadata, and
    // §11 says build metadata never counts for precedence.
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

/// The shared updater core (feature `updater` only): the signed feed envelope, its checks
/// in order, the daily cadence, artifact verification and the state the Settings row
/// renders. Platform installers sit outside: macOS hands check and install to Sparkle 2
/// (`sparkle` below), Linux stages a verified AppImage, Flatpak stands down, and the web
/// build makes no fetch at all. One switch, one state machine, one feed format on every
/// platform; only the installer is platform-specific, because each platform replaces its
/// app through a different contract (release-feed spec section 5).
#[cfg(feature = "updater")]
#[allow(
    dead_code,
    reason = "the shared feed core runs on non-macOS platforms and in tests; macOS installs through Sparkle and never calls the fetch path"
)]
pub(crate) mod feed {
    use std::collections::BTreeMap;
    use std::fmt;
    use std::sync::Mutex;

    use base64::Engine as _;

    // FEED_MANIFEST_URL and RELEASE_PUBKEY_B64, written by build.rs from the environment
    // release.sh sets out of the untracked `.release-feed-local.sh` config. Empty in a
    // build with no config: the updater then reports itself unavailable, never a host.
    include!(concat!(env!("OUT_DIR"), "/release_config.rs"));

    /// The largest feed envelope accepted, outer or inner (spec section 4.5: absurd
    /// metadata must not wedge clients). The real feed is a few hundred bytes.
    pub(crate) const MAX_MANIFEST_BYTES: usize = 256 * 1024;
    /// At most one automatic check a day (spec section 8), counted from launch events.
    pub(crate) const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
    /// The fixed User-Agent every feed request carries: no version, OS or identifier.
    pub(crate) const USER_AGENT: &str = "DelupadUpdater/1";

    /// One downloadable artifact of a release: where it is, its size, its SHA-256 and its
    /// Ed25519 signature (standard base64), all inside the signed manifest.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Artifact {
        pub url: String,
        pub sha256: String,
        pub signature: String,
        pub size: u64,
    }

    /// A verified release worth offering: the manifest's version, its short notes and
    /// notes link, and the one artifact for this platform and architecture.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Manifest {
        pub version: String,
        pub notes: String,
        pub notes_url: String,
        pub artifact: Artifact,
    }

    /// Why a feed or an artifact was refused. Every variant fails closed: the running
    /// version stays, and the Settings row says which sentence below applies.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum FeedError {
        /// The envelope or the payload is past [`MAX_MANIFEST_BYTES`].
        Oversized,
        /// Not the `{payload, signature}` envelope, or base64 that does not decode.
        BadEnvelope,
        /// No feed URL or no release public key was compiled in.
        Unconfigured,
        /// The manifest signature does not verify under the pinned release key.
        BadSignature,
        /// The payload parses but a field breaks the rules (channel, version, artifact).
        BadManifest(&'static str),
        /// `expires_unix` is at or past: a stale feed is refused, never offered.
        Expired,
        /// The version is on the manifest's yanked list.
        Withdrawn,
        /// The artifact's size or SHA-256 does not match the signed manifest.
        HashMismatch,
        /// The artifact's Ed25519 signature does not verify.
        BadArtifactSignature,
    }

    impl fmt::Display for FeedError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            use FeedError::*;
            match self {
                Oversized => f.write_str("The update feed is larger than expected"),
                BadEnvelope => f.write_str("The update feed could not be read"),
                Unconfigured => f.write_str("This build has no update feed configured"),
                BadSignature => f.write_str("The update feed did not verify"),
                BadManifest(why) => write!(f, "The update feed is not usable: {why}"),
                Expired => f.write_str("The update feed has expired"),
                Withdrawn => f.write_str("This version was withdrawn"),
                HashMismatch => f.write_str("The downloaded update did not match its signed hash"),
                BadArtifactSignature => f.write_str("The downloaded update did not verify"),
            }
        }
    }

    impl std::error::Error for FeedError {}

    /// What a verified feed says to this build.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Outcome {
        /// Nothing newer than the running build.
        UpToDate,
        /// A newer, verified release is available.
        Available(Manifest),
        /// The newer release is the one the user skipped (automatic checks only).
        Skipped(String),
        /// The running build itself is yanked; the feed points at no newer fix yet.
        WithdrawnRunning(String),
    }

    /// The feed state the Settings row renders. Sparkle owns its own dialogs on macOS;
    /// this state is what the shared row says everywhere, and what a manual check on the
    /// other platforms reports.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum UpdateState {
        Idle,
        Checking,
        UpToDate,
        Available(Manifest),
        ReadyToRestart(String),
        Skipped(String),
        Withdrawn(String),
        Failed(String),
        Unavailable(String),
    }

    static STATE: Mutex<UpdateState> = Mutex::new(UpdateState::Idle);

    /// The current feed state (a poisoned lock reads as Idle: saying nothing beats
    /// panicking in a settings render).
    pub(crate) fn state() -> UpdateState {
        STATE.lock().map(|s| s.clone()).unwrap_or(UpdateState::Idle)
    }

    /// Replaces the feed state.
    pub(crate) fn set_state(next: UpdateState) {
        if let Ok(mut s) = STATE.lock() {
            *s = next;
        }
    }

    /// Whether this build carries a feed URL and a release public key.
    #[must_use]
    pub(crate) fn configured() -> bool {
        !FEED_MANIFEST_URL.is_empty() && !RELEASE_PUBKEY_B64.is_empty()
    }

    /// The signed manifest URL compiled in (empty when unconfigured).
    #[must_use]
    pub(crate) fn manifest_url() -> &'static str {
        FEED_MANIFEST_URL
    }

    /// The host the Settings copy names, taken from the compiled-in URL so the copy can
    /// never drift from the host the code fetches. Empty when there is none.
    #[must_use]
    pub(crate) fn host_label() -> String {
        FEED_MANIFEST_URL
            .strip_prefix("https://")
            .or_else(|| FEED_MANIFEST_URL.strip_prefix("http://"))
            .map(|rest| rest.split('/').next().unwrap_or_default().to_string())
            .unwrap_or_default()
    }

    /// The pinned release public key (standard base64) compiled in; empty when none.
    /// Public by design: it is the trust anchor, never a secret.
    #[must_use]
    pub(crate) fn pubkey_b64() -> &'static str {
        RELEASE_PUBKEY_B64
    }

    fn pubkey_bytes(b64: &str) -> Result<[u8; 32], FeedError> {
        if b64.is_empty() {
            return Err(FeedError::Unconfigured);
        }
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| FeedError::Unconfigured)?;
        raw.as_slice()
            .try_into()
            .map_err(|_| FeedError::Unconfigured)
    }

    /// The manifest payload inside the `{payload, signature}` envelope, once the
    /// signature over the payload bytes verifies under `pubkey`. The signer signs the
    /// exact bytes it ships (scripts/release-feed.sh), so no canonical JSON form has to
    /// agree between the signer and this verifier.
    fn verified_payload(envelope: &[u8], pubkey: &[u8; 32]) -> Result<Vec<u8>, FeedError> {
        if envelope.len() > MAX_MANIFEST_BYTES {
            return Err(FeedError::Oversized);
        }
        let value: serde_json::Value =
            serde_json::from_slice(envelope).map_err(|_| FeedError::BadEnvelope)?;
        let payload_b64 = value
            .get("payload")
            .and_then(serde_json::Value::as_str)
            .ok_or(FeedError::BadEnvelope)?;
        let signature_b64 = value
            .get("signature")
            .and_then(serde_json::Value::as_str)
            .ok_or(FeedError::BadEnvelope)?;
        let payload = base64::engine::general_purpose::STANDARD
            .decode(payload_b64)
            .map_err(|_| FeedError::BadEnvelope)?;
        if payload.len() > MAX_MANIFEST_BYTES {
            return Err(FeedError::Oversized);
        }
        let signature = base64::engine::general_purpose::STANDARD
            .decode(signature_b64)
            .map_err(|_| FeedError::BadEnvelope)?;
        let signature: &[u8; 64] = signature
            .as_slice()
            .try_into()
            .map_err(|_| FeedError::BadEnvelope)?;
        delu_crypt::verify_bytes(pubkey, &payload, signature)
            .map_err(|_| FeedError::BadSignature)?;
        Ok(payload)
    }

    #[derive(serde::Deserialize)]
    struct Inner {
        channel: String,
        version: String,
        expires_unix: u64,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        notes_url: String,
        artifacts: BTreeMap<String, ArtifactJson>,
        #[serde(default)]
        yanked: Vec<String>,
    }

    #[derive(Clone, serde::Deserialize)]
    struct ArtifactJson {
        url: String,
        sha256: String,
        signature: String,
        #[serde(default)]
        size: u64,
    }

    /// Checks one fetched feed envelope for this build, in the spec's order (section
    /// 6.3): signature first, then channel, expiry, yanked, ordering by
    /// [`super::newer`], the user's skipped version (automatic checks only), and finally
    /// that the manifest carries an artifact for `platform_key`. `pubkey_b64` is the
    /// pinned release public key (standard base64); an empty one refuses as
    /// [`FeedError::Unconfigured`]. Nothing here touches the network.
    pub(crate) fn evaluate(
        envelope: &[u8],
        pubkey_b64: &str,
        running: &str,
        now_unix: u64,
        platform_key: Option<&str>,
        skipped: Option<&str>,
        manual: bool,
    ) -> Result<Outcome, FeedError> {
        let pubkey = pubkey_bytes(pubkey_b64)?;
        let payload = verified_payload(envelope, &pubkey)?;
        let inner: Inner = serde_json::from_slice(&payload)
            .map_err(|_| FeedError::BadManifest("not a manifest"))?;
        if inner.channel != "beta" {
            return Err(FeedError::BadManifest("not the beta channel"));
        }
        if now_unix >= inner.expires_unix {
            return Err(FeedError::Expired);
        }
        if semver::Version::parse(&inner.version).is_err() {
            return Err(FeedError::BadManifest("not a version"));
        }
        if inner.yanked.iter().any(|v| v == &inner.version) {
            return Err(FeedError::Withdrawn);
        }
        if !super::newer(&inner.version, running) {
            if inner.yanked.iter().any(|v| v == running) {
                return Ok(Outcome::WithdrawnRunning(running.to_string()));
            }
            return Ok(Outcome::UpToDate);
        }
        if !manual && skipped == Some(inner.version.as_str()) {
            return Ok(Outcome::Skipped(inner.version));
        }
        let key = platform_key.ok_or(FeedError::BadManifest("no platform"))?;
        let artifact = inner
            .artifacts
            .get(key)
            .ok_or(FeedError::BadManifest("no download for this platform"))?;
        Ok(Outcome::Available(Manifest {
            version: inner.version,
            notes: inner.notes,
            notes_url: inner.notes_url,
            artifact: Artifact {
                url: artifact.url.clone(),
                sha256: artifact.sha256.clone(),
                signature: artifact.signature.clone(),
                size: artifact.size,
            },
        }))
    }

    /// Verifies downloaded artifact bytes against the signed manifest entry: size,
    /// then SHA-256 (cheap corruption first), then the Ed25519 signature (trust).
    /// Any failure refuses staging; the caller keeps the running version.
    pub(crate) fn verify_artifact(
        bytes: &[u8],
        artifact: &Artifact,
        pubkey_b64: &str,
    ) -> Result<(), FeedError> {
        if artifact.size > 0 && artifact.size != bytes.len() as u64 {
            return Err(FeedError::HashMismatch);
        }
        if !delu_crypt::content_hash(bytes)
            .to_hex()
            .eq_ignore_ascii_case(&artifact.sha256)
        {
            return Err(FeedError::HashMismatch);
        }
        let pubkey = pubkey_bytes(pubkey_b64)?;
        let signature = base64::engine::general_purpose::STANDARD
            .decode(&artifact.signature)
            .map_err(|_| FeedError::BadArtifactSignature)?;
        let signature: &[u8; 64] = signature
            .as_slice()
            .try_into()
            .map_err(|_| FeedError::BadArtifactSignature)?;
        delu_crypt::verify_bytes(&pubkey, bytes, signature)
            .map_err(|_| FeedError::BadArtifactSignature)
    }

    /// Whether an automatic check is due: the switch is on and at least
    /// [`CHECK_INTERVAL_SECS`] since the last one. A clock behind the stored time is
    /// never due. Manual checks never consult this.
    #[must_use]
    pub(crate) fn check_due(enabled: bool, last_unix: u64, now_unix: u64) -> bool {
        enabled && now_unix.saturating_sub(last_unix) >= CHECK_INTERVAL_SECS
    }

    /// This platform and architecture's manifest key, or `None` where the feed has no
    /// self-applying artifact (the web build; macOS installs through Sparkle's appcast).
    #[must_use]
    pub(crate) fn platform_key() -> Option<&'static str> {
        match (
            cfg!(target_os = "linux"),
            cfg!(target_arch = "x86_64"),
            cfg!(target_arch = "aarch64"),
            cfg!(target_os = "macos"),
        ) {
            (true, true, false, false) => Some("linux-x86_64-appimage"),
            (true, false, true, false) => Some("linux-aarch64-appimage"),
            (false, false, true, true) => Some("macos-arm64"),
            (false, true, false, true) => Some("macos-x86_64"),
            _ => None,
        }
    }

    /// Whether this install is a Flatpak, whose updates come from its OSTree remote and
    /// never from the app (spec section 5.3). The web build has no environment to read.
    #[must_use]
    pub(crate) fn is_flatpak() -> bool {
        #[cfg(target_family = "wasm")]
        {
            false
        }
        #[cfg(not(target_family = "wasm"))]
        {
            std::env::var_os("FLATPAK_ID").is_some()
                || std::path::Path::new("/.flatpak-info").exists()
        }
    }

    /// Fetches the signed manifest from the compiled-in URL with the fixed
    /// [`USER_AGENT`], through the caller's one HTTP port. macOS never calls this: Sparkle
    /// polls the appcast instead, so the two never double-check.
    #[cfg(not(target_os = "macos"))]
    pub(crate) async fn fetch_manifest(
        http: &dyn delu_ports::HttpClient,
    ) -> Result<Vec<u8>, String> {
        use delu_ports::{HttpMethod, HttpRequest};
        if FEED_MANIFEST_URL.is_empty() {
            return Err(FeedError::Unconfigured.to_string());
        }
        let request = HttpRequest::new(HttpMethod::Get, FEED_MANIFEST_URL)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "application/json")
            .timeout_ms(15_000);
        let response = http
            .send(request)
            .await
            .map_err(|e| format!("Could not check for updates ({e})"))?;
        if !response.is_success() {
            return Err(format!(
                "Could not check for updates (feed answered {})",
                response.status
            ));
        }
        if response.body.len() > MAX_MANIFEST_BYTES {
            return Err(FeedError::Oversized.to_string());
        }
        Ok(response.body)
    }

    /// Downloads one artifact from its signed manifest URL. The caller verifies with
    /// [`verify_artifact`] before anything is staged.
    #[cfg(not(target_os = "macos"))]
    pub(crate) async fn fetch_artifact(
        http: &dyn delu_ports::HttpClient,
        url: &str,
    ) -> Result<Vec<u8>, String> {
        use delu_ports::{HttpMethod, HttpRequest};
        let request = HttpRequest::new(HttpMethod::Get, url)
            .header("User-Agent", USER_AGENT)
            .timeout_ms(120_000);
        let response = http
            .send(request)
            .await
            .map_err(|e| format!("The download failed ({e})"))?;
        if !response.is_success() {
            return Err(format!(
                "The download failed (the server answered {})",
                response.status
            ));
        }
        Ok(response.body)
    }
}

/// macOS installs through Sparkle 2 (feature `updater`, macOS only): the one
/// platform-specific installer, kept apart because Sparkle is an Objective-C framework
/// with its own appcast, signature verification, sandbox installer XPC service and
/// update UI, none of which a Rust bundle swap may replace (spec sections 4.1 and 5.1;
/// `vendor/sparkle/README.md`). The shared switch and state machine above drive it; this
/// module only starts the controller, mirrors the switch onto it, and asks it to check.
#[cfg(all(feature = "updater", target_os = "macos"))]
mod sparkle {
    #![allow(
        unsafe_code,
        reason = "Sparkle is an Objective-C framework; GPUI's objc runtime is the bridge (apps/delu-pad/AGENTS.md)"
    )]
    use std::sync::OnceLock;

    use objc::runtime::{Class, NO, Object};
    use objc::{class, msg_send, sel, sel_impl};

    /// The retained standard updater controller, kept for the app's lifetime (`SPUStandardUpdaterController`
    /// is not a singleton; releasing it would stop scheduled checks).
    static CONTROLLER: OnceLock<usize> = OnceLock::new();

    fn retained_controller() -> Option<*mut Object> {
        CONTROLLER
            .get()
            .map(|&p| p as *mut Object)
            .filter(|p| !p.is_null())
    }

    fn updater() -> Option<*mut Object> {
        let controller = retained_controller()?;
        // SAFETY: `controller` is a live, retained SPUStandardUpdaterController created
        // below on this thread; `updater` is its documented getter returning the owned
        // SPUUpdater (retained by the controller, so the pointer stays valid with it).
        let updater: *mut Object = unsafe { msg_send![controller, updater] };
        if updater.is_null() {
            None
        } else {
            Some(updater)
        }
    }

    /// Loads the vendored Sparkle framework if the static linker did not record it.
    /// Our FFI touches no Sparkle symbol at link time (classes are looked up by name
    /// through the objc runtime), so `-framework Sparkle` alone can leave no
    /// LC_LOAD_DYLIB in the binary — verified with `otool -L` on a dev package, whose
    /// classes then never register. `dlopen` registers them: the bundle's own
    /// Frameworks copy first (shipped shape), then the rpath copy (dev binaries).
    fn load_framework() {
        let mut candidates: Vec<String> = Vec::new();
        // SAFETY: NSBundle.mainBundle and -bundlePath are Foundation getters returning
        // an autoreleased NSString; -UTF8String is NUL-terminated per the Foundation
        // docs and is copied out before any other call.
        unsafe {
            let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
            if !bundle.is_null() {
                let path: *mut Object = msg_send![bundle, bundlePath];
                if !path.is_null() {
                    let utf8: *const std::ffi::c_char = msg_send![path, UTF8String];
                    if !utf8.is_null() {
                        let base = std::ffi::CStr::from_ptr(utf8)
                            .to_string_lossy()
                            .into_owned();
                        candidates.push(format!(
                            "{base}/Contents/Frameworks/Sparkle.framework/Sparkle"
                        ));
                    }
                }
            }
        }
        candidates.push("@rpath/Sparkle.framework/Sparkle".to_string());
        for candidate in candidates {
            let Ok(cstring) = std::ffi::CString::new(candidate) else {
                continue;
            };
            // SAFETY: `cstring` is NUL-terminated; RTLD_NOW loads the framework (and
            // registers its ObjC classes) or returns null when it is not at this path.
            // The handle is deliberately never closed: the classes must stay registered.
            let loaded =
                unsafe { libc::dlopen(cstring.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
            if !loaded.is_null() {
                return;
            }
        }
    }

    /// Creates the controller (updater not auto-started, no delegate: the standard user
    /// driver owns the offer, download, install and restart prompts) and starts it.
    /// Idempotent; calling again only re-starts an already-started updater, which Sparkle
    /// ignores. Must be called on the main thread, as Sparkle requires.
    pub(crate) fn start() {
        // Sparkle dials by itself, past every transport of ours: a test never starts it.
        if cfg!(test) || retained_controller().is_some() {
            return;
        }
        load_framework();
        let Some(cls) = Class::get("SPUStandardUpdaterController") else {
            return;
        };
        // (No superclass pin needed: the controller class registers its own hierarchy.)
        // SAFETY: alloc/initWithStartingUpdater:updaterDelegate:userDriverDelegate: is
        // SPUStandardUpdaterController's documented initializer (Sparkle's programmatic
        // setup guide); nil delegates select the standard user driver. The returned
        // object is retained (+1) and stored for the app's lifetime, never released.
        let controller: *mut Object = unsafe {
            let alloc: *mut Object = msg_send![cls, alloc];
            if alloc.is_null() {
                return;
            }
            msg_send![alloc, initWithStartingUpdater:NO updaterDelegate:std::ptr::null_mut::<Object>() userDriverDelegate:std::ptr::null_mut::<Object>()]
        };
        if controller.is_null() {
            return;
        }
        let _ = CONTROLLER.set(controller as usize);
        // SAFETY: `controller` is the live controller above; startUpdater is its
        // documented start message, valid once after initialization.
        unsafe {
            let _: () = msg_send![controller, startUpdater];
        }
    }

    /// Mirrors the Settings switch onto Sparkle. Sparkle's own scheduled timer stays off
    /// (`setAutomaticallyChecksForUpdates:NO`): the shared cadence — at most one check a
    /// day, from launch events, recorded in our preferences — is the only scheduler, so
    /// an always-open writing app never gains a timer at rest (spec section 8).
    /// `checkForUpdatesInBackground` is then called only right after start or right
    /// after the user turns the switch on, the two moments Sparkle's API guide allows.
    pub(crate) fn set_automatic(enabled: bool) {
        start();
        let Some(updater) = updater() else { return };
        // SAFETY: `updater` is the controller's live SPUUpdater; both setters are its
        // documented properties (Sparkle customization guide). NO/YES are objc BOOLs.
        unsafe {
            let _: () = msg_send![updater, setUpdateCheckInterval: 86400.0f64];
            let _: () = msg_send![updater, setAutomaticallyChecksForUpdates: NO];
        }
        if enabled {
            check_in_background();
        }
    }

    /// One silent background check (the user sees Sparkle's standard offer only if a
    /// verified update exists). Callers gate this on the switch and the daily cadence.
    pub(crate) fn check_in_background() {
        let Some(updater) = updater() else { return };
        // SAFETY: `updater` is the controller's live SPUUpdater, started by `start`;
        // checkForUpdatesInBackground is its documented silent-check message.
        unsafe {
            let _: () = msg_send![updater, checkForUpdatesInBackground];
        }
    }

    /// A user-initiated check: Sparkle's standard driver reports "already up to date"
    /// or failure itself, so this module keeps no result state on macOS.
    pub(crate) fn check_now() {
        start();
        let Some(controller) = retained_controller() else {
            return;
        };
        // SAFETY: `controller` is the live standard updater controller; checkForUpdates:
        // with a nil sender is the documented menu-action entry point (Sparkle's
        // programmatic setup guide) and must run on the main thread.
        unsafe {
            let _: () = msg_send![controller, checkForUpdates:std::ptr::null_mut::<Object>()];
        }
    }
}

/// macOS entry points for the shared launch and Settings actions (feature `updater`).
#[cfg(all(feature = "updater", target_os = "macos"))]
pub(crate) use sparkle::{check_in_background, check_now, set_automatic, start as sparkle_start};

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_follow_semver_precedence() {
        // SemVer 2.0.0 §11, in the channel order of VERSIONING.md §7. Every pair is
        // checked both ways below.
        let ascending = [
            "0.2.0-alpha",
            "0.2.0-alpha.1",
            "0.2.0-alpha.3",
            "0.2.0-alpha.beta",
            "0.2.0-beta",
            "0.2.0-beta.1",
            "0.2.0-beta.2",
            "0.2.0-beta.9",
            "0.2.0-beta.10",
            "0.2.0-beta.11",
            "0.2.0-nightly.20261204",
            "0.2.0-nightly.20261205",
            "0.2.0-rc.1",
            "0.2.0-rc.2",
            "0.2.0",
            // A pre-release of the next core sits above the last stable.
            "0.2.1-beta.1",
            "0.2.1",
        ];
        for (i, lo) in ascending.iter().enumerate() {
            for hi in &ascending[i + 1..] {
                assert!(newer(hi, lo), "{hi} should be newer than {lo}");
                assert!(!newer(lo, hi), "{lo} should not be newer than {hi}");
            }
            assert!(!newer(lo, lo), "{lo} is not newer than itself");
        }
        // Core numbers compare numerically, never lexically.
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("0.1.15-rc.1", "0.1.14"));
    }

    #[test]
    fn invalid_versions_are_never_newer() {
        for bad in [
            "0.2",
            "0.1.3.0",
            "0.2.0-beta.01",
            "0.2.0-",
            "0.2.0-beta..1",
            "v0.2.0",
            "0.1.x",
            "",
        ] {
            assert!(
                !newer(bad, "0.2.0"),
                "{bad:?} is not SemVer, so never newer"
            );
            assert!(
                !newer("0.2.0", bad),
                "0.2.0 is not newer than unparsable {bad:?}"
            );
        }
        // Build metadata never counts for precedence.
        assert!(!newer("0.2.0+build2", "0.2.0+build1"));
        assert!(!newer("0.2.0+build1", "0.2.0+build2"));
        assert!(newer("0.2.0", "0.2.0-beta.1+build5"));
    }

    #[cfg(feature = "updater")]
    mod feed_tests {
        use base64::Engine as _;

        use super::super::feed::{
            Artifact, FeedError, Outcome, check_due, evaluate, verify_artifact,
        };

        const NOW: u64 = 1_800_000_000;
        const RUNNING: &str = "0.2.0-beta.1";

        struct Fixture {
            envelope: Vec<u8>,
            pubkey_b64: String,
            artifact_bytes: Vec<u8>,
            artifact: Artifact,
        }

        fn fixture(version: &str, yanked: &[&str]) -> Fixture {
            let mut rng = delu_ports::SequenceRandomSource::repeated(7);
            let key = delu_crypt::generate_signing_key(&mut rng).expect("test key");
            let pubkey = delu_crypt::signing_public_bytes(&key);
            let pubkey_b64 = base64::engine::general_purpose::STANDARD.encode(pubkey);
            let artifact_bytes = b"fake appimage bytes".to_vec();
            let signature = base64::engine::general_purpose::STANDARD
                .encode(delu_crypt::sign_bytes(&key, &artifact_bytes));
            let artifact = Artifact {
                url: "https://example.invalid/AppImage".to_string(),
                sha256: delu_crypt::content_hash(&artifact_bytes).to_hex(),
                signature,
                size: artifact_bytes.len() as u64,
            };
            let inner = serde_json::json!({
                "channel": "beta",
                "version": version,
                "expires_unix": NOW + 86_400,
                "notes": "Fixed a thing.",
                "notes_url": "https://example.invalid/notes.html",
                "artifacts": {
                    "linux-x86_64-appimage": {
                        "url": artifact.url,
                        "sha256": artifact.sha256,
                        "signature": artifact.signature,
                        "size": artifact.size,
                    }
                },
                "yanked": yanked,
            });
            let payload = serde_json::to_vec(&inner).expect("inner json");
            let sig = base64::engine::general_purpose::STANDARD
                .encode(delu_crypt::sign_bytes(&key, &payload));
            let envelope = serde_json::json!({
                "payload": base64::engine::general_purpose::STANDARD.encode(&payload),
                "signature": sig,
            });
            Fixture {
                envelope: serde_json::to_vec(&envelope).expect("envelope json"),
                pubkey_b64,
                artifact_bytes,
                artifact,
            }
        }

        fn run(f: &Fixture, manual: bool, skipped: Option<&str>) -> Result<Outcome, FeedError> {
            evaluate(
                &f.envelope,
                &f.pubkey_b64,
                RUNNING,
                NOW,
                Some("linux-x86_64-appimage"),
                skipped,
                manual,
            )
        }

        #[test]
        fn good_signature_and_newer_version_is_available() {
            let f = fixture("0.2.0-beta.2", &[]);
            match run(&f, false, None).expect("good feed") {
                Outcome::Available(m) => {
                    assert_eq!(m.version, "0.2.0-beta.2");
                    assert_eq!(m.artifact, f.artifact);
                }
                other => panic!("expected Available, got {other:?}"),
            }
        }

        #[test]
        fn flipped_byte_and_wrong_key_refuse() {
            let f = fixture("0.2.0-beta.2", &[]);
            // Flip one payload character inside the envelope: the signature must refuse.
            let mut tampered = f.envelope.clone();
            let at = tampered
                .iter()
                .position(|&b| b == b'A')
                .expect("payload base64");
            tampered[at] = if tampered[at] == b'A' { b'B' } else { b'A' };
            assert_eq!(
                evaluate(
                    &tampered,
                    &f.pubkey_b64,
                    RUNNING,
                    NOW,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Err(FeedError::BadEnvelope).or(Err(FeedError::BadSignature))
            );
            // A different pinned key refuses a well-formed envelope.
            let mut rng = delu_ports::SequenceRandomSource::repeated(9);
            let other = delu_crypt::generate_signing_key(&mut rng).expect("other key");
            let other_b64 = base64::engine::general_purpose::STANDARD
                .encode(delu_crypt::signing_public_bytes(&other));
            assert_eq!(
                evaluate(
                    &f.envelope,
                    &other_b64,
                    RUNNING,
                    NOW,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Err(FeedError::BadSignature)
            );
        }

        #[test]
        fn expired_oversized_and_unconfigured_refuse() {
            let f = fixture("0.2.0-beta.2", &[]);
            assert_eq!(
                evaluate(
                    &f.envelope,
                    &f.pubkey_b64,
                    RUNNING,
                    NOW + 86_401,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Err(FeedError::Expired)
            );
            let mut big = vec![b' '; 256 * 1024 + 1];
            big[0] = b'{';
            assert_eq!(
                evaluate(
                    &big,
                    &f.pubkey_b64,
                    RUNNING,
                    NOW,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Err(FeedError::Oversized)
            );
            assert_eq!(
                evaluate(
                    &f.envelope,
                    "",
                    RUNNING,
                    NOW,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Err(FeedError::Unconfigured)
            );
        }

        #[test]
        fn downgrade_yanked_and_skipped_follow_the_rules() {
            // Not newer: up to date, via the shared SemVer ordering.
            let same = fixture(RUNNING, &[]);
            assert_eq!(run(&same, false, None), Ok(Outcome::UpToDate));
            let older = fixture("0.2.0-beta.1", &[]);
            assert_eq!(run(&older, true, None), Ok(Outcome::UpToDate));
            // Yanked even with a valid signature.
            let yanked = fixture("0.2.0-beta.2", &["0.2.0-beta.2"]);
            assert_eq!(run(&yanked, false, None), Err(FeedError::Withdrawn));
            // Running build yanked, feed still on the older good version: the
            // withdrawn-running notice, not an offer loop and not "up to date".
            let behind = fixture("0.2.0-beta.2", &["0.2.0-beta.3"]);
            assert_eq!(
                evaluate(
                    &behind.envelope,
                    &behind.pubkey_b64,
                    "0.2.0-beta.3",
                    NOW,
                    Some("linux-x86_64-appimage"),
                    None,
                    false,
                ),
                Ok(Outcome::WithdrawnRunning("0.2.0-beta.3".to_string()))
            );
            // Skipped stays silent automatically; a manual check overrides the skip.
            let f = fixture("0.2.0-beta.2", &[]);
            assert_eq!(
                run(&f, false, Some("0.2.0-beta.2")),
                Ok(Outcome::Skipped("0.2.0-beta.2".to_string()))
            );
            assert!(matches!(
                run(&f, true, Some("0.2.0-beta.2")),
                Ok(Outcome::Available(_))
            ));
        }

        #[test]
        fn artifact_hash_and_signature_failures_refuse() {
            let f = fixture("0.2.0-beta.2", &[]);
            assert_eq!(
                verify_artifact(&f.artifact_bytes, &f.artifact, &f.pubkey_b64),
                Ok(())
            );
            let mut wrong_bytes = f.artifact_bytes.clone();
            wrong_bytes.push(b'!');
            assert_eq!(
                verify_artifact(&wrong_bytes, &f.artifact, &f.pubkey_b64),
                Err(FeedError::HashMismatch)
            );
            // Right hash, wrong signature (signed by another key).
            let mut rng = delu_ports::SequenceRandomSource::repeated(11);
            let other = delu_crypt::generate_signing_key(&mut rng).expect("other key");
            let mut bad_sig = f.artifact.clone();
            bad_sig.signature = base64::engine::general_purpose::STANDARD
                .encode(delu_crypt::sign_bytes(&other, &f.artifact_bytes));
            assert_eq!(
                verify_artifact(&f.artifact_bytes, &bad_sig, &f.pubkey_b64),
                Err(FeedError::BadArtifactSignature)
            );
        }

        #[test]
        fn daily_cadence_is_gated_by_the_switch() {
            assert!(!check_due(false, 0, NOW), "off never checks");
            assert!(!check_due(true, NOW - 3_600, NOW), "an hour ago is not due");
            assert!(check_due(true, NOW - 86_400, NOW), "a day ago is due");
            assert!(
                !check_due(true, NOW + 3_600, NOW),
                "a future stamp is never due"
            );
        }
    }
}
