//! `guard build-paths [--deny TEXT]... PATH...`: a finished artefact holds no path from the machine that built it.
//!
//! Release files used to carry the builder's home folder: dependency panic locations
//! (`<home>/.cargo/registry/src/...`), generated files in the target directory, shader and
//! debug-info paths. Nothing remapped them and nothing looked. The packaging scripts now remap the
//! prefixes (scripts/lib/build-paths.sh) and run this guard on what they are about to hand out.
//!
//! It reads the FINAL contents, not the build tree: a file, or every file under a directory (the
//! mounted disk image, the .app, an extracted AppImage), or inside a `.zip`/`.apk`/`.aab`/`.jar`,
//! a `.tar`/`.tar.gz` or a plain `.gz` (nested archives too). Every byte is searched as UTF-8 and as UTF-16
//! (both byte orders, both alignments), binaries included. It fails on:
//!
//! - the builder's home folder, the repository's absolute path, the working directory, CARGO_HOME,
//!   RUSTUP_HOME, the target directory, each also in its resolved (symlink-free) form, the user name
//!   as a folder name (`/<user>/`, from three letters), and any `--deny` text the script adds (the container's
//!   /work and /cargo-target for a Linux build);
//! - any generic `/Users/<name>/`, `/home/<name>/` or `\Users\<name>\` path, whoever built it.
//!
//! A `.dmg` is mounted read-only (macOS, `hdiutil`) and its volume scanned; an `.AppImage` is unpacked with
//! `unsquashfs` (squashfs-tools) at the offset its ELF header gives, and the unpacked files scanned. Plain text
//! (appcast.xml, beta.json, notes .html, install.sh) is scanned as it is.
//!
//! It fails closed, with the reason: no path given, a path that is missing or unreadable, a directory with no
//! file in it, a corrupt archive, a tool it needs that is missing, and a format it cannot look inside (a Flatpak
//! bundle, a Sparkle `.delta`, xz, zstd, bzip2, squashfs on its own: scan the unpacked contents instead) are all
//! failures, never a pass. A file that exits 0 was really read and is clean.
//!
//! The only allowlists are [`UPSTREAM_ALLOWED`], exact matched strings that a prebuilt upstream file carries and
//! we cannot rebuild (empty today), and [`UPSTREAM_ADDRESSES`], upstream text whose last segment only reads like
//! a builder path. Each entry needs its reason there.

use crate::util::{self, Report};
use anyhow::{Context, Result, bail};
use regex::bytes::Regex;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Exact matched strings that are let through, with the upstream file that carries each. Nothing
/// outside this list is ever skipped. Empty: every path found so far is ours to remap.
const UPSTREAM_ALLOWED: &[&str] = &[];

/// Upstream text that ends like a builder's home folder: a build container runs as root, so HOME is
/// `/root`, and the next string in the binary completes the match. A match is let through only when it is the
/// last segment of exactly this text, never a path that starts after it.
const UPSTREAM_ADDRESSES: &[&str] = &[
    // The accessibility bus's root object (accesskit_unix, atspi-proxies): in every Linux build of the app.
    "/org/a11y/atspi/accessible/root",
];

/// Archives inside archives are opened this deep, no further (a deeper one is a failure).
const MAX_DEPTH: usize = 4;
/// One unpacked entry may be at most this big (a decompression bomb is a failure, not a hang).
const MAX_ENTRY: u64 = 2 << 30;

/// The set of builder paths to look for, compiled once.
pub struct Scanner {
    re: Regex,
    allowed: Vec<String>,
}

/// One place a forbidden path was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// How the text was stored: `utf-8`, `utf-16le` or `utf-16be`.
    pub encoding: &'static str,
    /// Byte offset in the scanned file (approximate for UTF-16).
    pub offset: usize,
    /// The matched path text.
    pub text: String,
}

impl Scanner {
    /// A scanner for these builder paths (plus the generic home-folder shapes), skipping the exact
    /// strings in `allowed`.
    pub fn new(needles: &[String], allowed: &[&str]) -> Result<Self> {
        // A path is followed by a name boundary ("/Users/someone" is not "/Users/someone2"). A needle that ends in a
        // slash is a folder name on its own ("/someone/") and is taken exactly as written.
        let mut open: Vec<String> = Vec::new();
        let mut closed: Vec<String> = Vec::new();
        for n in needles {
            let (list, text) = if n.ends_with(['/', '\\']) {
                (&mut closed, n.as_str())
            } else {
                (&mut open, n.as_str())
            };
            if text.len() >= 3 && !list.iter().any(|a| a == &regex::escape(text)) {
                list.push(regex::escape(text));
            }
        }
        let boundary = r"(?:[^A-Za-z0-9_.\-]|\z)";
        let mut parts: Vec<String> = Vec::new();
        if !open.is_empty() {
            parts.push(format!("(?:{}){boundary}", open.join("|")));
        }
        if !closed.is_empty() {
            parts.push(format!("(?:{})", closed.join("|")));
        }
        // Any person's home folder: /Users/<name>/, /home/<name>/, \Users\<name>\ (the folder word in any case).
        parts
            .push(r"(?i:/Users/|/home/|\\Users\\)[A-Za-z0-9][A-Za-z0-9._-]{0,63}[/\\]".to_string());
        let re = Regex::new(&format!("(?-u){}", parts.join("|")))
            .context("compiling the build-path pattern")?;
        Ok(Self {
            re,
            allowed: allowed.iter().map(|s| (*s).to_string()).collect(),
        })
    }

