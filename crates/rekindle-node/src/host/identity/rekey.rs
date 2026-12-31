//! Finishing a replacement of the identity vault's master key.
//!
//! Taking a factor away gives the vault a new master key
//! (`rekindle_vault::VaultStore::revoke_factor`). Two more things hang on the old
//! one: this device's vault, whose key anyone inside the identity vault could
//! read, and the identity's database, whose key is derived from the master
//! key. This is the one place that moves both and then tells the vault it is
//! done. The request that takes a key away calls it, and so does an unlock
//! that finds the change was interrupted; every step can be done twice.

use rekindle_db::paths::DataRoot;
use zeroize::Zeroizing;

use super::{IdentityError, Stores};

/// Move what hangs on the replaced master key to the new one, over the stores
/// installed for `public_key`. `database_key` is `AppDbKey::moving_to`: with
/// `None` no change is under way, and this does nothing.
///
/// # Errors
/// A store was not written. The caller locks the identity: nothing is used
/// half moved, and the next unlock goes on from here.
pub(crate) async fn finish(
    root: &DataRoot,
    stores: &Stores<'_>,
    public_key: &str,
    database_key: Option<Zeroizing<[u8; 32]>>,
) -> Result<(), IdentityError> {
    let Some(database_key) = database_key else {
        return Ok(());
    };
    let locked = || IdentityError::Storage("no identity is unlocked".into());
    {
        let vault = stores.vault.lock();
        let mut device = stores.device_vault.lock();
        rekindle_vault::device::rekey(
            vault.as_ref().ok_or_else(locked)?,
            device.as_mut().ok_or_else(locked)?,
        )?;
    }
    let db = stores.db.current().map_err(|_| locked())?;
    db.rekey(&root.identity_db(public_key), database_key)
        .await?;
    drop(db);
    stores.vault.lock().as_ref().ok_or_else(locked)?.settle()?;
    tracing::info!("the identity's keys were replaced");
    Ok(())
}

#[cfg(test)]
#[path = "rekey_tests.rs"]
mod tests;
