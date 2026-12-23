use anyhow::{bail, Result};
use std::path::Path;

use rememora::crypto;

/// `rememora decrypt`: convert a database encrypted by rememora 1.x.
pub fn run(db_path: &Path, json: bool) -> Result<()> {
    if !db_path.exists() {
        bail!("Database not found at {}", db_path.display());
    }
    if !crypto::is_db_encrypted(db_path) {
        if json {
            println!("{}", serde_json::json!({ "status": "not_encrypted", "database": db_path }));
        } else {
            println!("Nothing to do: {} is not encrypted.", db_path.display());
        }
        return Ok(());
    }

    let key = crypto::resolve_key(db_path)?;
    let original = crypto::decrypt_in_place(db_path, &key)?;
    // Opening runs pending migrations, so a success message means it is usable.
    rememora::db::open(db_path)?;

    if json {
        println!(
            "{}",
            serde_json::json!({ "status": "decrypted", "database": db_path, "encrypted_original": original })
        );
    } else {
        println!("Decrypted {}", db_path.display());
        println!("The encrypted original is at {}", original.display());
        println!("Keep it and its key until you have checked your memories, then delete both.");
    }
    Ok(())
}
