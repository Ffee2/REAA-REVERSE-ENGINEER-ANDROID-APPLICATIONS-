use crate::log;
use anyhow::{Context, Result};
use dialoguer::{Input, Select};
use std::fs;
use std::path::{Path, PathBuf};

/// Interactively browse directories starting at `start`, returning the
/// file or folder the user lands on. ".." goes up, typing a path jumps
/// straight there, and "Select this folder" picks the current directory
/// itself (useful when a prompt wants a folder, not a file).
pub fn browse(start: &Path) -> Result<PathBuf> {
    let mut current = if start.exists() {
        start.to_path_buf()
    } else {
        PathBuf::from(".")
    };

    loop {
        let mut labels: Vec<String> = vec![
            ".. (go up)".to_string(),
            "[ Type a path instead ]".to_string(),
            "[ Select this folder ]".to_string(),
        ];
        let mut targets: Vec<PathBuf> = vec![
            current.parent().unwrap_or(&current).to_path_buf(),
            PathBuf::new(),
            current.clone(),
        ];

        let mut entries: Vec<_> = fs::read_dir(&current)
            .with_context(|| format!("Reading directory {}", current.display()))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let label = if path.is_dir() {
                format!("{}/", name)
            } else {
                name
            };
            labels.push(label);
            targets.push(path);
        }

        let choice = Select::new()
            .with_prompt(format!("Browsing: {}", current.display()))
            .items(&labels)
            .default(0)
            .interact()?;

        match choice {
            0 => current = targets[0].clone(),
            1 => {
                let typed: String = Input::new().with_prompt("Path").interact_text()?;
                return Ok(PathBuf::from(typed));
            }
            2 => return Ok(current),
            idx => {
                let picked = &targets[idx];
                if picked.is_dir() {
                    current = picked.clone();
                } else {
                    return Ok(picked.clone());
                }
            }
        }
    }
}

/// Ask for a path either by typing it or browsing for it, used by every
/// other module wherever it needs a file/folder path from the user.
pub fn pick_path(label: &str) -> Result<String> {
    let mode = Select::new()
        .with_prompt(label)
        .items(&["Type the path", "Browse for it"])
        .default(0)
        .interact()?;

    if mode == 0 {
        let p: String = Input::new().with_prompt(label).interact_text()?;
        Ok(p)
    } else {
        let p = browse(Path::new("."))?;
        println!("Selected: {}", p.display());
        Ok(p.to_string_lossy().to_string())
    }
}

/// Copy a file. If `dst` is an existing directory, the file is copied
/// into it under its original name; otherwise `dst` is treated as the
/// full destination path.
pub fn copy(src: &Path, dst: &Path) -> Result<PathBuf> {
    if !src.exists() {
        anyhow::bail!("Source not found: {}", src.display());
    }
    let target = if dst.is_dir() {
        dst.join(src.file_name().context("Source has no file name")?)
    } else {
        dst.to_path_buf()
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, &target)
        .with_context(|| format!("Copying {} -> {}", src.display(), target.display()))?;
    log::ok("fileops", &format!("Copied {} -> {}", src.display(), target.display()));
    Ok(target)
}

/// Move a file. Tries a fast rename first (instant, same filesystem);
/// falls back to copy+delete if source and destination are on different
/// filesystems (common on Android between internal storage and SD card).
pub fn move_item(src: &Path, dst: &Path) -> Result<PathBuf> {
    if !src.exists() {
        anyhow::bail!("Source not found: {}", src.display());
    }
    let target = if dst.is_dir() {
        dst.join(src.file_name().context("Source has no file name")?)
    } else {
        dst.to_path_buf()
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    match fs::rename(src, &target) {
        Ok(_) => {}
        Err(_) => {
            fs::copy(src, &target)
                .with_context(|| format!("Copying {} -> {} (cross-filesystem move)", src.display(), target.display()))?;
            fs::remove_file(src)?;
        }
    }
    log::ok("fileops", &format!("Moved {} -> {}", src.display(), target.display()));
    Ok(target)
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let options = vec!["Browse for a file/folder", "Copy a file", "Move a file"];
    let choice = Select::new()
        .with_prompt("File operations")
        .items(&options)
        .default(0)
        .interact()?;

    match choice {
        0 => {
            let p = browse(Path::new("."))?;
            println!("\nPath: {}\n", p.display());
        }
        1 => {
            let src = pick_path("Source file")?;
            let dst = pick_path("Destination (file or folder)")?;
            copy(Path::new(&src), Path::new(&dst))?;
        }
        2 => {
            let src = pick_path("Source file")?;
            let dst = pick_path("Destination (file or folder)")?;
            move_item(Path::new(&src), Path::new(&dst))?;
        }
        _ => {}
    }
    Ok(())
}
