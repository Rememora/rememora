use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::path::Path;

const MIGRATION_001: &str = include_str!("migrations/001_initial.sql");
const MIGRATION_002: &str = include_str!("migrations/002_embeddings.sql");
const MIGRATION_003: &str = include_str!("migrations/003_curator.sql");
const MIGRATION_004: &str = include_str!("migrations/004_agent_invocations.sql");
const MIGRATION_005: &str = include_str!("migrations/005_hook_invocations.sql");
const MIGRATION_006: &str = include_str!("migrations/006_access_recency.sql");
const MIGRATION_007: &str = include_str!("migrations/007_worktree_provenance.sql");

/// The one statement of migration 006 that cannot be replayed.
///
/// SQLite has no `ADD COLUMN IF NOT EXISTS`, so running this twice fails with
/// "duplicate column name" — and because `migrate()` runs on every `open`, that
/// failure would wedge the database shut for good. It lives here, behind the
/// `column_exists` guard in `migrate()`, instead of in
/// `migrations/006_access_recency.sql` with the rest of the migration, which is
/// idempotent on its own and safe to re-run.
const MIGRATION_006_ADD_COLUMN: &str = "ALTER TABLE contexts ADD COLUMN last_accessed_at TEXT;";

/// The four non-replayable statements of migration 007, each guarded
/// independently in `migrate()`.
///
/// Same constraint as `MIGRATION_006_ADD_COLUMN`, but four columns across two
/// tables. They are listed as `(table, column)` pairs rather than one batch so
/// that a database left half-migrated — by an interrupted pre-transaction
/// build, or a restored file — gets each missing column added and each present
/// one skipped, instead of failing on the first duplicate and abandoning the
/// rest.
const MIGRATION_007_ADD_COLUMNS: &[(&str, &str)] = &[
    ("contexts", "worktree"),
    ("contexts", "branch"),
    ("sessions", "worktree"),
    ("sessions", "branch"),
];

/// Register sqlite-vec extension before opening connections.
/// Must be called before any Connection::open calls.
///
/// The transmute follows the sqlite-vec crate's own test pattern — there is no
/// safe wrapper. See: https://docs.rs/sqlite-vec/latest/sqlite_vec/
#[cfg(feature = "embed-candle")]
pub(crate) fn register_vec_extension() {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        // Clippy wants a type annotation but the target type is an opaque
        // sqlite3 callback. This is the canonical pattern from the sqlite-vec
        // crate's own tests — suppress the lint.
        #[allow(clippy::missing_transmute_annotations)]
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

/// Open the database, creating and migrating it as needed.
pub fn open(path: &Path) -> Result<Connection> {
    #[cfg(feature = "embed-candle")]
    register_vec_extension();

    if crate::crypto::is_db_encrypted(path) {
        anyhow::bail!("{}", crate::crypto::ENCRYPTED_DB_HELP);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory: {}", parent.display()))?;
    }
    if !path.exists() {
        create_private(path)?;
    }
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Create an empty file only the current user can read (mode 0600 on Unix).
/// SQLite gives the -wal and -shm files the same mode as the database. A file
/// that already exists is left as it is, so concurrent first opens are fine.
pub fn create_private(path: &Path) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    match opts.open(path) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            Err(e).with_context(|| format!("Failed to create {}", path.display()))
        }
        _ => Ok(()),
    }
}

pub fn open_memory() -> Result<Connection> {
    #[cfg(feature = "embed-candle")]
    register_vec_extension();

    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -64000;
         PRAGMA synchronous = NORMAL;",
    )?;
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )?;

    let applied_001: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '001_initial')",
        [],
        |row| row.get(0),
    )?;

    if !applied_001 {
        conn.execute_batch(MIGRATION_001)?;
        conn.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('001_initial', datetime('now'))",
            [],
        )?;
    }

    let applied_002: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '002_embeddings')",
        [],
        |row| row.get(0),
    )?;

    if !applied_002 {
        conn.execute_batch(MIGRATION_002)?;
        conn.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('002_embeddings', datetime('now'))",
            [],
        )?;
    }

    let applied_003: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '003_curator')",
        [],
        |row| row.get(0),
    )?;

    if !applied_003 {
        conn.execute_batch(MIGRATION_003)?;
        conn.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('003_curator', datetime('now'))",
            [],
        )?;
    }

    let applied_004: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '004_agent_invocations')",
        [],
        |row| row.get(0),
    )?;

    if !applied_004 {
        conn.execute_batch(MIGRATION_004)?;
        conn.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('004_agent_invocations', datetime('now'))",
            [],
        )?;
    }

    let applied_005: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '005_hook_invocations')",
        [],
        |row| row.get(0),
    )?;

    if !applied_005 {
        conn.execute_batch(MIGRATION_005)?;
        conn.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('005_hook_invocations', datetime('now'))",
            [],
        )?;
    }

    let applied_006: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '006_access_recency')",
        [],
        |row| row.get(0),
    )?;

    if !applied_006 {
        // 001–005 are replay-safe by construction (`CREATE ... IF NOT EXISTS`),
        // so a crash between applying one and recording it was survivable — the
        // next open just ran it again. 006 adds a column, which is not
        // replayable, so it gets two guards the earlier migrations never needed:
        //
        //  1. An IMMEDIATE transaction, so "applied" and "recorded" commit or
        //     roll back as a single fact and the wedged state (column added,
        //     ledger row missing) cannot be produced here at all. IMMEDIATE
        //     rather than DEFERRED takes the write lock up front, so a
        //     concurrent writer costs a `busy_timeout` wait instead of a
        //     SQLITE_BUSY when the read-to-write upgrade lands mid-migration.
        //  2. A `column_exists` check, so a DB that is *already* in that state —
        //     from a pre-transaction build of this migration, a restored file,
        //     or a hand-edited ledger — still opens: the ALTER is skipped and
        //     the idempotent remainder re-runs.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        if !column_exists(&tx, "contexts", "last_accessed_at")? {
            tx.execute_batch(MIGRATION_006_ADD_COLUMN)?;
        }
        tx.execute_batch(MIGRATION_006)?;
        tx.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('006_access_recency', datetime('now'))",
            [],
        )?;
        tx.commit()?;
    }

    let applied_007: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM _migrations WHERE name = '007_worktree_provenance')",
        [],
        |row| row.get(0),
    )?;

    if !applied_007 {
        // Same two guards as 006 — an IMMEDIATE transaction so "applied" and
        // "recorded" are one fact, and a per-column existence check so a
        // half-migrated database still opens.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        for (table, column) in MIGRATION_007_ADD_COLUMNS {
            if !column_exists(&tx, table, column)? {
                // Both halves are compile-time literals from
                // `MIGRATION_007_ADD_COLUMNS`, never user input.
                tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT;"))?;
            }
        }
        tx.execute_batch(MIGRATION_007)?;
        tx.execute(
            "INSERT INTO _migrations (name, applied_at) VALUES ('007_worktree_provenance', datetime('now'))",
            [],
        )?;
        tx.commit()?;
    }

    // Create sqlite-vec virtual table when feature is enabled
    #[cfg(feature = "embed-candle")]
    {
        conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS vec_contexts USING vec0(
                context_id TEXT PRIMARY KEY,
                embedding float[384] distance_metric=cosine
            );",
        )?;
    }

    Ok(())
}

