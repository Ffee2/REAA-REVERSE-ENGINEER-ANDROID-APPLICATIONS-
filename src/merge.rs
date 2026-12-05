use crate::fileops;
use crate::log;
use crate::manifest::{self, ManifestInfo};
use anyhow::{Context, Result};
use dialoguer::{Confirm, Input};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct MergeInput {
    pub decoded_path: PathBuf,
    pub manifest: ManifestInfo,
}

/// Collisions found between two apps' fully-qualified class names.
pub struct Collision {
    pub class_name: String,
    pub source_index: usize,
}

/// Scan every app's smali tree for `.smali` files and build a set of
/// fully-qualified class names (dir path with `/` -> `.`, minus `.smali`).
fn class_names_in(decoded_path: &Path) -> HashSet<String> {
    let mut classes = HashSet::new();
    for entry in WalkDir::new(decoded_path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("smali") {
            if let Ok(rel) = path.strip_prefix(decoded_path) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                let class = rel_str
                    .trim_start_matches("smali/")
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '/') // smali_classesN/
                    .trim_end_matches(".smali")
                    .replace('/', ".");
                if !class.is_empty() {
                    classes.insert(class);
                }
            }
        }
    }
    classes
}

/// Detect colliding class names across all inputs after the first.
/// Index 0 is treated as the "primary" app whose identity wins ties.
pub fn detect_collisions(inputs: &[MergeInput]) -> Vec<Collision> {
    let mut seen: HashSet<String> = class_names_in(&inputs[0].decoded_path);
    let mut collisions = Vec::new();

    for (idx, input) in inputs.iter().enumerate().skip(1) {
        let classes = class_names_in(&input.decoded_path);
        for class in &classes {
            if seen.contains(class) {
                collisions.push(Collision {
                    class_name: class.clone(),
                    source_index: idx,
                });
            }
        }
        seen.extend(classes);
    }

    collisions
}

/// Rename a class across one app's decoded tree: moves the .smali file
/// to its new path and rewrites every textual reference to the old
/// fully-qualified name inside every .smali file in that tree, since
/// smali references classes as plain strings (e.g. `Lcom/old/Name;`).
fn rename_class(decoded_path: &Path, old_class: &str, new_class: &str) -> Result<()> {
    let old_slash = old_class.replace('.', "/");
    let new_slash = new_class.replace('.', "/");
    let old_smali_ref = format!("L{};", old_slash);
    let new_smali_ref = format!("L{};", new_slash);

    // Find and move the actual .smali file.
    let mut moved = false;
    for entry in WalkDir::new(decoded_path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("smali")
            && path.to_string_lossy().replace('\\', "/").ends_with(&format!("{}.smali", old_slash))
        {
            let new_path = path
                .to_string_lossy()
                .replace(&old_slash, &new_slash);
            if let Some(parent) = Path::new(&new_path).parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(path, &new_path)?;
            moved = true;
            break;
        }
    }

    if !moved {
        log::warn("merge", &format!("Could not locate smali file for {}", old_class));
    }

    // Rewrite every reference across the whole tree (field types, method
    // signatures, class literals all use the `Lpkg/Class;` text form).
    for entry in WalkDir::new(decoded_path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("smali") {
            let content = fs::read_to_string(path)?;
            if content.contains(&old_smali_ref) {
                let updated = content.replace(&old_smali_ref, &new_smali_ref);
                fs::write(path, updated)?;
            }
        }
    }

    Ok(())
}

