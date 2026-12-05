use crate::fileops;
use crate::log;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Rebuild a decoded app folder into an unsigned APK with apktool.
pub fn rebuild(decoded_path: &Path, unsigned_out: &Path) -> Result<()> {
    if let Some(parent) = unsigned_out.parent() {
        fs::create_dir_all(parent)?;
    }

    let apktool_jar = crate::paths::vendor_jar("apktool.jar")?;
    let status = Command::new("java")
        .arg("-jar")
        .arg(&apktool_jar)
        .arg("b")
        .arg(decoded_path)
        .arg("-o")
        .arg(unsigned_out)
        .status()
        .context("Running apktool build - is Java installed and vendor/apktool.jar present?")?;

    if !status.success() {
        log::fail("build", "apktool build failed");
        anyhow::bail!("apktool exited with {}", status);
    }

    log::ok("build", &format!("Rebuilt (unsigned): {}", unsigned_out.display()));
    Ok(())
}

/// Zipalign + sign an unsigned APK with uber-apk-signer, producing a
/// final installable APK. Uses a debug keystore if none is supplied -
/// fine for personal testing, but you'll want your own release key
/// before sharing a build with anyone else.
pub fn sign(unsigned_apk: &Path, signed_out: &Path, keystore: Option<&Path>) -> Result<()> {
    if let Some(parent) = signed_out.parent() {
        fs::create_dir_all(parent)?;
    }

    let signer_jar = crate::paths::vendor_jar("uber-apk-signer.jar")?;
    let mut cmd = Command::new("java");
    cmd.arg("-jar")
        .arg(&signer_jar)
        .arg("--apks")
        .arg(unsigned_apk)
        .arg("--out")
        .arg(signed_out.parent().unwrap_or(Path::new(".")));

    if let Some(ks) = keystore {
        cmd.arg("--ks").arg(ks);
    }
    // With no --ks, uber-apk-signer falls back to its own bundled debug key.

    let status = cmd
        .status()
        .context("Running uber-apk-signer - is Java installed and the jar present?")?;

    if !status.success() {
        log::fail("build", "signing failed");
        anyhow::bail!("uber-apk-signer exited with {}", status);
    }

    log::ok("build", &format!("Signed APK ready: {}", signed_out.display()));
    Ok(())
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let decoded_path = fileops::pick_path("Path to decoded/merged app folder")?;

    let app_name = Path::new(&decoded_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".to_string());

    let unsigned_out = PathBuf::from("output").join(format!("{}-unsigned.apk", app_name));
    let signed_out = PathBuf::from("output").join(format!("{}-signed.apk", app_name));

    let use_custom_key: bool = dialoguer::Confirm::new()
        .with_prompt("Use your own keystore? (No = use bundled debug key)")
        .default(false)
        .interact()?;

    let keystore_path: Option<String> = if use_custom_key {
        Some(fileops::pick_path("Path to keystore (.jks/.keystore)")?)
    } else {
        None
    };

    rebuild(Path::new(&decoded_path), &unsigned_out)?;
    sign(
        &unsigned_out,
        &signed_out,
        keystore_path.as_ref().map(Path::new),
    )?;

    println!("\nFinal APK: {}\n", signed_out.display());
    Ok(())
}