/// Whether `table` already has a column called `column`.
///
/// Used to make the non-replayable half of migration 006 a no-op on a database
/// whose ledger row went missing.
fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    // `PRAGMA table_info` takes no bind parameters. Both arguments here are
    // compile-time literals, never user input.
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Error cases for `open_readonly_no_prompt`, designed for GUI callers that
/// need to render a precise, actionable message rather than a generic failure.
#[derive(Debug)]
pub enum OpenReadonlyError {
    /// The DB file does not exist at `path`.
    DbMissing,
    /// The DB was encrypted by rememora 1.x and has not been converted yet.
    DbEncrypted,
    /// Any other failure (SQLite open failure, IO, etc.).
    Other(anyhow::Error),
}

impl std::fmt::Display for OpenReadonlyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenReadonlyError::DbMissing => write!(
                f,
                "Rememora database not found at the expected path. \
                 Run `rememora init` in a terminal first."
            ),
            OpenReadonlyError::DbEncrypted => write!(f, "{}", crate::crypto::ENCRYPTED_DB_HELP),
            OpenReadonlyError::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpenReadonlyError {}

/// Open the DB for **read-only, non-interactive** access.
///
/// Contract vs `open`:
/// - Never prompts on stdin — safe to call from a GUI/non-terminal process.
/// - Requires the DB to already exist; returns `DbMissing` otherwise.
/// - Refuses a DB still encrypted by rememora 1.x with `DbEncrypted`; a viewer
///   should not silently convert the user's DB.
/// - Does **not** run migrations — a viewer must not mutate the DB schema,
///   even transiently.
/// - Applies the same runtime PRAGMAs (`journal_mode=WAL`, `foreign_keys`,
///   `busy_timeout`, `cache_size`, `synchronous=NORMAL`) so concurrent
///   reads against the CLI's WAL are well-behaved.
pub fn open_readonly_no_prompt(path: &Path) -> Result<Connection, OpenReadonlyError> {
    #[cfg(feature = "embed-candle")]
    register_vec_extension();

    if !path.exists() {
        return Err(OpenReadonlyError::DbMissing);
    }

    if crate::crypto::is_db_encrypted(path) {
        return Err(OpenReadonlyError::DbEncrypted);
    }

    let conn = Connection::open(path).map_err(|e| OpenReadonlyError::Other(e.into()))?;
    configure(&conn).map_err(OpenReadonlyError::Other)?;
    // Intentionally skip migrate(): viewer is read-only.
    Ok(conn)
}

/// Treat an empty or whitespace-only value as unset.
pub fn nonblank(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty())
}

/// The `REMEMORA_DB` override, if set to something other than blank.
pub fn env_db_override() -> Option<String> {
    nonblank(std::env::var("REMEMORA_DB").ok())
}

pub fn default_db_path() -> std::path::PathBuf {
    if let Some(p) = env_db_override() {
        return std::path::PathBuf::from(p);
    }
    let mut path = dirs::home_dir().expect("Could not determine home directory");
    path.push(".rememora");
    path.push("rememora.db");
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_readonly_returns_db_missing_for_nonexistent_path() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("does-not-exist.db");
        let err = open_readonly_no_prompt(&path).unwrap_err();
        assert!(
            matches!(err, OpenReadonlyError::DbMissing),
            "expected DbMissing, got {err:?}"
        );
    }

    #[test]
    fn open_readonly_opens_a_plain_db_and_refuses_an_encrypted_one() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("plain.db");
        drop(open(&path).expect("create plain db"));
        open_readonly_no_prompt(&path).expect("plain db opens");

        let enc = tmp.path().join("enc.db");
        std::fs::write(&enc, [7u8; 4096]).unwrap();
        assert!(matches!(open_readonly_no_prompt(&enc), Err(OpenReadonlyError::DbEncrypted)));
        assert!(open(&enc).unwrap_err().to_string().contains("rememora decrypt"));
    }

    #[cfg(unix)]
    #[test]
    fn new_database_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("new.db");
        drop(open(&path).unwrap());
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
