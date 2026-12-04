//! Reading and stamping a vault's data format epoch through the [`Vault`] port.
//!
//! The rules are in [`delu_annot::Support`]; this module only does the I/O.

use delu_annot::{Access, Channel, FORMAT_PATH, Support};
use delu_ports::{PortError, Vault, VaultPath};

use crate::Error;

fn format_path() -> Result<VaultPath, Error> {
    Ok(VaultPath::new(FORMAT_PATH)?)
}

async fn read_format<V: Vault>(vault: &V) -> Result<Option<String>, Error> {
    match vault.read(&format_path()?).await {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(PortError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// What `support` may do with `vault`: read the epoch in `.delu/format.json` (a missing file is
/// epoch 1) and compare it with what the build reads.
///
/// When the answer is [`Access::ReadOnly`], write nothing to the vault's sidecars.
///
/// # Errors
/// [`Error::Port`] when the file exists but cannot be read.
///
/// ```
/// use delu_core::{vault_access, Access, Support};
/// use delu_ports::MemoryVault;
/// use futures::executor::block_on;
///
/// let vault = MemoryVault::new();
/// assert_eq!(block_on(vault_access(&vault, &Support::CURRENT))?, Access::ReadWrite);
/// vault.put(".delu/format.json", r#"{"epoch": 2}"#)?;
/// assert!(block_on(vault_access(&vault, &Support::CURRENT))?.is_read_only());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub async fn vault_access<V: Vault>(vault: &V, support: &Support) -> Result<Access, Error> {
    let text = read_format(vault).await?;
    Ok(support.access(text.as_deref()))
}

/// Writes `.delu/format.json` when the vault has none, with the epoch `support` writes on `channel`.
/// Returns whether it wrote. An existing file is never touched, and nothing is written to a
/// read-only vault.
///
/// # Errors
/// [`Error::Port`] when the file cannot be read or written.
pub async fn stamp_vault<V: Vault>(
    vault: &V,
    support: &Support,
    channel: Channel,
) -> Result<bool, Error> {
    let existing = read_format(vault).await?;
    if support.access(existing.as_deref()).is_read_only() {
        return Ok(false);
    }
    let Some(text) = support.stamp(existing.as_deref(), channel) else {
        return Ok(false);
    };
    vault.write(&format_path()?, text.as_bytes()).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_annot::Epoch;
    use delu_ports::MemoryVault;
    use futures::executor::block_on;

    fn e(n: u32) -> Epoch {
        Epoch::new(n).expect("nonzero")
    }

    #[test]
    fn missing_and_current_vaults_are_writable() {
        let v = MemoryVault::new();
        assert_eq!(
            block_on(vault_access(&v, &Support::CURRENT)).expect("access"),
            Access::ReadWrite
        );
        v.put(FORMAT_PATH, r#"{"epoch":1}"#).expect("put");
        assert_eq!(
            block_on(vault_access(&v, &Support::CURRENT)).expect("access"),
            Access::ReadWrite
        );
    }

    #[test]
    fn a_fake_epoch_two_vault_is_read_only_for_this_build() {
        let v = MemoryVault::new();
        v.put(FORMAT_PATH, r#"{"epoch":2}"#).expect("put");
        let a = block_on(vault_access(&v, &Support::CURRENT)).expect("access");
        assert_eq!(
            a,
            Access::ReadOnly {
                found: Some(e(2)),
                supported: e(1)
            }
        );
        assert!(a.notice().is_some());
        // ...and nothing is stamped into it.
        assert!(!block_on(stamp_vault(&v, &Support::CURRENT, Channel::Stable)).expect("stamp"));
        assert_eq!(
            block_on(v.read(&format_path().expect("path"))).expect("read"),
            br#"{"epoch":2}"#
        );
    }

    #[test]
    fn a_garbled_file_is_read_only_not_an_error() {
        let v = MemoryVault::new();
        v.put(FORMAT_PATH, "{ half a fi").expect("put");
        assert!(
            block_on(vault_access(&v, &Support::CURRENT))
                .expect("access")
                .is_read_only()
        );
    }

    #[test]
    fn stamping_fills_a_missing_file_once() {
        let v = MemoryVault::new();
        assert!(block_on(stamp_vault(&v, &Support::CURRENT, Channel::Stable)).expect("stamp"));
        assert_eq!(
            block_on(v.read(&format_path().expect("path"))).expect("read"),
            b"{\"epoch\":1}\n"
        );
        assert!(!block_on(stamp_vault(&v, &Support::CURRENT, Channel::Stable)).expect("stamp"));
    }

    #[test]
    fn a_prerelease_stamps_the_stable_epoch() {
        let support = Support::new(e(2), e(2), e(1)).expect("valid");
        let v = MemoryVault::new();
        assert!(block_on(stamp_vault(&v, &support, Channel::Prerelease)).expect("stamp"));
        assert_eq!(
            block_on(v.read(&format_path().expect("path"))).expect("read"),
            b"{\"epoch\":1}\n"
        );
        let w = MemoryVault::new();
        assert!(block_on(stamp_vault(&w, &support, Channel::Stable)).expect("stamp"));
        assert_eq!(
            block_on(w.read(&format_path().expect("path"))).expect("read"),
            b"{\"epoch\":2}\n"
        );
    }
}
