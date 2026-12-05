use crate::fileops;
use crate::log;
use crate::manifest::{self, ManifestInfo};
use anyhow::{Context, Result};
use dialoguer::Input;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct ExtractResult {
    pub sha256: String,
    pub decoded_path: PathBuf,
    pub manifest: ManifestInfo,
}

/// SHA-256 of a file - run before and after every stage that touches an
/// APK, so a bad build is always traceable back to a known-good input.
pub fn hash_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

/// Decode an APK with apktool into `out_dir`, returning its hash,
/// decoded path, and parsed manifest info.
pub fn extract(apk_path: &Path, out_dir: &Path) -> Result<ExtractResult> {
    if !apk_path.exists() {
        anyhow::bail!("APK not found: {}", apk_path.display());
    }

    let hash = hash_file(apk_path)?;
    log::ok("extract", &format!("SHA-256: {}", hash));

    if out_dir.exists() {
        fs::remove_dir_all(out_dir).context("Clearing old decode output")?;
    }

    let apktool_jar = crate::paths::vendor_jar("apktool.jar")?;
    let status = Command::new("java")
        .arg("-jar")
        .arg(&apktool_jar)
        .arg("d")
        .arg(apk_path)
        .arg("-o")
        .arg(out_dir)
        .arg("-f")
        .status()
        .context("Running apktool - is Java installed and vendor/apktool.jar present?")?;

    if !status.success() {
        log::fail("extract", "apktool decode failed");
        anyhow::bail!("apktool exited with {}", status);
    }

    let manifest_path = out_dir.join("AndroidManifest.xml");
    let manifest_info = manifest::parse(&manifest_path)
        .context("Parsing AndroidManifest.xml after decode")?;

    log::ok(
        "extract",
        &format!(
            "Decoded to {} | package={} | {} permissions, {} activities",
            out_dir.display(),
            manifest_info.package,
            manifest_info.permissions.len(),
            manifest_info.activities.len()
        ),
    );

    Ok(ExtractResult {
        sha256: hash,
        decoded_path: out_dir.to_path_buf(),
        manifest: manifest_info,
    })
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let apk_path = fileops::pick_path("Path to APK")?;

    let default_out = format!(
        "extracted/{}",
        Path::new(&apk_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "app".to_string())
    );

    let out_dir: String = Input::new()
        .with_prompt("Output folder")
        .default(default_out)
        .interact_text()?;

    match extract(Path::new(&apk_path), Path::new(&out_dir)) {
        Ok(result) => {
            println!(
                "\nPackage: {}\nSDK: min={:?} target={:?}\nActivities: {}\nPermissions: {}\n",
                result.manifest.package,
                result.manifest.min_sdk,
                result.manifest.target_sdk,
                result.manifest.activities.len(),
                result.manifest.permissions.len()
            );

            let review: bool = dialoguer::Confirm::new()
                .with_prompt("Ask local AI to flag anything sensitive in this manifest?")
                .default(false)
                .interact()?;
            if review {
                let client = crate::ai::AiClient::new();
                if !client.health() {
                    log::warn("ai", "llama-server isn't responding - start it and try again");
                } else {
                    println!("Asking local model...");
                    match crate::ai::security_review(&result.manifest, &client) {
                        Ok(_) => {} // already streamed live
                        Err(e) => log::fail("ai", &format!("{:#}", e)),
                    }
                }
            }
        }
        Err(e) => log::fail("extract", &format!("{:#}", e)),
    }
    Ok(())
}
