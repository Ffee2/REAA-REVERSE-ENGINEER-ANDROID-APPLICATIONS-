use anyhow::Result;
use std::path::PathBuf;

/// Resolve a vendor jar (apktool.jar, uber-apk-signer.jar) regardless of
/// what directory the user was standing in when they typed `ra`.
///
/// `ra` is a symlink on PATH meant to be run from anywhere, so a plain
/// relative "vendor/apktool.jar" only works when the current directory
/// happens to be the project root - which won't usually be true. Instead
/// we check, in order:
///   1. $REAA_HOME/vendor/<name>      - explicit override
///   2. $HOME/.reaa/vendor/<name>     - where install.sh installs them
///   3. ./vendor/<name>               - relative, for running from the
///                                      project folder during development
fn candidates(name: &str) -> Vec<PathBuf> {
    let mut list = Vec::new();

    if let Ok(reaa_home) = std::env::var("REAA_HOME") {
        list.push(PathBuf::from(reaa_home).join("vendor").join(name));
    }

    if let Ok(home) = std::env::var("HOME") {
        list.push(PathBuf::from(home).join(".reaa").join("vendor").join(name));
    }

    list.push(PathBuf::from("vendor").join(name));

    list
}

pub fn vendor_jar(name: &str) -> Result<PathBuf> {
    let tried = candidates(name);

    for path in &tried {
        if path.exists() {
            return Ok(path.clone());
        }
    }

    let tried_str = tried
        .iter()
        .map(|p| format!("  - {}", p.display()))
        .collect::<Vec<_>>()
        .join("\n");

    anyhow::bail!(
        "Could not find {} in any of:\n{}\n\nRun install.sh again, or set REAA_HOME to your REAA project folder.",
        name,
        tried_str
    )
}
