use anyhow::Result;

pub fn run() -> Result<()> {
    println!("Rememora Desktop (Tauri v2, macOS)");
    println!();
    println!("The desktop viewer is a separate Tauri project in the `app/` directory.");
    println!("It opens the database read-only.");
    println!();
    println!("To launch in development mode:");
    println!();
    println!("  cd app");
    println!("  pnpm install");
    println!("  pnpm tauri dev");
    println!();
    println!("To build a distributable bundle (.app + .dmg, unsigned):");
    println!();
    println!("  cd app");
    println!("  pnpm tauri build");
    println!();
    println!("Prerequisites:");
    println!("  - Rust toolchain (stable)");
    println!("  - Node 22+ and pnpm 9+ (for the frontend)");
    println!("  - Xcode Command Line Tools (for linking on macOS)");
    println!();
    println!("If the app reports that the database is encrypted, run `rememora decrypt`");
    println!("once to convert it.");
    Ok(())
}
