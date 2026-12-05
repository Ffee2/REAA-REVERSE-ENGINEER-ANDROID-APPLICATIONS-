use crate::fileops;
use crate::log;
use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

/// True if `name` is an executable file somewhere on PATH.
fn has_cmd(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// Install a signed APK. Works two ways:
///
/// * **Termux (on the phone itself):** `termux-open` hands the file to
///   Android's normal "Install app?" prompt, same as tapping the APK in a
///   file manager. Needs the `termux-api` package and Termux:API app.
/// * **Regular Linux:** `adb install -r` pushes it to a phone connected over
///   USB (with USB debugging on) or paired over wireless debugging.
pub fn install(apk_path: &Path) -> Result<()> {
    if !apk_path.exists() {
        anyhow::bail!("APK not found: {}", apk_path.display());
    }

    if has_cmd("termux-open") {
        let status = Command::new("termux-open")
            .arg(apk_path)
            .status()
            .context("Running termux-open")?;
        if !status.success() {
            log::fail("install", "termux-open failed to launch the installer");
            anyhow::bail!("termux-open exited with {}", status);
        }
        log::ok(
            "install",
            &format!(
                "Handed {} to Android's package installer - confirm the prompt on screen",
                apk_path.display()
            ),
        );
        return Ok(());
    }

    if has_cmd("adb") {
        println!("Installing with adb (a phone must be connected with USB debugging on)...");
        let status = Command::new("adb")
            .arg("install")
            .arg("-r")
            .arg(apk_path)
            .status()
            .context("Running adb install")?;
        if !status.success() {
            log::fail("install", "adb install failed - check `adb devices` shows your phone as 'device'");
            anyhow::bail!("adb exited with {}", status);
        }
        log::ok("install", &format!("Installed {} with adb", apk_path.display()));
        return Ok(());
    }

    anyhow::bail!(
        "No way to install here: on Termux run 'pkg install termux-api' (and install the Termux:API app); \
         on Linux install adb (android-tools) and connect a phone with USB debugging on"
    )
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let apk_path = fileops::pick_path("Path to signed APK to install")?;
    install(Path::new(&apk_path))
}
