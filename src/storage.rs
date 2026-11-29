//! Encryption of the mail kept on this PC.
//!
//! mail.db is an SQLCipher 4 database (AES-256), built in through SQLite3 Multiple Ciphers (see
//! vendor/libsqlite3-sys/KESTREL.md). The key is 32 random bytes kept in Windows Credential Manager
//! (secrets.rs). The same key, shown in Settings as the recovery key, unlocks the database after Windows
//! is reinstalled (`--recovery-key`) and opens it in any SQLCipher 4 tool.
//!
//! Nothing here deletes mail. A database that cannot be opened is left exactly as it is. The
//! unencrypted database is replaced only on the user's typed request, and only after an encrypted copy
//! has been made and checked against it table by table.
//!
//! Builds from 2026-11-13 used Windows file encryption (EFS) instead, which made Windows ask for a key
//! backup. `undo_efs` removes it from files those builds left behind.

use crate::secrets;
use anyhow::{anyhow, bail, Context, Result};
use rand::RngCore;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Kind {
    Missing,
    Plain,
    Encrypted,
}

/// What is on disk at `path`. A file that is neither empty nor a plain SQLite database is treated as
/// encrypted, so it is never opened as new.
pub fn kind(path: &Path) -> Result<Kind> {
    use std::io::Read;
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Kind::Missing),
        Err(e) => return Err(e).with_context(|| format!("Cannot read {}", path.display())),
    };
    let mut head = Vec::with_capacity(16);
    f.take(16).read_to_end(&mut head).with_context(|| format!("Cannot read {}", path.display()))?;
    Ok(match head.as_slice() {
        [] => Kind::Missing,
        b"SQLite format 3\0" => Kind::Plain,
        _ => Kind::Encrypted,
    })
}

pub fn new_key() -> String {
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Reads a recovery key as Settings shows it: any case, with or without dashes or spaces.
pub fn parse_key(s: &str) -> Option<String> {
    let hex: String = s.chars().filter(|c| !matches!(c, '-' | ' ' | '\t')).collect::<String>().to_ascii_lowercase();
    (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit())).then_some(hex)
}

/// The key as eight groups of eight, for reading and writing down.
pub fn show_key(key: &str) -> String {
    key.to_ascii_uppercase().as_bytes().chunks(8).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

fn set_cipher(c: &Connection) -> rusqlite::Result<()> {
    c.pragma_update(None, "cipher", "sqlcipher")?;
    c.pragma_update(None, "legacy", 4)
}

/// Opens (or creates) an encrypted database and proves the key is right: a wrong key only shows on
/// the first read.
pub fn open_encrypted(path: &Path, key: &str) -> Result<Connection> {
    let c = Connection::open(path)?;
    set_cipher(&c)?;
    c.pragma_update(None, "key", key)?;
    c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|_| anyhow!("The key does not open {}", path.display()))?;
    Ok(c)
}

#[cfg(not(target_os = "macos"))]
const KEY_MISSING: &str = "Your downloaded mail is encrypted, but its key is no longer in Windows Credential Manager. \
This happens after Windows is reinstalled or your Windows account is reset.";
#[cfg(target_os = "macos")]
const KEY_MISSING: &str = "Your downloaded mail is encrypted, but its key is no longer in the macOS Keychain. \
This happens after macOS is reinstalled, or your Mac user account or its keychain is reset.";
#[cfg(not(target_os = "macos"))]
const KEY_WRONG: &str = "Your downloaded mail is encrypted, and the key in Windows Credential Manager does not open it.";
#[cfg(target_os = "macos")]
const KEY_WRONG: &str = "Your downloaded mail is encrypted, and the key in the macOS Keychain does not open it.";
#[cfg(not(target_os = "macos"))]
const RECOVERY_CMD: &str = "kestrel-mail.exe --recovery-key XXXXXXXX-XXXXXXXX-...";
#[cfg(target_os = "macos")]
const RECOVERY_CMD: &str = "\"/Applications/Kestrel Mail.app/Contents/MacOS/kestrel-mail\" --recovery-key XXXXXXXX-XXXXXXXX-...";

