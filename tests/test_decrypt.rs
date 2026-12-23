//! `rememora decrypt`: the way out for databases encrypted by rememora 1.x.
//! The fixture is encrypted the way 1.x did it (`PRAGMA key` on a new file).

use assert_cmd::Command;
use rememora::crypto;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn cmd(db: &Path) -> Command {
    let mut c = Command::cargo_bin("rememora").unwrap();
    c.env("REMEMORA_DB", db).env("HOME", db.parent().unwrap()).env_remove("REMEMORA_KEY");
    c
}

fn out(c: &mut Command) -> (bool, String) {
    let o = c.output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// Save a memory with the real CLI, then encrypt that database with SQLCipher.
fn encrypted_db(dir: &TempDir) -> PathBuf {
    let plain = dir.path().join("seed.db");
    let (ok, text) = out(cmd(&plain).args(["save", "Use zustand for state", "--category", "decision", "--project", "p"]));
    assert!(ok, "{text}");
    let db = dir.path().join("rememora.db");
    let conn = Connection::open(&plain).unwrap();
    conn.execute("ATTACH DATABASE ?1 AS enc KEY ?2", [db.to_str().unwrap(), KEY]).unwrap();
    conn.query_row("SELECT sqlcipher_export('enc')", [], |_| Ok(())).unwrap();
    conn.execute_batch("DETACH DATABASE enc;").unwrap();
    assert!(crypto::is_db_encrypted(&db));
    db
}

fn names(dir: &TempDir) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}

#[test]
fn plain_and_missing_files_are_not_encrypted() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("plain.db");
    assert!(!crypto::is_db_encrypted(&db));
    drop(rememora::db::open(&db).unwrap());
    assert!(!crypto::is_db_encrypted(&db));
    let (ok, text) = out(cmd(&db).arg("decrypt"));
    assert!(ok && text.contains("Nothing to do"), "{text}");
}

#[test]
fn commands_on_an_encrypted_database_point_at_decrypt() {
    let dir = TempDir::new().unwrap();
    let db = encrypted_db(&dir);
    let before = std::fs::read(&db).unwrap();
    for args in [&["search", "zustand"][..], &["status"], &["setup", "--apply"]] {
        let (ok, text) = out(cmd(&db).env("REMEMORA_KEY", KEY).args(args));
        assert!(!ok && text.contains("rememora decrypt"), "{args:?}: {text}");
    }
    assert_eq!(std::fs::read(&db).unwrap(), before, "a refused command must not touch the file");
}

#[test]
fn decrypt_with_the_key_file_keeps_data_and_the_encrypted_original() {
    let dir = TempDir::new().unwrap();
    let db = encrypted_db(&dir);
    std::fs::write(dir.path().join("key"), format!("{KEY}\n")).unwrap();

    let (ok, text) = out(cmd(&db).arg("decrypt"));
    assert!(ok, "{text}");
    assert!(!text.contains(KEY));
    assert!(!crypto::is_db_encrypted(&db));
    let original = dir.path().join("rememora.db.encrypted.bak");
    assert!(crypto::is_db_encrypted(&original));
    assert!(dir.path().join("key").exists(), "the key is still needed to read the original");

    let (ok, text) = out(cmd(&db).args(["search", "zustand"]));
    assert!(ok && text.contains("Use zustand for state"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&db).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn wrong_or_missing_key_leaves_everything_as_it_was() {
    let dir = TempDir::new().unwrap();
    let db = encrypted_db(&dir);
    let (before, files) = (std::fs::read(&db).unwrap(), names(&dir));

    let (ok, text) = out(cmd(&db).env("REMEMORA_KEY", "wrong").arg("decrypt"));
    assert!(!ok && text.contains("right key"), "{text}");
    let (ok, text) = out(cmd(&db).arg("decrypt"));
    assert!(!ok && text.contains("No encryption key found"), "{text}");

    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(names(&dir), files, "no partial copy left behind");
}

#[test]
fn an_existing_backup_is_never_overwritten() {
    let dir = TempDir::new().unwrap();
    let db = encrypted_db(&dir);
    let taken = dir.path().join("rememora.db.encrypted.bak");
    std::fs::write(&taken, "mine").unwrap();
    let moved = crypto::decrypt_in_place(&db, KEY).unwrap();
    assert_eq!(moved, dir.path().join("rememora.db.encrypted.bak.1"));
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "mine");
}

#[test]
fn refuses_while_another_connection_is_open_and_keeps_unflushed_writes() {
    let dir = TempDir::new().unwrap();
    let db = encrypted_db(&dir);
    let other = Connection::open(&db).unwrap();
    other.pragma_update(None, "key", KEY).unwrap();
    other.pragma_update(None, "journal_mode", "WAL").unwrap();
    other.execute("INSERT INTO watermarks (file_path, updated_at) VALUES ('w', 'now')", []).unwrap();

    let err = crypto::decrypt_in_place(&db, KEY).unwrap_err().to_string();
    assert!(err.contains("Another process"), "{err}");
    assert!(crypto::is_db_encrypted(&db));

    drop(other);
    crypto::decrypt_in_place(&db, KEY).unwrap();
    let n: i64 = Connection::open(&db).unwrap().query_row("SELECT COUNT(*) FROM watermarks", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
}

#[test]
fn the_old_no_encryption_flag_is_accepted_and_ignored() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("plain.db");
    let (ok, text) = out(cmd(&db).args(["--no-encryption", "status"]));
    assert!(ok, "{text}");
    let (ok, text) = out(cmd(&db).env("REMEMORA_KEY", KEY).args(["save", "x y z", "--category", "case", "--project", "p"]));
    assert!(ok, "{text}");
    assert!(!crypto::is_db_encrypted(&db), "a stray REMEMORA_KEY must not encrypt anything");
}