    /// Every forbidden path in `data`, as UTF-8 and as UTF-16 text.
    pub fn scan(&self, data: &[u8]) -> Vec<Hit> {
        let mut hits = self.scan_view(data, "utf-8", 1, 0);
        // UTF-16 text has a zero byte next to each ASCII letter; no zero byte at all, no UTF-16.
        if data.contains(&0) {
            for (encoding, big_endian) in [("utf-16le", false), ("utf-16be", true)] {
                for align in 0..2usize {
                    let view = ascii_view(data, big_endian, align);
                    hits.extend(self.scan_view(&view, encoding, 2, align));
                }
            }
        }
        hits
    }

    fn scan_view(
        &self,
        view: &[u8],
        encoding: &'static str,
        step: usize,
        align: usize,
    ) -> Vec<Hit> {
        let mut hits = Vec::new();
        let mut at = 0;
        while let Some(m) = self.re.find_at(view, at) {
            if ends_an_upstream_address(view, m.start(), m.end()) {
                // Not past the whole match: the byte after the name may be the first of a real path.
                at = m.start() + 1;
                continue;
            }
            at = m.end();
            let text = String::from_utf8_lossy(m.as_bytes()).into_owned();
            if !self.allowed.contains(&text) {
                hits.push(Hit {
                    encoding,
                    offset: m.start() * step + align,
                    text,
                });
            }
        }
        hits
    }
}

/// Whether the match at `start..end` is nothing but the last segment of an [`UPSTREAM_ADDRESSES`] entry, with
/// the one byte that ends it.
fn ends_an_upstream_address(view: &[u8], start: usize, end: usize) -> bool {
    UPSTREAM_ADDRESSES.iter().any(|address| {
        let Some(from) = address.rfind('/').and_then(|last| start.checked_sub(last)) else {
            return false;
        };
        let to = from + address.len();
        view.get(from..to) == Some(address.as_bytes())
            && (end == to || end == to + 1)
            // A hidden folder after it (`.cargo`, `.rustup`) reads as a path under HOME: report it.
            && !view.get(to..).is_some_and(|rest| rest.starts_with(b"/."))
    })
}

/// The ASCII text of a UTF-16 stream read at `align` (0 or 1): one byte per unit, the unit's low
/// byte when its high byte is zero, and a byte that no path contains for anything else.
fn ascii_view(data: &[u8], big_endian: bool, align: usize) -> Vec<u8> {
    data.get(align..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[first, second]| {
            let (low, high) = if big_endian {
                (second, first)
            } else {
                (first, second)
            };
            if high == 0 { low } else { 0x01 }
        })
        .collect()
}