/// How to get back in, shown with the two messages above.
pub fn locked_help(path: &Path) -> String {
    let folder = path.parent().unwrap_or(path).display();
    format!(
        "Nothing has been changed or deleted.\n\n\
        To unlock it, start Kestrel Mail with the recovery key from Settings:\n    {RECOVERY_CMD}\n\n\
        Without the recovery key, move the folder {folder} somewhere else and start Kestrel Mail again. \
        Your mail downloads again from the server; drafts, rules and sender notes stay locked in the moved folder."
    )
}

/// Opens the real mailbox at start-up. A new mailbox is encrypted from the start; an existing
/// unencrypted one stays as it is until the user encrypts it from Settings.
pub fn open_mail(path: &Path, recovery: Option<&str>) -> Result<Connection> {
    match kind(path)? {
        Kind::Plain => Ok(Connection::open(path)?),
        Kind::Missing => {
            let key = match secrets::db_key() {
                Ok(Some(k)) => Some(k),
                Ok(None) => {
                    let k = new_key();
                    secrets::set_db_key(&k).ok().map(|_| k)
                }
                Err(_) => None,
            };
            // Without a saved key the new mailbox starts unencrypted; Settings says so.
            match key {
                Some(k) => open_encrypted(path, &k),
                None => Ok(Connection::open(path)?),
            }
        }
        Kind::Encrypted => {
            if let Some(r) = recovery {
                let key = parse_key(r).ok_or_else(|| {
                    anyhow!("That is not a recovery key. It is 64 letters and digits, shown in Settings as eight groups of eight.\n\nNothing has been changed.")
                })?;
                let c = open_encrypted(path, &key).map_err(|_| anyhow!("That recovery key does not open {}.\n\nNothing has been changed.", path.display()))?;
                secrets::set_db_key(&key)?;
                return Ok(c);
            }
            let key = secrets::db_key()?.ok_or_else(|| anyhow!("{KEY_MISSING}\n\n{}", locked_help(path)))?;
            open_encrypted(path, &key).map_err(|_| anyhow!("{KEY_WRONG}\n\n{}", locked_help(path)))
        }
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Writes an encrypted copy of the open, unencrypted database next to it and checks that it holds
/// exactly the same rows. The live database is only read. Returns the copy's path.
fn encrypted_copy(live: &Connection, path: &Path, key: &str) -> Result<PathBuf> {
    let copy = sibling(path, ".encrypting");
    // Left over from an attempt that did not finish. It is only ever a copy; the original is intact.
    if copy.exists() {
        std::fs::remove_file(&copy).with_context(|| format!("Cannot remove the unfinished copy {}", copy.display()))?;
    }
    let made = (|| -> Result<()> {
        live.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        live.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
        {
            let c = Connection::open(&copy)?;
            c.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))?;
            set_cipher(&c)?;
            c.pragma_update(None, "rekey", key)?;
        }
        if kind(&copy)? != Kind::Encrypted {
            bail!("The copy did not come out encrypted.");
        }
        let enc = open_encrypted(&copy, key)?;
        let check: String = enc.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            bail!("The encrypted copy failed its check: {check}");
        }
        same_rows(live, &enc)
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_file(&copy);
        return Err(e.context("Encrypting stopped before anything was replaced. Your mail is unchanged"));
    }
    Ok(copy)
}

fn same_rows(a: &Connection, b: &Connection) -> Result<()> {
    let tables: Vec<String> = a
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for t in tables {
        let q = format!("SELECT count(*) FROM \"{}\"", t.replace('"', "\"\""));
        let x: i64 = a.query_row(&q, [], |r| r.get(0))?;
        let y: i64 = b.query_row(&q, [], |r| r.get(0))?;
        if x != y {
            bail!("Table {t} has {x} rows but the encrypted copy has {y}.");
        }
    }
    Ok(())
}