/// Copy a directory tree, merging into the destination rather than
/// replacing it (used to combine each app's smali/res into one output).
fn merge_copy(src: &Path, dst: &Path) -> Result<()> {
    for entry in WalkDir::new(src).into_iter().filter_map(|e| e.ok()) {
        let rel = entry.path().strip_prefix(src)?;
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            // Don't blindly overwrite - resource name collisions are
            // handled separately; a straight file clash here means two
            // apps shipped a file at the exact same res path.
            if target.exists() {
                log::warn(
                    "merge",
                    &format!("Resource path collision, keeping first copy: {}", rel.display()),
                );
                continue;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Full merge: primary app (index 0) plus any number of others.
/// Strategy:
///   1. Detect class-name collisions.
///   2. Rename colliding classes in the *non-primary* app by prefixing
///      with its own package, so the primary app's identity is kept.
///   3. Copy every app's smali + res tree into one output folder.
///   4. Merge manifests (permissions ∪, components ∪) into one.
pub fn merge(inputs: Vec<MergeInput>, out_dir: &Path, auto_rename: bool) -> Result<ManifestInfo> {
    if inputs.len() < 2 {
        anyhow::bail!("Need at least 2 apps to merge");
    }

    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    fs::create_dir_all(out_dir)?;

    let collisions = detect_collisions(&inputs);
    log::ok("merge", &format!("{} class collision(s) found", collisions.len()));

    let mut rename_map: HashMap<usize, Vec<(String, String)>> = HashMap::new();

    for collision in &collisions {
        let source_pkg = inputs[collision.source_index]
            .manifest
            .package
            .replace('.', "_");
        let new_class = format!("reaa.merged.{}.{}", source_pkg, collision.class_name);

        if !auto_rename {
            log::fail(
                "merge",
                &format!(
                    "Unresolved collision: {} (from app #{}). Re-run with auto-rename to resolve automatically.",
                    collision.class_name, collision.source_index
                ),
            );
            anyhow::bail!(
                "Collision on {} - aborting (strict mode)",
                collision.class_name
            );
        }

        rename_map
            .entry(collision.source_index)
            .or_default()
            .push((collision.class_name.clone(), new_class));
    }

    // Apply renames per source app before copying anything.
    for (idx, renames) in &rename_map {
        for (old, new) in renames {
            rename_class(&inputs[*idx].decoded_path, old, new)?;
            log::warn("merge", &format!("Renamed {} -> {} (app #{})", old, new, idx));
        }
    }

    // Copy smali + res + assets + lib trees from every app into the output.
    for (idx, input) in inputs.iter().enumerate() {
        for subdir in ["res", "assets", "lib"] {
            let src = input.decoded_path.join(subdir);
            if src.exists() {
                merge_copy(&src, &out_dir.join(subdir))?;
            }
        }
        // smali dirs may be named smali, smali_classes2, smali_classes3, etc.
        for entry in fs::read_dir(&input.decoded_path)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("smali") {
                // Namespace each app's dex beyond the first into its own
                // smali_classesN bucket on output to avoid method-count
                // and file collisions; apktool's build step consolidates
                // these back into one or more dex files as needed.
                let bucket = if idx == 0 {
                    "smali".to_string()
                } else {
                    format!("smali_classes{}", idx + 1)
                };
                merge_copy(&entry.path(), &out_dir.join(bucket))?;
            }
        }
    }

    // Merge manifests: primary's raw XML is the base.
    let primary_manifest = &inputs[0].manifest;
    let other_manifests: Vec<ManifestInfo> = inputs[1..].iter().map(|i| i.manifest.clone()).collect();

    // Re-point renamed activity/service/receiver names in the manifests
    // we're about to merge in, so the merged manifest declares the
    // classes that actually exist post-rename.
    let mut adjusted_others = other_manifests;
    for (idx, renames) in &rename_map {
        let app_pos = *idx - 1; // other_manifests is inputs[1..]
        if let Some(m) = adjusted_others.get_mut(app_pos) {
            for (old, new) in renames {
                if m.activities.remove(old) {
                    m.activities.insert(new.clone());
                }
                if m.services.remove(old) {
                    m.services.insert(new.clone());
                }
                if m.receivers.remove(old) {
                    m.receivers.insert(new.clone());
                }
            }
        }
    }

    let merged_xml = manifest::merge_manifests(primary_manifest, &adjusted_others)?;
    fs::write(out_dir.join("AndroidManifest.xml"), &merged_xml)?;

    let final_manifest = manifest::parse(&out_dir.join("AndroidManifest.xml"))?;
    log::ok(
        "merge",
        &format!(
            "Merged {} apps -> {} | {} total permissions, {} total activities",
            inputs.len(),
            out_dir.display(),
            final_manifest.permissions.len(),
            final_manifest.activities.len()
        ),
    );

    Ok(final_manifest)
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let count: usize = Input::new()
        .with_prompt("How many APKs to merge")
        .interact_text()?;

    if count < 2 {
        println!("Need at least 2 APKs to merge.");
        return Ok(());
    }

    let mut inputs = Vec::new();
    for i in 1..=count {
        let apk_path = fileops::pick_path(&format!("APK {} path", i))?;
        let out = format!("extracted/merge_input_{}", i);
        let result = crate::extract::extract(Path::new(&apk_path), Path::new(&out))?;
        inputs.push(MergeInput {
            decoded_path: result.decoded_path,
            manifest: result.manifest,
        });
    }

    let out_dir: String = Input::new()
        .with_prompt("Merged output folder")
        .default("merged".to_string())
        .interact_text()?;

    let collisions = detect_collisions(&inputs);
    let auto_rename = if collisions.is_empty() {
        true
    } else {
        println!("{} class collision(s) detected.", collisions.len());
        Confirm::new()
            .with_prompt("Auto-rename colliding classes in the non-primary app(s)?")
            .default(true)
            .interact()?
    };

    merge(inputs, Path::new(&out_dir), auto_rename)?;
    Ok(())
}
