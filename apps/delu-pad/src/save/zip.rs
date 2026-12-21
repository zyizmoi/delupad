//! A zip file written from a folder: the one file Android's save screen can make for a note and
//! its pictures and attachments (see [`super::ONE_FILE`]). Entries are stored, not compressed:
//! pictures and most attachments are compressed already, and the Markdown beside them is small.
//! Entry times are the zip epoch (1 Jan 1980), so the same folder always gives the same bytes.
//! Only the baseline format is written (no Zip64): up to 65 535 entries and 4 GiB in all.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// 1 Jan 1980, the earliest date the format holds: (0 << 9) | (1 << 5) | 1.
const EPOCH_DATE: u16 = 0x21;
/// Bit 11: names are UTF-8.
const UTF8_NAMES: u16 = 0x0800;
/// Made on Unix (3) by format 2.0, so `unzip` reads the file mode below.
const MADE_BY: u16 = (3 << 8) | 20;
/// A plain file, rw-r--r--, in the high half of the external attributes.
const FILE_MODE: u32 = 0o100_644 << 16;

/// CRC-32 (IEEE 802.3, the zip checksum) of `bytes`.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// Every file under `dir`, at any depth, as (path relative to `dir` with `/`, full path), in name order.
fn files_under(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
        let mut entries = Vec::new();
        for entry in
            delu_doc::vfs::read_dir(dir).with_context(|| format!("read {}", dir.display()))?
        {
            entries.push(entry?);
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = format!("{prefix}{name}");
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &format!("{rel}/"), out)?;
            } else {
                out.push((rel, entry.path()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out)?;
    Ok(out)
}

struct Entry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

/// Writes every file under `dir` to a new zip file at `to`, byte for byte.
///
/// # Errors
/// A file that cannot be read, or one more than the format holds.
pub(crate) fn zip_dir(dir: &Path, to: &Path) -> Result<()> {
    let files = files_under(dir)?;
    if files.len() > usize::from(u16::MAX) {
        bail!("{} files are more than a zip holds", files.len());
    }
    let mut out =
        std::io::BufWriter::new(delu_doc::vfs::File::create(to).context("create the zip")?);
    let mut at: u64 = 0;
    let mut entries = Vec::with_capacity(files.len());
    for (name, path) in files {
        let bytes =
            delu_doc::vfs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let (Ok(size), Ok(offset)) = (u32::try_from(bytes.len()), u32::try_from(at)) else {
            bail!("the zip would pass 4 GiB");
        };
        let name_len = u16::try_from(name.len()).context("a file name is too long")?;
        let crc = crc32(&bytes);
        out.write_all(&0x0403_4b50_u32.to_le_bytes())?; // local file header
        out.write_all(&20_u16.to_le_bytes())?; // needed to extract
        out.write_all(&UTF8_NAMES.to_le_bytes())?;
        out.write_all(&0_u16.to_le_bytes())?; // stored
        out.write_all(&0_u16.to_le_bytes())?; // time
        out.write_all(&EPOCH_DATE.to_le_bytes())?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?; // compressed
        out.write_all(&size.to_le_bytes())?; // uncompressed
        out.write_all(&name_len.to_le_bytes())?;
        out.write_all(&0_u16.to_le_bytes())?; // no extra field
        out.write_all(name.as_bytes())?;
        out.write_all(&bytes)?;
        at += 30 + u64::from(name_len) + u64::from(size);
        entries.push(Entry {
            name,
            crc,
            size,
            offset,
        });
    }
    let directory_at = u32::try_from(at).context("the zip would pass 4 GiB")?;
    let mut directory: u64 = 0;
    for e in &entries {
        let name_len = u16::try_from(e.name.len()).context("a file name is too long")?;
        out.write_all(&0x0201_4b50_u32.to_le_bytes())?; // central directory header
        out.write_all(&MADE_BY.to_le_bytes())?;
        out.write_all(&20_u16.to_le_bytes())?;
        out.write_all(&UTF8_NAMES.to_le_bytes())?;
        out.write_all(&0_u16.to_le_bytes())?; // stored
        out.write_all(&0_u16.to_le_bytes())?; // time
        out.write_all(&EPOCH_DATE.to_le_bytes())?;
        out.write_all(&e.crc.to_le_bytes())?;
        out.write_all(&e.size.to_le_bytes())?;
        out.write_all(&e.size.to_le_bytes())?;
        out.write_all(&name_len.to_le_bytes())?;
        out.write_all(&0_u16.to_le_bytes())?; // extra
        out.write_all(&0_u16.to_le_bytes())?; // comment
        out.write_all(&0_u16.to_le_bytes())?; // disk
        out.write_all(&0_u16.to_le_bytes())?; // internal attributes
        out.write_all(&FILE_MODE.to_le_bytes())?;
        out.write_all(&e.offset.to_le_bytes())?;
        out.write_all(e.name.as_bytes())?;
        directory += 46 + u64::from(name_len);
    }
    let count = u16::try_from(entries.len()).context("too many files")?;
    out.write_all(&0x0605_4b50_u32.to_le_bytes())?; // end of central directory
    out.write_all(&0_u16.to_le_bytes())?;
    out.write_all(&0_u16.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(
        &u32::try_from(directory)
            .context("the zip would pass 4 GiB")?
            .to_le_bytes(),
    )?;
    out.write_all(&directory_at.to_le_bytes())?;
    out.write_all(&0_u16.to_le_bytes())?; // no comment
    out.flush().context("write the zip")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
    }
    fn u32_at(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
    }

    /// Every entry of a zip written by `zip_dir`: name and bytes, read back by its central directory.
    fn entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = zip.len() - 22;
        assert_eq!(u32_at(zip, end), 0x0605_4b50);
        let (count, mut at) = (u16_at(zip, end + 10), u32_at(zip, end + 16));
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(u32_at(zip, at), 0x0201_4b50);
            let (crc, size, name_len) = (
                u32_at(zip, at + 16),
                u32_at(zip, at + 24),
                u16_at(zip, at + 28),
            );
            let local = u32_at(zip, at + 42);
            let name = String::from_utf8(zip[at + 46..at + 46 + name_len].to_vec()).unwrap();
            assert_eq!(u32_at(zip, local), 0x0403_4b50);
            let data = local + 30 + u16_at(zip, local + 26) + u16_at(zip, local + 28);
            let bytes = zip[data..data + size].to_vec();
            assert_eq!(crc32(&bytes) as usize, crc, "{name}");
            out.push((name, bytes));
            at += 46 + name_len;
        }
        out
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = delu_doc::vfs::temp_dir()
            .join(format!("delu-zip-{tag}-{}", delu_doc::vfs::process_id()));
        let _ = delu_doc::vfs::remove_dir_all(&dir);
        delu_doc::vfs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_checksum_is_the_zip_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_folder_comes_back_file_for_file_in_name_order() {
        let dir = scratch("tree");
        delu_doc::vfs::create_dir_all(dir.join("Note.assets")).unwrap();
        delu_doc::vfs::write(dir.join("Note.md"), "# Note\n\n![](Note.assets/a.png)\n").unwrap();
        delu_doc::vfs::write(dir.join("Note.assets/a.png"), [0_u8, 255, 7, 0, 1]).unwrap();
        delu_doc::vfs::write(dir.join("Note.assets/é 2.txt"), "").unwrap();
        let to = dir
            .join("..")
            .join(format!("delu-zip-tree-{}.zip", delu_doc::vfs::process_id()));
        zip_dir(&dir, &to).unwrap();
        let zip = delu_doc::vfs::read(&to).unwrap();
        assert_eq!(
            entries(&zip),
            vec![
                ("Note.assets/a.png".to_owned(), vec![0_u8, 255, 7, 0, 1]),
                ("Note.assets/é 2.txt".to_owned(), vec![]),
                (
                    "Note.md".to_owned(),
                    b"# Note\n\n![](Note.assets/a.png)\n".to_vec()
                ),
            ]
        );
        // The same folder gives the same bytes.
        let again = dir.join("..").join(format!(
            "delu-zip-tree-b-{}.zip",
            delu_doc::vfs::process_id()
        ));
        zip_dir(&dir, &again).unwrap();
        assert_eq!(delu_doc::vfs::read(&again).unwrap(), zip);
        let _ = delu_doc::vfs::remove_file(&to);
        let _ = delu_doc::vfs::remove_file(&again);
        let _ = delu_doc::vfs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_an_error_not_an_empty_zip() {
        let to = delu_doc::vfs::temp_dir()
            .join(format!("delu-zip-none-{}.zip", delu_doc::vfs::process_id()));
        assert!(zip_dir(Path::new("/definitely/not/here"), &to).is_err());
        let _ = delu_doc::vfs::remove_file(&to);
    }
}