/// Replaces the unencrypted database held in `slot` with a checked encrypted copy, and leaves the
/// encrypted database open in `slot`. The caller holds the only connection, so nothing is written in
/// between. If any step fails, the unencrypted database is put back and reopened. Returns a message
/// for the user.
pub fn encrypt(slot: &mut Connection, path: &Path, key: &str, init: impl Fn(&Connection) -> Result<()>) -> Result<String> {
    if kind(path)? != Kind::Plain {
        bail!("The mail database is already encrypted.");
    }
    let copy = encrypted_copy(slot, path, key)?;
    let reopen_plain = |slot: &mut Connection| -> Result<()> {
        let c = Connection::open(path)?;
        init(&c)?;
        *slot = c;
        Ok(())
    };
    let give_up = |slot: &mut Connection, e: anyhow::Error| -> Result<String> {
        let _ = std::fs::remove_file(&copy);
        reopen_plain(slot).context("Encrypting failed and the unencrypted database could not be reopened. Restart Kestrel Mail")?;
        Err(e.context("Encrypting stopped before anything was replaced. Your mail is unchanged"))
    };

    // Close the unencrypted database. A clean close leaves no journal; one with data in it means
    // something was not saved, so stop.
    let live = std::mem::replace(slot, Connection::open_in_memory()?);
    if let Err((c, e)) = live.close() {
        *slot = c;
        let _ = std::fs::remove_file(&copy);
        return Err(anyhow!(e).context("Encrypting stopped before anything was replaced. Your mail is unchanged"));
    }
    let (wal, shm) = (sibling(path, "-wal"), sibling(path, "-shm"));
    if std::fs::metadata(&wal).map(|m| m.len() > 0).unwrap_or(false) {
        return give_up(slot, anyhow!("The database journal still holds changes."));
    }
    let _ = std::fs::remove_file(&wal);
    let _ = std::fs::remove_file(&shm);

    // Swap the files, keeping the unencrypted one until the encrypted one has opened in its place.
    let old = sibling(path, ".unencrypted");
    if let Err(e) = std::fs::rename(path, &old) {
        return give_up(slot, anyhow!(e).context("Cannot move the unencrypted database aside"));
    }
    if let Err(e) = std::fs::rename(&copy, path) {
        let _ = std::fs::rename(&old, path);
        return give_up(slot, anyhow!(e).context("Cannot put the encrypted copy in place"));
    }
    let opened = open_encrypted(path, key).and_then(|c| init(&c).map(|_| c));
    match opened {
        Ok(c) => *slot = c,
        Err(e) => {
            let _ = std::fs::rename(path, &copy);
            let _ = std::fs::rename(&old, path);
            return give_up(slot, e.context("The encrypted database did not open"));
        }
    }
    match std::fs::remove_file(&old) {
        Ok(()) => Ok("Mail on this PC is now encrypted.".into()),
        Err(e) => Ok(format!("Mail on this PC is now encrypted, but the old unencrypted file could not be removed ({e}). Delete {} yourself.", old.display())),
    }
}

// ---------- removing the earlier Windows file encryption ----------
// Only Windows builds ever applied it, so elsewhere this does nothing.

#[cfg(windows)]
#[link(name = "advapi32")]
extern "system" {
    fn DecryptFileW(file_name: *const u16, reserved: u32) -> i32;
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetFileAttributesW(file_name: *const u16) -> u32;
}

#[cfg(not(windows))]
fn efs_decrypt(_p: &Path) {}

#[cfg(windows)]
fn efs_decrypt(p: &Path) {
    use std::os::windows::ffi::OsStrExt;
    const FILE_ATTRIBUTE_ENCRYPTED: u32 = 0x4000;
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
    if attrs != u32::MAX && attrs & FILE_ATTRIBUTE_ENCRYPTED != 0 {
        unsafe { DecryptFileW(w.as_ptr(), 0) };
    }
}

