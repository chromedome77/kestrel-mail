//! Passwords and OAuth tokens live in Windows Credential Manager (the macOS Keychain on a Mac), never in
//! the database or on disk.
//! Long values (Microsoft refresh tokens) are split because one credential holds about 2.5 KB.

use anyhow::{anyhow, Result};

const SERVICE: &str = "KestrelMail";
/// Where secrets are kept, as named in messages.
pub const VAULT: &str = if cfg!(target_os = "macos") { "the macOS Keychain" } else { "Windows Credential Manager" };
const CHUNK: usize = 1000;
const MAX_CHUNKS: usize = 12;

fn entry(account_id: i64, kind: &str, part: usize) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("account-{account_id}-{kind}-{part}")).map_err(|e| anyhow!("{VAULT}: {e}"))
}

pub fn set(account_id: i64, kind: &str, value: &str) -> Result<()> {
    delete(account_id, kind);
    let chars: Vec<char> = value.chars().collect();
    if chars.len() > CHUNK * MAX_CHUNKS {
        return Err(anyhow!("Secret is too long to store"));
    }
    for (i, piece) in chars.chunks(CHUNK).enumerate() {
        let s: String = piece.iter().collect();
        entry(account_id, kind, i)?.set_password(&s).map_err(|e| anyhow!("Could not save to {VAULT}: {e}"))?;
    }
    Ok(())
}

pub fn get(account_id: i64, kind: &str) -> Result<String> {
    let mut out = String::new();
    for i in 0..MAX_CHUNKS {
        match entry(account_id, kind, i)?.get_password() {
            Ok(p) => out.push_str(&p),
            Err(keyring::Error::NoEntry) => break,
            Err(e) => return Err(anyhow!("Could not read from {VAULT}: {e}")),
        }
    }
    if out.is_empty() {
        return Err(anyhow!("No saved sign-in for this account. Remove the account and add it again."));
    }
    Ok(out)
}

pub fn delete(account_id: i64, kind: &str) {
    for i in 0..MAX_CHUNKS {
        if let Ok(e) = entry(account_id, kind, i) {
            if e.delete_credential().is_err() {
                break;
            }
        }
    }
}

fn db_key_entry() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, "database-key").map_err(|e| anyhow!("{VAULT}: {e}"))
}

/// The key that encrypts mail.db (see storage.rs). `None` when none has been saved.
pub fn db_key() -> Result<Option<String>> {
    match db_key_entry()?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(anyhow!("Could not read the mail database key from {VAULT}: {e}")),
    }
}

/// Saves the database key and reads it back, so the key is known to be stored before it is used.
pub fn set_db_key(key: &str) -> Result<()> {
    db_key_entry()?.set_password(key).map_err(|e| anyhow!("Could not save the mail database key to {VAULT}: {e}"))?;
    match db_key()? {
        Some(k) if k == key => Ok(()),
        _ => Err(anyhow!("The mail database key did not read back from {VAULT}.")),
    }
}

pub fn delete_all(account_id: i64) {
    for kind in ["password", "refresh", "client_secret"] {
        delete(account_id, kind);
    }
}