/// The paths of the machine running this guard: what a build here would have left in a file.
fn builder_paths(extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = extra.to_vec();
    let mut add = |p: Option<PathBuf>| {
        let Some(p) = p else { return };
        out.push(p.to_string_lossy().into_owned());
        if let Ok(real) = fs::canonicalize(&p) {
            out.push(real.to_string_lossy().into_owned());
        }
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    add(home.clone());
    add(Some(util::root().to_path_buf()));
    add(std::env::current_dir().ok());
    add(std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".cargo"))));
    add(std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".rustup"))));
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|t| {
            if t.is_absolute() {
                t
            } else {
                util::root().join(t)
            }
        })
        .unwrap_or_else(|| util::root().join("target"));
    add(Some(target));
    for var in ["USER", "LOGNAME"] {
        if let Ok(name) = std::env::var(var) {
            // As a folder name of its own. Under three letters it would match too much unrelated text;
            // such a name is still caught inside the home folder and by the generic /Users/<name>/ rule.
            if name.len() >= 3 && !name.contains(['/', '\\']) {
                out.push(format!("/{name}/"));
            }
        }
    }
    out
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// A fresh scratch folder for an unpacked or mounted image.
fn scratch_dir(tag: &str) -> Result<PathBuf> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("xtask-bp-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Where an AppImage's squashfs starts: the end of the ELF file proper (the section header table), the
/// AppImage type 2 layout. None when the head is not a 64-bit little-endian ELF header.
fn squashfs_offset(head: &[u8]) -> Option<u64> {
    if head.get(..4)? != b"\x7fELF" || *head.get(4)? != 2 || *head.get(5)? != 1 {
        return None;
    }
    let u64_at = |at: usize| {
        head.get(at..at + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    };
    let u16_at = |at: usize| {
        head.get(at..at + 2)
            .map(|b| u64::from(u16::from_le_bytes([b[0], b[1]])))
    };
    Some(u64_at(0x28)? + u16_at(0x3A)? * u16_at(0x3C)?)
}

/// What a file is, from its name and first bytes.
enum Kind {
    Zip,
    Gzip,
    Tar,
    Plain,
    /// A container this guard cannot open: scanning its raw bytes would prove nothing.
    Opaque(&'static str),
}

fn sniff(name: &str, head: &[u8]) -> Kind {
    let lower = name.to_ascii_lowercase();
    let by_name: &[(&str, &str)] = &[
        (
            ".appimage",
            "an AppImage inside another archive (give the AppImage itself, or its unpacked files)",
        ),
        (
            ".dmg",
            "a disk image inside another archive (give the disk image itself)",
        ),
        (
            ".delta",
            "a Sparkle binary delta, compressed in its own container (check the two full packages it is made from)",
        ),
        (".flatpak", "a Flatpak bundle (scan the checked-out files)"),
        (".squashfs", "a squashfs image"),
        (".xz", "an xz file"),
        (".txz", "an xz file"),
        (".zst", "a zstd file"),
        (".bz2", "a bzip2 file"),
        (".7z", "a 7z archive"),
        (".rpm", "an rpm package"),
        (".deb", "a deb package"),
        (".pkg", "a pkg installer"),
    ];
    for (ext, what) in by_name {
        if lower.ends_with(ext) {
            return Kind::Opaque(what);
        }
    }
    if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        return Kind::Opaque("an xz file");
    }
    if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Kind::Opaque("a zstd file");
    }
    if head.starts_with(b"BZh") && head.get(3).is_some_and(|b| (b'1'..=b'9').contains(b)) {
        return Kind::Opaque("a bzip2 file");
    }
    if head.starts_with(b"hsqs") {
        return Kind::Opaque("a squashfs image");
    }
    if head.starts_with(&[b'P', b'K', 3, 4]) || head.starts_with(&[b'P', b'K', 5, 6]) {
        return Kind::Zip;
    }
    if head.starts_with(&[0x1F, 0x8B]) {
        return Kind::Gzip;
    }
    if head.get(257..262) == Some(b"ustar") {
        return Kind::Tar;
    }
    Kind::Plain
}

fn le16(d: &[u8], at: usize) -> Result<usize> {
    let b = d.get(at..at + 2).context("zip: truncated")?;
    Ok(usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn le32(d: &[u8], at: usize) -> Result<usize> {
    let b = d.get(at..at + 4).context("zip: truncated")?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Calls `f(name, content)` for every entry of a zip (an APK, an AAB, an update package).
fn each_zip_entry(data: &[u8], mut f: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
    let start = data.len().saturating_sub(22 + 65535);
    let eocd = (start..=data.len().saturating_sub(22))
        .rev()
        .find(|&i| data.get(i..i + 4) == Some(&[b'P', b'K', 5, 6]))
        .context("zip: no end-of-archive record")?;
    let entries = le16(data, eocd + 10)?;
    let cd_size = le32(data, eocd + 12)?;
    let cd_offset = le32(data, eocd + 16)?;
    if entries == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        bail!("zip: a zip64 archive, which this guard cannot read");
    }
    let mut at = cd_offset;
    for _ in 0..entries {
        if data.get(at..at + 4) != Some(&[b'P', b'K', 1, 2]) {
            bail!("zip: broken central directory");
        }
        let flags = le16(data, at + 8)?;
        let method = le16(data, at + 10)?;
        let comp = le32(data, at + 20)?;
        let name_len = le16(data, at + 28)?;
        let extra_len = le16(data, at + 30)?;
        let comment_len = le16(data, at + 32)?;
        let local = le32(data, at + 42)?;
        let name_bytes = data
            .get(at + 46..at + 46 + name_len)
            .context("zip: truncated name")?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if flags & 1 != 0 {
            bail!("zip: entry {name} is encrypted");
        }
        if data.get(local..local + 4) != Some(&[b'P', b'K', 3, 4]) {
            bail!("zip: entry {name} has no local header");
        }
        let body = local + 30 + le16(data, local + 26)? + le16(data, local + 28)?;
        let raw = data
            .get(body..body + comp)
            .with_context(|| format!("zip: entry {name} is cut off"))?;
        match method {
            0 => f(&name, raw)?,
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(raw)
                    .take(MAX_ENTRY + 1)
                    .read_to_end(&mut out)
                    .with_context(|| format!("zip: entry {name} does not inflate"))?;
                if out.len() as u64 > MAX_ENTRY {
                    bail!("zip: entry {name} unpacks to more than {MAX_ENTRY} bytes");
                }
                f(&name, &out)?;
            }
            m => {
                bail!("zip: entry {name} uses compression method {m}, which this guard cannot read")
            }
        }
    }
    Ok(())
}

/// Calls `f(name, content)` for every entry of a tar (names and link targets are entries too).
fn each_tar_entry(data: &[u8], mut f: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
    let mut at = 0usize;
    while let Some(h) = data.get(at..at + 512) {
        if h.iter().all(|b| *b == 0) {
            return Ok(());
        }
        let text = |from: usize, len: usize| {
            let raw = &h[from..from + len];
            let end = raw.iter().position(|b| *b == 0).unwrap_or(len);
            String::from_utf8_lossy(&raw[..end]).into_owned()
        };
        let mut name = text(0, 100);
        let prefix = text(345, 155);
        if !prefix.is_empty() && &h[257..262] == b"ustar" {
            name = format!("{prefix}/{name}");
        }
        if h[124] & 0x80 != 0 {
            bail!("tar: entry {name} is larger than this guard reads");
        }
        let size_text = text(124, 12);
        let size = usize::from_str_radix(size_text.trim(), 8)
            .with_context(|| format!("tar: entry {name} has a size that is not a number"))?;
        let body = data
            .get(at + 512..at + 512 + size)
            .with_context(|| format!("tar: entry {name} is cut off"))?;
        f(&name, body)?;
        if matches!(h[156], b'1' | b'2') {
            let link = text(157, 100);
            f(&format!("{name} -> link"), link.as_bytes())?;
        }
        at += 512 + size.div_ceil(512) * 512;
    }
    if at < data.len() {
        bail!("tar: a partial header at the end");
    }
    Ok(())
}

/// What a run saw.
#[derive(Default)]
struct Tally {
    files: usize,
    bytes: u64,
}

struct Run<'a> {
    scanner: &'a Scanner,
    report: &'a mut Report,
    tally: Tally,
}

impl Run<'_> {
    fn path(&mut self, path: &Path) {
        let before = self.tally.files;
        self.path_named(path, None);
        if path.is_dir() && self.tally.files == before {
            self.report
                .bad(format!("{}: no file inside it was scanned", path.display()));
        }
    }

    fn path_named(&mut self, path: &Path, name: Option<String>) {
        let label = name.unwrap_or_else(|| path.display().to_string());
        match fs::symlink_metadata(path) {
            Err(e) => self.report.bad(format!("{label}: cannot read it ({e})")),
            Ok(m) if m.file_type().is_symlink() => match fs::read_link(path) {
                Ok(t) => self.content(
                    &format!("{label} -> link"),
                    t.to_string_lossy().as_bytes(),
                    0,
                ),
                Err(e) => self.report.bad(format!("{label}: unreadable link ({e})")),
            },
            Ok(m) if m.is_dir() => self.dir(path, &label),
            Ok(m) if m.is_file() && has_ext(path, "dmg") => self.dmg(path, &label),
            Ok(m) if m.is_file() && has_ext(path, "appimage") => self.appimage(path, &label),
            Ok(m) if m.is_file() => match fs::read(path) {
                Ok(data) => self.content(&label, &data, 0),
                Err(e) => self.report.bad(format!("{label}: cannot read it ({e})")),
            },
            Ok(_) => {} // a socket or a device: nothing to read
        }
    }

    /// Scans a folder that a tool unpacked or mounted for `label`, naming its files as parts of `label`.
    fn unpacked(&mut self, root: &Path, label: &str) {
        let mut inner = Run {
            scanner: self.scanner,
            report: self.report,
            tally: Tally::default(),
        };
        inner.dir(root, label);
        if inner.tally.files == 0 {
            inner
                .report
                .bad(format!("{label}: no file inside it was scanned"));
        }
        self.tally.files += inner.tally.files;
        self.tally.bytes += inner.tally.bytes;
    }

    /// A disk image: mounted read-only (macOS), scanned, and unmounted again.
    fn dmg(&mut self, image: &Path, label: &str) {
        if !cfg!(target_os = "macos") {
            return self.report.bad(format!("{label}: a disk image can be opened on macOS only (hdiutil); this machine cannot look inside it"));
        }
        let scratch = match scratch_dir("dmg") {
            Ok(s) => s,
            Err(e) => return self.report.bad(format!("{label}: {e:#}")),
        };
        let mount = scratch.join("volume");
        let attached = fs::create_dir(&mount).is_ok()
            && Command::new("hdiutil")
                .args([
                    "attach",
                    "-readonly",
                    "-nobrowse",
                    "-noautoopen",
                    "-noverify",
                    "-mountpoint",
                ])
                .arg(&mount)
                .arg(image)
                .output()
                .is_ok_and(|o| o.status.success());
        if !attached {
            self.report.bad(format!(
                "{label}: could not mount the disk image (hdiutil attach failed)"
            ));
        } else {
            let inside = format!("{label}!");
            self.unpacked(&mount, &inside);
            let detach = |force: bool| {
                let mut c = Command::new("hdiutil");
                c.arg("detach").arg(&mount);
                if force {
                    c.arg("-force");
                }
                c.output().is_ok_and(|o| o.status.success())
            };
            if !detach(false) && !detach(true) {
                self.report.bad(format!(
                    "{label}: the volume could not be unmounted; unmount {} by hand",
                    mount.display()
                ));
                return;
            }
        }
        let _ = fs::remove_dir_all(&scratch);
    }

    /// An AppImage: its squashfs, found through the ELF header, unpacked with unsquashfs and scanned.
    fn appimage(&mut self, image: &Path, label: &str) {
        let head = match fs::File::open(image).and_then(|mut f| {
            let mut buf = vec![0u8; 64];
            f.read_exact(&mut buf).map(|()| buf)
        }) {
            Ok(h) => h,
            Err(e) => return self.report.bad(format!("{label}: cannot read it ({e})")),
        };
        let Some(offset) = squashfs_offset(&head) else {
            return self.report.bad(format!(
                "{label}: not an AppImage this guard can open (no 64-bit ELF header)"
            ));
        };
        let scratch = match scratch_dir("appimage") {
            Ok(s) => s,
            Err(e) => return self.report.bad(format!("{label}: {e:#}")),
        };
        let root = scratch.join("squashfs-root");
        let offset_arg = offset.to_string();
        let run = Command::new("unsquashfs")
            .args([
                "-no-progress",
                "-no-xattrs",
                "-offset",
                offset_arg.as_str(),
                "-dest",
            ])
            .arg(&root)
            .arg(image)
            .output();
        match run {
            Err(e) => self.report.bad(format!("{label}: unsquashfs (squashfs-tools) is needed to look inside an AppImage and could not start ({e})")),
            Ok(o) if !o.status.success() => self.report.bad(format!(
                "{label}: unsquashfs could not unpack it at offset {offset}: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Ok(_) => self.unpacked(&root, &format!("{label}!")),
        }
        let _ = fs::remove_dir_all(&scratch);
    }

    /// Walks a folder. An empty folder inside a tree is nothing to scan; the folder a run was given (or an
    /// image unpacked or mounted) must hold a file, which `path` and `unpacked` check.
    fn dir(&mut self, dir: &Path, label: &str) {
        let mut kids = match fs::read_dir(dir) {
            Ok(rd) => rd
                .filter_map(Result::ok)
                .map(|e| e.path())
                .collect::<Vec<_>>(),
            Err(e) => return self.report.bad(format!("{label}: cannot list it ({e})")),
        };
        kids.sort();
        for kid in kids {
            // A folder that stands for something else (a mounted volume) names its files after it.
            let named = kid
                .file_name()
                .map(|n| format!("{}/{}", label.trim_end_matches('/'), n.to_string_lossy()));
            self.path_named(&kid, named);
        }
    }

    /// Scans one file's bytes, opening it first when it is an archive.
    fn content(&mut self, label: &str, data: &[u8], depth: usize) {
        self.tally.files += 1;
        self.tally.bytes += data.len() as u64;
        // The name of an entry inside an archive or an image ships with it: an entry called Users/x/y holds a path.
        // A file on the build machine is named by where it sits here, which is no part of what ships.
        if let Some((_, inside)) = label.split_once("!/") {
            self.hits(label, &format!("/{inside}").into_bytes());
        }
        let name = label.rsplit('/').next().unwrap_or(label);
        let nested = |run: &mut Self, kind: &str, r: Result<()>| {
            if let Err(e) = r {
                run.report
                    .bad(format!("{label}: cannot read this {kind} ({e:#})"));
            }
        };
        match sniff(name, data) {
            Kind::Opaque(what) => self.report.bad(format!(
                "{label}: is {what}; this guard cannot look inside it, so it would pass unread. Give it the unpacked contents"
            )),
            Kind::Plain => self.hits(label, data),
            _ if depth >= MAX_DEPTH => self.report.bad(format!("{label}: archives nested deeper than {MAX_DEPTH}")),
            Kind::Zip => {
                let mut inner: Vec<(String, Vec<u8>)> = Vec::new();
                let r = each_zip_entry(data, |n, c| {
                    inner.push((n.to_string(), c.to_vec()));
                    Ok(())
                });
                nested(self, "zip", r);
                for (n, c) in inner {
                    self.content(&format!("{label}!/{n}"), &c, depth + 1);
                }
            }
            Kind::Gzip => {
                let mut out = Vec::new();
                let r = flate2::read::GzDecoder::new(data)
                    .take(MAX_ENTRY + 1)
                    .read_to_end(&mut out)
                    .map(|_| ())
                    .map_err(anyhow::Error::from);
                nested(self, "gzip", r);
                if out.len() as u64 > MAX_ENTRY {
                    return self.report.bad(format!("{label}: unpacks to more than {MAX_ENTRY} bytes"));
                }
                let inner = format!("{label}!/{}", name.trim_end_matches(".gz").trim_end_matches(".tgz"));
                self.content(&inner, &out, depth + 1);
            }
            Kind::Tar => {
                let mut inner: Vec<(String, Vec<u8>)> = Vec::new();
                let r = each_tar_entry(data, |n, c| {
                    inner.push((n.to_string(), c.to_vec()));
                    Ok(())
                });
                nested(self, "tar", r);
                for (n, c) in inner {
                    self.content(&format!("{label}!/{n}"), &c, depth + 1);
                }
            }
        }
    }

    fn hits(&mut self, label: &str, data: &[u8]) {
        let hits = self.scanner.scan(data);
        if hits.is_empty() {
            return;
        }
        let mut seen: Vec<&Hit> = Vec::new();
        for h in &hits {
            if !seen.iter().any(|s| s.text == h.text) {
                seen.push(h);
            }
        }
        let sample: Vec<String> = seen
            .iter()
            .take(3)
            .map(|h| {
                format!(
                    "{:?} ({} at {})",
                    h.text.chars().take(100).collect::<String>(),
                    h.encoding,
                    h.offset
                )
            })
            .collect();
        self.report.bad(format!(
            "{label}: {} build-path string(s), {} different; e.g. {}",
            hits.len(),
            seen.len(),
            sample.join(", ")
        ));
    }
}

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let mut deny: Vec<String> = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--deny" => deny.push(
                it.next()
                    .context("--deny needs a path or text to forbid")?
                    .clone(),
            ),
            other if other.starts_with("--") => bail!("unknown option {other}"),
            other => paths.push(PathBuf::from(other)),
        }
    }
    let scanner = Scanner::new(&builder_paths(&deny), UPSTREAM_ALLOWED)?;
    let mut report = Report::new("guard build-paths");
    scan_paths(&scanner, &paths, &mut report)?;
    report.finish("no build-machine path in the finished files")
}

