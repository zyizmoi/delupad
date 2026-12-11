//! The Android cdylib: the same program as the binary (src/main.rs, copied by build.rs without its
//! crate attributes, which cannot be `include!`d), loaded by GameActivity, which calls
//! `android::android_main`. Empty on every other target.
#![cfg(target_os = "android")]
#![recursion_limit = "512"]
// The binary's desktop-only modules are compiled but not used here.
#![allow(
    dead_code,
    unused_imports,
    unused_variables,
    unused_mut,
    reason = "desktop-only modules of the binary are compiled but unused on Android"
)]
// `macro_export` macros reached by `crate::` paths are only a lint in a library.
#![allow(
    macro_expanded_macro_exports_accessed_by_absolute_paths,
    reason = "the shared binary sources reach macro_export macros by crate:: paths"
)]

include!(concat!(env!("OUT_DIR"), "/mirror/src/main_android.rs"));