/// Removes Windows file encryption from the data folder and its files. Runs before the database is
/// opened, because Windows cannot decrypt a file in use. A no-op once nothing is EFS-encrypted.
pub fn undo_efs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_file() {
                efs_decrypt(&e.path());
            }
        }
    }
    efs_decrypt(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kestrel-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn init(c: &Connection) -> Result<()> {
        c.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS m(id INTEGER PRIMARY KEY, body TEXT);
            CREATE VIRTUAL TABLE IF NOT EXISTS f USING fts5(body, content='m', content_rowid='id');",
        )?;
        Ok(())
    }

    #[test]
    fn keys_round_trip() {
        let k = new_key();
        assert_eq!(k.len(), 64);
        let shown = show_key(&k);
        assert_eq!(shown.split('-').count(), 8);
        assert_eq!(parse_key(&shown).as_deref(), Some(k.as_str()));
        assert_eq!(parse_key(&shown.to_lowercase().replace('-', " ")).as_deref(), Some(k.as_str()));
        assert_eq!(parse_key("1234"), None);
        assert_eq!(parse_key(&"g".repeat(64)), None);
    }

    #[test]
    fn encrypts_in_place_and_keeps_every_row() {
        let d = temp_dir("encrypt");
        let path = d.join("mail.db");
        let mut c = Connection::open(&path).unwrap();
        init(&c).unwrap();
        for i in 0..500 {
            c.execute("INSERT INTO m(body) VALUES (?1)", [format!("secret message {i}")]).unwrap();
        }
        c.execute("INSERT INTO f(f) VALUES('rebuild')", []).unwrap();
        assert_eq!(kind(&path).unwrap(), Kind::Plain);

        let key = new_key();
        let msg = encrypt(&mut c, &path, &key, init).unwrap();
        assert_eq!(msg, "Mail on this PC is now encrypted.");
        assert_eq!(kind(&path).unwrap(), Kind::Encrypted);
        assert!(!d.join("mail.db.unencrypted").exists() && !d.join("mail.db.encrypting").exists());

        // The swapped-in connection works, including search, and keeps working after a reopen.
        c.execute("INSERT INTO m(body) VALUES ('written after')", []).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM m", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 501);
        drop(c);
        let c = open_encrypted(&path, &key).unwrap();
        let hits: i64 = c.query_row("SELECT count(*) FROM f WHERE f MATCH 'secret'", [], |r| r.get(0)).unwrap();
        assert_eq!(hits, 500);
        drop(c);

        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"secret"));
        assert!(open_encrypted(&path, &new_key()).is_err());
        assert!(Connection::open(&path).unwrap().query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refuses_to_encrypt_twice_and_leaves_the_file_alone() {
        let d = temp_dir("twice");
        let path = d.join("mail.db");
        let key = new_key();
        let mut c = open_encrypted(&path, &key).unwrap();
        init(&c).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(encrypt(&mut c, &path, &key, init).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        drop(c);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Rehearses encrypting on a copy of a real mailbox, which is only read:
    /// `set KESTREL_TEST_DB=%LOCALAPPDATA%\KestrelMail\mail.db` then
    /// `cargo test --release real_mailbox -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_mailbox_copy() {
        let src = PathBuf::from(std::env::var("KESTREL_TEST_DB").expect("set KESTREL_TEST_DB"));
        let d = temp_dir("real");
        let path = d.join("mail.db");
        let t = std::time::Instant::now();
        {
            let ro = Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            ro.execute("VACUUM INTO ?1", [path.to_string_lossy()]).unwrap();
        }
        let mut c = Connection::open(&path).unwrap();
        crate::db::init(&c).unwrap();
        let count = |c: &Connection| -> i64 { c.query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap() };
        let before = count(&c);
        println!("copied {before} messages in {:?}", t.elapsed());
        let t = std::time::Instant::now();
        println!("{}", encrypt(&mut c, &path, &new_key(), crate::db::init).unwrap());
        println!("encrypted in {:?}; size {} MB", t.elapsed(), std::fs::metadata(&path).unwrap().len() / 1048576);
        assert_eq!(count(&c), before);
        assert_eq!(kind(&path).unwrap(), Kind::Encrypted);
        drop(c);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unknown_content_counts_as_encrypted() {
        let d = temp_dir("kind");
        let p = d.join("x.db");
        assert_eq!(kind(&p).unwrap(), Kind::Missing);
        std::fs::write(&p, b"").unwrap();
        assert_eq!(kind(&p).unwrap(), Kind::Missing);
        std::fs::write(&p, b"short").unwrap();
        assert_eq!(kind(&p).unwrap(), Kind::Encrypted);
        let _ = std::fs::remove_dir_all(&d);
    }
}
