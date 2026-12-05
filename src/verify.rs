use crate::extract;
use crate::fileops;
use crate::log;
use crate::manifest;
use anyhow::{Context, Result};
use dialoguer::Input;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Run apksigner's own verify check against a built APK - confirms the
/// signature is valid and the APK wasn't corrupted/tampered after signing.
pub fn verify_signature(apk_path: &Path) -> Result<bool> {
    let output = Command::new("apksigner")
        .arg("verify")
        .arg("--verbose")
        .arg(apk_path)
        .output();

    match output {
        Ok(out) => {
            let ok = out.status.success();
            let detail = String::from_utf8_lossy(&out.stdout).to_string();
            if ok {
                log::ok("verify", "Signature valid");
            } else {
                log::fail("verify", "Signature check failed");
            }
            if !detail.trim().is_empty() {
                println!("{}", detail);
            }
            Ok(ok)
        }
        Err(e) => {
            log::warn(
                "verify",
                &format!("apksigner not found on PATH ({e}) - skipping signature check. Install Android SDK build-tools to enable this."),
            );
            Ok(false)
        }
    }
}

/// Compare the output APK's permissions against every source APK's
/// permissions, flagging anything that appeared without being asked for.
pub fn permission_check(output_apk: &Path, source_apks: &[PathBuf]) -> Result<()> {
    let tmp_out = Path::new("verify_tmp_output");
    let out_result = extract::extract(output_apk, tmp_out)?;

    let mut all_source_perms = std::collections::BTreeSet::new();
    for src in source_apks {
        let tmp_src = PathBuf::from(format!(
            "verify_tmp_src_{}",
            src.file_stem().unwrap_or_default().to_string_lossy()
        ));
        let src_result = extract::extract(src, &tmp_src)?;
        all_source_perms.extend(src_result.manifest.permissions);
        std::fs::remove_dir_all(&tmp_src).ok();
    }

    let unexpected: Vec<&String> = out_result
        .manifest
        .permissions
        .iter()
        .filter(|p| !all_source_perms.contains(*p))
        .collect();

    if unexpected.is_empty() {
        log::ok(
            "verify",
            "No permissions in the output beyond what the source APKs declared",
        );
    } else {
        for perm in &unexpected {
            log::warn("verify", &format!("Unexpected permission in output: {}", perm));
        }
    }

    std::fs::remove_dir_all(tmp_out).ok();
    Ok(())
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let apk_path = fileops::pick_path("Path to built APK to verify")?;
    let apk_path = Path::new(&apk_path);

    let hash = extract::hash_file(apk_path).context("Hashing output APK")?;
    log::ok("verify", &format!("SHA-256: {}", hash));

    verify_signature(apk_path)?;

    let check_perms: bool = dialoguer::Confirm::new()
        .with_prompt("Diff permissions against original source APK(s)?")
        .default(true)
        .interact()?;

    if check_perms {
        let count: usize = Input::new()
            .with_prompt("How many source APKs to compare against")
            .interact_text()?;

        let mut sources = Vec::new();
        for i in 1..=count {
            let p = fileops::pick_path(&format!("Source APK {} path", i))?;
            sources.push(PathBuf::from(p));
        }
        permission_check(apk_path, &sources)?;
    }

    println!("\nVerification complete. See log (menu option 5) for full detail.\n");
    Ok(())
}

// Re-export for manifest-diff style checks elsewhere if needed.
pub use manifest::permission_diff;
