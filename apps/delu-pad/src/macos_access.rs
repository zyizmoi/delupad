//! Security-scoped bookmarks for the App Sandbox (`delu_doc::folder_access` is the logic and
//! owns the tests; this is only the Foundation calls behind its `FolderAccess`). Apple's
//! documented API: `NSURL bookmarkDataWithOptions:` with `NSURLBookmarkCreationWithSecurityScope`,
//! `URLByResolvingBookmarkData:options:` with `NSURLBookmarkResolutionWithSecurityScope`, then
//! `startAccessingSecurityScopedResource`. Zed is not sandboxed and has no
//! bookmark code to follow; the Objective-C messages are sent the way `import_sources.rs` does.
//!
//! Outside the sandbox the same calls work (a bookmark also finds a moved folder), so one
//! code path serves both. Nothing runs at rest: it is called when a folder is added and once per
//! folder at launch.
#![allow(
    unsafe_code,
    reason = "Foundation's NSURL bookmark calls, sent as Objective-C messages: no safe wrapper exists"
)]

use delu_doc::folder_access::{AccessError, FolderAccess, Resolved};
use objc::runtime::{BOOL, NO, Object, YES};
use objc::{class, msg_send, sel, sel_impl};
use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};

/// `NSURLBookmarkCreationWithSecurityScope`.
const CREATE_WITH_SCOPE: usize = 1 << 11;
/// `NSURLBookmarkResolutionWithSecurityScope`.
const RESOLVE_WITH_SCOPE: usize = 1 << 10;

/// The system's bookmarks.
pub(crate) struct Bookmarks;

/// The person's home from the system's user record: `$HOME` is the container when sandboxed.
pub(crate) fn real_home() -> Option<PathBuf> {
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buf = [0 as c_char; 4096];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: `getpwuid_r` writes only into `entry`, `buf` (with its length) and `found`; the
    // record is read only when `found` points at it, and its string is copied while `buf` lives.
    unsafe {
        let status = libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut found,
        );
        if status != 0 || found.is_null() {
            return None;
        }
        let dir = (*found).pw_dir;
        (!dir.is_null()).then(|| PathBuf::from(CStr::from_ptr(dir).to_string_lossy().into_owned()))
    }
}

/// An `NSString` of `s` (autoreleased into the caller's pool).
///
/// # Safety
/// Needs an autorelease pool on the calling thread.
unsafe fn ns_string(s: &str) -> *mut Object {
    // SAFETY: `alloc` + `initWithBytes` read `s` as UTF-8 (encoding 4) and copy it.
    unsafe {
        let ns: *mut Object = msg_send![class!(NSString), alloc];
        let ns: *mut Object =
            msg_send![ns, initWithBytes:s.as_ptr() length:s.len() encoding:4usize];
        msg_send![ns, autorelease]
    }
}

/// Runs `f` inside its own autorelease pool: these calls come from the worker thread that
/// opens the folders, which has none. Shared by the other Foundation callers
/// (`import_sources`, `clipboard`) so none sends messages pool-less (A07-09).
pub(crate) fn pooled<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: a pool is made and drained on this thread around `f`, which holds no object past it.
    unsafe {
        let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
        let out = f();
        let _: () = msg_send![pool, drain];
        out
    }
}

impl FolderAccess for Bookmarks {
    /// The system sets `APP_SANDBOX_CONTAINER_ID` in every sandboxed process (a read of the
    /// environment, not a setting of ours); `cargo run` and the unsandboxed test copy lack it.
    fn sandboxed(&self) -> bool {
        std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
    }

    fn create(&self, dir: &Path) -> Option<Vec<u8>> {
        let path = dir.to_str()?;
        // SAFETY: Foundation messages to objects made here, inside `pooled`'s autorelease pool; every
        // pointer is checked for null before use, and the bytes are copied before the pool drains.
        pooled(|| unsafe {
            let url: *mut Object =
                msg_send![class!(NSURL), fileURLWithPath:ns_string(path) isDirectory:YES];
            if url.is_null() {
                return None;
            }
            let mut err: *mut Object = std::ptr::null_mut();
            let data: *mut Object = msg_send![url, bookmarkDataWithOptions:CREATE_WITH_SCOPE
                includingResourceValuesForKeys:std::ptr::null_mut::<Object>()
                relativeToURL:std::ptr::null_mut::<Object>()
                error:&mut err];
            if data.is_null() {
                return None;
            }
            let len: usize = msg_send![data, length];
            let bytes: *const u8 = msg_send![data, bytes];
            if bytes.is_null() || len == 0 {
                return None;
            }
            Some(std::slice::from_raw_parts(bytes, len).to_vec())
        })
    }

    fn resolve(&self, bookmark: &[u8]) -> Result<Resolved, AccessError> {
        // SAFETY: as in `create`: `bookmark` outlives the call (NSData copies it), the resolved URL
        // is retained before the pool drains, and the path string is copied out before then.
        pooled(|| unsafe {
            let data: *mut Object =
                msg_send![class!(NSData), dataWithBytes:bookmark.as_ptr() length:bookmark.len()];
            let mut stale: BOOL = NO;
            let mut err: *mut Object = std::ptr::null_mut();
            let url: *mut Object = msg_send![class!(NSURL), URLByResolvingBookmarkData:data
                options:RESOLVE_WITH_SCOPE
                relativeToURL:std::ptr::null_mut::<Object>()
                bookmarkDataIsStale:&mut stale
                error:&mut err];
            if url.is_null() {
                return Err(AccessError::Invalid);
            }
            // Held for the rest of the process on purpose (never released): the access started
            // below lasts as long as the URL object does and the folder is used until quit.
            let _: *mut Object = msg_send![url, retain];
            let started: BOOL = msg_send![url, startAccessingSecurityScopedResource];
            if started == NO {
                let _: () = msg_send![url, release];
                return Err(AccessError::Denied);
            }
            let path: *mut Object = msg_send![url, path];
            let c: *const c_char = msg_send![path, UTF8String];
            if c.is_null() {
                return Err(AccessError::Invalid);
            }
            let path = PathBuf::from(CStr::from_ptr(c).to_string_lossy().into_owned());
            Ok(Resolved {
                path,
                stale: stale != NO,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_home_comes_from_the_user_record() {
        assert!(super::real_home().is_some_and(|h| h.is_absolute()));
    }
}