fn scan_paths(scanner: &Scanner, paths: &[PathBuf], report: &mut Report) -> Result<()> {
    if paths.is_empty() {
        bail!(
            "no file or folder to scan: a scan of nothing proves nothing (a glob that matched nothing?); name the artefacts"
        );
    }
    let mut run = Run {
        scanner,
        report,
        tally: Tally::default(),
    };
    for p in paths {
        println!("== {}", p.display());
        run.path(p);
    }
    println!(
        "scanned {} file(s), {} bytes",
        run.tally.files, run.tally.bytes
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scanner() -> Scanner {
        let needles = [
            "/Users/someone".to_string(),
            "/Users/someone/work/delupad".to_string(),
        ];
        Scanner::new(&needles, &[]).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-bp-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn failures(paths: &[PathBuf]) -> usize {
        let mut report = Report::new("test");
        let _ = scan_paths(&scanner(), paths, &mut report);
        report.failed()
    }

    fn utf16(s: &str, big_endian: bool) -> Vec<u8> {
        s.encode_utf16()
            .flat_map(|u| {
                if big_endian {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn a_planted_path_is_found_in_utf8_and_both_utf16_orders_at_either_alignment() {
        let s = scanner();
        let path = "/Users/someone/.cargo/registry/src/index.crates.io-1/serde/src/lib.rs";
        assert_eq!(s.scan(format!("xx{path}yy").as_bytes()).len(), 1);
        for big in [false, true] {
            for pad in 0..2 {
                let mut data = vec![0xFFu8; pad];
                data.extend(utf16(path, big));
                data.extend([0xFF, 0xFE]);
                let hits = s.scan(&data);
                assert!(!hits.is_empty(), "big_endian {big}, pad {pad}");
                assert!(hits.iter().all(|h| h.encoding.starts_with("utf-16")));
            }
        }
    }

    #[test]
    fn a_clean_file_passes_and_neutral_names_pass() {
        let s = scanner();
        let clean = b"/delupad/crates/delu-doc/src/lib.rs /cargo/registry/src/index.crates.io-1/x/src/a.rs /target/dist/build/y/out/z.rs /rustc/0123abcd/library/core/src/option.rs";
        assert!(s.scan(clean).is_empty());
        // A name that only starts like the user's is another name.
        assert!(
            s.scan(b"/Users/someone2")
                .iter()
                .all(|h| h.text != "/Users/someone2")
        );
        assert!(s.scan(b"/home/ is a folder, /Users/ too").is_empty());
    }

    #[test]
    fn an_empty_folder_inside_a_tree_is_fine_and_an_empty_tree_is_not() {
        let dir = scratch("emptysub");
        fs::create_dir_all(dir.join("usr/share/pixmaps")).unwrap();
        assert_eq!(failures(std::slice::from_ref(&dir)), 1, "nothing to scan");
        fs::write(dir.join("usr/app"), b"clean").unwrap();
        assert_eq!(failures(std::slice::from_ref(&dir)), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_not_flagged_for_where_it_sits_on_the_build_machine() {
        let dir = scratch("sits");
        let here = dir.join("Users").join("someone").join("work");
        fs::create_dir_all(&here).unwrap();
        fs::write(here.join("app"), b"clean").unwrap();
        assert_eq!(failures(&[here.join("app")]), 0);
        assert_eq!(failures(std::slice::from_ref(&dir)), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_user_name_is_a_folder_name_not_a_loose_word() {
        let s = Scanner::new(&["/someone/".to_string()], &[]).unwrap();
        assert_eq!(s.scan(b"x /someone/docs y").len(), 1);
        // The same letters in other data are not a path: no slash after, or another case.
        assert!(
            s.scan(b"\x01/SOMEONE\x1d \x01/someone\x1d /someone")
                .is_empty()
        );
    }

    /// A Linux build container runs as root: HOME is `/root`, and the accessibility bus's root object,
    /// a string every Linux binary holds, ends in that word before the next string starts.
    #[test]
    fn the_accessibility_root_address_is_not_the_root_home() {
        let needles = ["/root", "/root/.cargo", "/root/"].map(String::from);
        let s = Scanner::new(&needles, &[]).unwrap();
        let both = |text: &str| {
            let mut all = vec![text.as_bytes().to_vec()];
            for big_endian in [false, true] {
                let wide = utf16(text, big_endian);
                all.push([&[0u8][..], &wide].concat());
                all.push(wide);
            }
            all
        };
        let address = "/org/a11y/atspi/accessible/root";
        for next in [
            "",
            "/next",
            "/",
            "\0",
            ",x",
            " /org/a11y/atspi/accessible/root/",
        ] {
            for data in both(&format!("x {address}{next}")) {
                assert_eq!(s.scan(&data), [], "{next:?}");
            }
        }
        for text in [
            // A builder path straight after the address, sharing no byte with it.
            format!("{address}/root/.cargo/registry/src/x.rs"),
            format!("{address}{address}/root/work"),
            // A hidden folder after it reads as a path under HOME.
            format!("{address}/.cargo/registry/src/x.rs"),
            // Only that exact address is let through.
            "/org/a11y/atspi/accessible/root2 /root/x".into(),
            "/org/a11y/atspi/other/root/x".into(),
            "org/a11y/atspi/accessible/root/x".into(),
            "/accessible/root/x".into(),
            "/root/x".into(),
        ] {
            for data in both(&text) {
                assert_ne!(s.scan(&data), [], "{text}");
            }
        }
    }

    #[test]
    fn any_persons_home_folder_fails_even_when_it_is_not_the_builder() {
        let s = scanner();
        for text in [
            "/home/someoneelse/.cargo/x.rs",
            "/Users/Other.Person/x",
            r"C:\Users\Other\AppData\x",
        ] {
            assert_eq!(s.scan(text.as_bytes()).len(), 1, "{text}");
        }
        assert_eq!(s.scan(&utf16("/home/alice/.cargo/lib.rs", false)).len(), 1);
    }

    #[test]
    fn the_allowlist_lets_through_only_its_exact_strings() {
        let allowed = Scanner::new(&[], &["/home/user/"]).unwrap();
        assert!(allowed.scan(b"see /home/user/ for an example").is_empty());
        assert_eq!(allowed.scan(b"/home/alice/x").len(), 1);
        assert!(UPSTREAM_ALLOWED.iter().all(|s| !s.is_empty()));
    }

    #[test]
    fn no_path_given_fails_and_a_missing_or_empty_one_fails() {
        let mut report = Report::new("test");
        assert!(scan_paths(&scanner(), &[], &mut report).is_err());
        let dir = scratch("empty");
        assert_eq!(failures(&[dir.join("nope")]), 1);
        assert_eq!(
            failures(std::slice::from_ref(&dir)),
            1,
            "a folder with no file"
        );
        fs::write(dir.join("a.txt"), b"fine").unwrap();
        assert_eq!(failures(std::slice::from_ref(&dir)), 0);
        fs::write(dir.join("b.bin"), b"\0/Users/someone/x\0").unwrap();
        assert_eq!(failures(std::slice::from_ref(&dir)), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zero_byte_file_is_scanned_and_clean() {
        let dir = scratch("zero");
        fs::write(dir.join("empty"), b"").unwrap();
        assert_eq!(failures(&[dir.join("empty")]), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_symlink_target_is_scanned_not_followed() {
        let dir = scratch("link");
        fs::write(dir.join("real"), b"clean").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/Users/someone/elsewhere", dir.join("link")).unwrap();
            assert_eq!(failures(std::slice::from_ref(&dir)), 1);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    fn zip_of(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        // A minimal zip writer: stored or deflated entries, a central directory, an end record.
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, body, deflate) in entries {
            let packed = if *deflate {
                let mut enc =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                enc.write_all(body).unwrap();
                enc.finish().unwrap()
            } else {
                body.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend([b'P', b'K', 3, 4, 20, 0, 0, 0]);
            out.extend(method.to_le_bytes());
            out.extend([0u8; 8]);
            out.extend((packed.len() as u32).to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend([0, 0]);
            out.extend(name.as_bytes());
            out.extend(&packed);
            central.extend([b'P', b'K', 1, 2, 20, 0, 20, 0, 0, 0]);
            central.extend(method.to_le_bytes());
            central.extend([0u8; 8]);
            central.extend((packed.len() as u32).to_le_bytes());
            central.extend((body.len() as u32).to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend([0u8; 12]);
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend(&central);
        out.extend([b'P', b'K', 5, 6, 0, 0, 0, 0]);
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(cd_offset.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_path_inside_a_stored_or_deflated_zip_entry_is_found() {
        let dir = scratch("zip");
        let clean = zip_of(&[("a.txt", b"fine", false), ("lib/x.so", b"also fine", true)]);
        fs::write(dir.join("clean.apk"), &clean).unwrap();
        assert_eq!(failures(&[dir.join("clean.apk")]), 0);
        for deflate in [false, true] {
            let bad = zip_of(&[
                ("a.txt", b"fine", false),
                ("lib/x.so", b"\0\0/Users/someone/.cargo/x.rs\0", deflate),
            ]);
            fs::write(dir.join("bad.apk"), &bad).unwrap();
            assert_eq!(failures(&[dir.join("bad.apk")]), 1, "deflate {deflate}");
        }
        fs::write(dir.join("cut.apk"), &clean[..clean.len() - 10]).unwrap();
        assert_eq!(
            failures(&[dir.join("cut.apk")]),
            1,
            "a cut zip is a failure"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    fn tar_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, body) in entries {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
            h[156] = b'0';
            h[257..262].copy_from_slice(b"ustar");
            out.extend(h);
            out.extend(*body);
            out.extend(vec![0u8; body.len().div_ceil(512) * 512 - body.len()]);
        }
        out.extend([0u8; 1024]);
        out
    }

    #[test]
    fn a_path_inside_a_tar_gz_is_found_and_a_clean_one_passes() {
        let dir = scratch("tar");
        let gz = |bytes: &[u8]| {
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(bytes).unwrap();
            enc.finish().unwrap()
        };
        fs::write(
            dir.join("ok.tar.gz"),
            gz(&tar_of(&[("p/bin/x", b"fine"), ("p/LICENSE", b"MIT")])),
        )
        .unwrap();
        assert_eq!(failures(&[dir.join("ok.tar.gz")]), 0);
        fs::write(
            dir.join("bad.tar.gz"),
            gz(&tar_of(&[("p/bin/x", b"..\0/Users/someone/.cargo/y.rs\0")])),
        )
        .unwrap();
        assert_eq!(failures(&[dir.join("bad.tar.gz")]), 1);
        // A zip inside a tar is opened too.
        let inner = zip_of(&[("a", b"/Users/someone/x", false)]);
        fs::write(
            dir.join("nest.tar.gz"),
            gz(&tar_of(&[("p/app.zip", &inner)])),
        )
        .unwrap();
        assert!(failures(&[dir.join("nest.tar.gz")]) >= 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_container_it_cannot_open_is_a_failure_not_a_pass() {
        let dir = scratch("opaque");
        for name in ["x.AppImage", "x.dmg", "x.flatpak", "x.tar.xz"] {
            fs::write(dir.join(name), b"clean bytes").unwrap();
            assert_eq!(failures(&[dir.join(name)]), 1, "{name}");
        }
        fs::write(dir.join("by-magic"), [0x28, 0xB5, 0x2F, 0xFD, 1, 2, 3]).unwrap();
        assert_eq!(failures(&[dir.join("by-magic")]), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_run_needs_a_value_for_deny_and_knows_its_options() {
        assert!(run(&["--deny".to_string()]).is_err());
        assert!(run(&["--nope".to_string()]).is_err());
        assert!(run(&[]).is_err());
    }

    #[test]
    fn the_squashfs_offset_comes_from_the_elf_section_table() {
        let mut elf = vec![0u8; 64];
        elf[..5].copy_from_slice(b"\x7fELF\x02");
        elf[5] = 1;
        elf[0x28..0x30].copy_from_slice(&1000u64.to_le_bytes());
        elf[0x3A..0x3C].copy_from_slice(&64u16.to_le_bytes());
        elf[0x3C..0x3E].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(squashfs_offset(&elf), Some(1000 + 64 * 3));
        assert_eq!(squashfs_offset(b"#!/bin/sh"), None);
        assert_eq!(squashfs_offset(&[]), None);
    }

    fn have(tool: &str) -> bool {
        Command::new(tool).arg("-version").output().is_ok()
            || Command::new(tool).arg("--version").output().is_ok()
    }

    #[test]
    fn an_appimage_is_unpacked_and_its_files_scanned() {
        if !have("mksquashfs") || !have("unsquashfs") {
            eprintln!("skipped: squashfs-tools is not installed");
            return;
        }
        let dir = scratch("appimage");
        for (name, body, bad) in [
            ("clean", "fine", false),
            ("planted", "x /Users/someone/.cargo/y.rs x", true),
        ] {
            let src = dir.join(format!("src-{name}/usr/bin"));
            fs::create_dir_all(&src).unwrap();
            fs::write(src.join("app"), body).unwrap();
            let sq = dir.join(format!("{name}.squashfs"));
            let made = Command::new("mksquashfs")
                .arg(dir.join(format!("src-{name}")))
                .arg(&sq)
                .args(["-no-progress", "-noappend", "-comp", "gzip"])
                .output()
                .unwrap();
            assert!(made.status.success(), "mksquashfs failed");
            let mut elf = vec![0u8; 64];
            elf[..5].copy_from_slice(b"\x7fELF\x02");
            elf[5] = 1;
            elf[0x28..0x30].copy_from_slice(&64u64.to_le_bytes());
            elf[0x3A..0x3C].copy_from_slice(&64u16.to_le_bytes());
            elf.extend(fs::read(&sq).unwrap());
            let image = dir.join(format!("{name}.AppImage"));
            fs::write(&image, elf).unwrap();
            assert_eq!(failures(&[image]), usize::from(bad), "{name}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_appimage_that_is_not_one_and_a_delta_fail_with_a_reason() {
        let dir = scratch("notappimage");
        fs::write(dir.join("x.AppImage"), b"not an elf").unwrap();
        assert_eq!(failures(&[dir.join("x.AppImage")]), 1);
        fs::write(dir.join("x.delta"), b"clean looking bytes").unwrap();
        assert_eq!(failures(&[dir.join("x.delta")]), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_disk_image_is_mounted_and_its_files_scanned() {
        let dir = scratch("dmg");
        for (name, body, bad) in [
            ("clean", "fine", false),
            ("planted", "x /Users/someone/.cargo/y.rs x", true),
        ] {
            let src = dir.join(format!("src-{name}"));
            fs::create_dir_all(&src).unwrap();
            fs::write(src.join("app"), body).unwrap();
            let image = dir.join(format!("{name}.dmg"));
            // Not `hdiutil create -srcfolder`: that mounts a volume to copy into, which macOS can refuse
            // and which takes up to a minute on a busy machine. This writes the image directly.
            let made = Command::new("hdiutil")
                .args(["makehybrid", "-hfs", "-hfs-volume-name", "bp", "-o"])
                .arg(&image)
                .arg(&src)
                .output()
                .unwrap();
            assert!(
                made.status.success(),
                "hdiutil makehybrid failed: {}",
                String::from_utf8_lossy(&made.stderr)
            );
            assert_eq!(failures(&[image]), usize::from(bad), "{name}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
