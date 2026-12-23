//! One-way exit from encrypted databases.
//!
//! Rememora 1.x encrypted its database with SQLCipher. Since 2.0 the database
//! is plain SQLite. This module only detects a database left over from 1.x and
//! converts it, for `rememora decrypt`. Nothing here can encrypt.

use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Shown wherever an encrypted database is refused.
pub const ENCRYPTED_DB_HELP: &str = "This database is encrypted. Rememora 2.0 and later store \
     memories in a plain SQLite file. Run `rememora decrypt` once to convert it; the encrypted \
     original is kept.";

/// Check whether a database file is encrypted by reading its header.
/// Plain SQLite files start with "SQLite format 3\0"; encrypted ones don't.
pub fn is_db_encrypted(path: &Path) -> bool {
    let mut header = [0u8; 16];
    match std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)) {
        Ok(()) => &header != SQLITE_MAGIC,
        // Missing, unreadable or shorter than a header (a fresh, empty file).
        Err(_) => false,
    }
}

/// Where 1.x kept the key: `key`, next to the database.
pub fn key_file_path(db_path: &Path) -> PathBuf {
    db_path.with_file_name("key")
}

/// Find the key of a 1.x database: `REMEMORA_KEY`, then the key file, then a
/// terminal prompt.
pub fn resolve_key(db_path: &Path) -> Result<String> {
    if let Some(key) = crate::db::nonblank(std::env::var("REMEMORA_KEY").ok()) {
        return Ok(key);
    }
    let file = key_file_path(db_path);
    if file.exists() {
        let raw = std::fs::read_to_string(&file)
            .with_context(|| format!("Failed to read key file at {}", file.display()))?;
        if let Some(key) = crate::db::nonblank(Some(raw)) {
            return Ok(key.trim().to_string());
        }
    }
    if !std::io::stdin().is_terminal() {
        bail!(
            "No encryption key found. Set REMEMORA_KEY, put the key in {}, or run \
             `rememora decrypt` in a terminal to type it.",
            file.display()
        );
    }
    let key = rpassword::prompt_password("Enter encryption key: ")
        .context("Failed to read the key from the terminal")?;
    crate::db::nonblank(Some(key)).context("Empty key provided")
}

/// Replace the encrypted database at `db_path` with a plain copy of itself.
/// Returns where the encrypted original was moved. On any error before the
/// final swap the original is still in place and usable.
pub fn decrypt_in_place(db_path: &Path, key: &str) -> Result<PathBuf> {
    #[cfg(feature = "embed-candle")]
    crate::db::register_vec_extension();

    let plain_path = free_sibling(db_path, ".decrypting")?;
    let result = export_plain(db_path, key, &plain_path);
    if result.is_err() {
        // Only the partial copy made by this call.
        let _ = std::fs::remove_file(&plain_path);
    }
    result?;

    let backup_path = free_sibling(db_path, ".encrypted.bak")?;
    std::fs::rename(db_path, &backup_path)
        .context("Failed to move the encrypted database aside")?;
    if let Err(e) = std::fs::rename(&plain_path, db_path) {
        // Put the original back rather than leave no database at all.
        std::fs::rename(&backup_path, db_path).with_context(|| {
            format!("Failed to restore the original; it is at {}", backup_path.display())
        })?;
        return Err(e).context("Failed to move the decrypted database into place");
    }
    Ok(backup_path)
}

fn export_plain(db_path: &Path, key: &str, plain_path: &Path) -> Result<()> {
    let conn = Connection::open(db_path).context("Failed to open the encrypted database")?;
    conn.pragma_update(None, "key", key)?;
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
        .context("Could not read the database with this key. Is it the right key?")?;

    // Leaving WAL needs every other connection closed and folds the WAL into
    // the main file, so no write can be lost in the swap.
    conn.busy_timeout(std::time::Duration::from_millis(0))?;
    let mode: String = conn
        .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
        .unwrap_or_else(|_| "busy".into());
    if !mode.eq_ignore_ascii_case("delete") {
        bail!(
            "Another process has the database open. Close other rememora processes \
             (MCP servers, agents, the desktop app) and retry."
        );
    }

    crate::db::create_private(plain_path)?;
    let target = plain_path.to_str().context("Database path is not valid UTF-8")?;
    conn.execute("ATTACH DATABASE ?1 AS plaintext KEY ''", [target])?;
    conn.query_row("SELECT sqlcipher_export('plaintext')", [], |_| Ok(()))?;
    conn.execute_batch("DETACH DATABASE plaintext;")?;

    let plain = Connection::open(plain_path)?;
    let copied: i64 = plain
        .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
        .context("The decrypted copy cannot be read")?;
    let integrity: String = plain.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if copied != rows || integrity != "ok" {
        bail!("The decrypted copy failed verification ({copied} of {rows} objects, integrity: {integrity})");
    }
    Ok(())
}

/// First unused `<db><suffix>`, `<db><suffix>.1`, ... so nothing is overwritten.
fn free_sibling(db_path: &Path, suffix: &str) -> Result<PathBuf> {
    let base = format!("{}{suffix}", db_path.file_name().unwrap_or_default().to_string_lossy());
    (0..1000)
        .map(|n| db_path.with_file_name(if n == 0 { base.clone() } else { format!("{base}.{n}") }))
        .find(|p| !p.exists())
        .with_context(|| format!("Could not find a free file name for {base}"))
}
