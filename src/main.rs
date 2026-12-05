mod agent;
mod ai;
mod build;
mod cli;
mod extract;
mod fileops;
mod install;
mod log;
mod manifest;
mod merge;
mod paths;
mod verify;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Commands};
use colored::*;
use dialoguer::Select;
use std::path::PathBuf;

fn print_banner() {
    println!(
        "{}",
        r#"
========================================
          R E A A   v1.0
  Reverse Engineer Android Apps
========================================
"#
        .bold()
        .red()
    );
}

fn menu_loop() -> Result<()> {
    let options = vec![
        "1. Extract an APK",
        "2. Merge multiple APKs",
        "3. Build (rebuild + sign)",
        "4. Verify (hash, permissions, signature)",
        "5. Install APK (Termux installer / adb)",
        "6. File operations (browse / copy / move)",
        "7. AI assistant (local llama-server)",
        "8. View pipeline log",
        "9. Exit",
    ];

    loop {
        print_banner();
        let choice = Select::new()
            .with_prompt("Choose an option")
            .items(&options)
            .default(0)
            .interact()?;

        let result = match choice {
            0 => extract::run_interactive(),
            1 => merge::run_interactive(),
            2 => build::run_interactive(),
            3 => verify::run_interactive(),
            4 => install::run_interactive(),
            5 => fileops::run_interactive(),
            6 => ai::run_interactive(),
            7 => log::show(),
            8 => {
                println!("Goodbye.");
                break;
            }
            _ => unreachable!(),
        };

        if let Err(e) = result {
            log::fail("menu", &format!("{:#}", e));
        }

        println!("\nPress Enter to return to menu...");
        let mut buf = String::new();
        std::io::stdin().read_line(&mut buf).ok();
    }

    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        None | Some(Commands::Menu) => menu_loop(),

        Some(Commands::Extract { apk, out }) => {
            let out_dir = out.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "extracted/{}",
                    apk.file_stem().unwrap_or_default().to_string_lossy()
                ))
            });
            extract::extract(&apk, &out_dir)?;
            Ok(())
        }

        Some(Commands::Merge { apks, out, auto_rename }) => {
            let mut inputs = Vec::new();
            for (i, apk) in apks.iter().enumerate() {
                let decode_dir = PathBuf::from(format!("extracted/merge_input_{}", i + 1));
                let result = extract::extract(apk, &decode_dir)?;
                inputs.push(merge::MergeInput {
                    decoded_path: result.decoded_path,
                    manifest: result.manifest,
                });
            }
            merge::merge(inputs, &out, auto_rename)?;
            Ok(())
        }

        Some(Commands::Build { decoded_path, out, keystore }) => {
            let app_name = decoded_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "app".to_string());
            let unsigned = PathBuf::from("output").join(format!("{}-unsigned.apk", app_name));
            let signed = out.unwrap_or_else(|| {
                PathBuf::from("output").join(format!("{}-signed.apk", app_name))
            });
            build::rebuild(&decoded_path, &unsigned)?;
            build::sign(&unsigned, &signed, keystore.as_deref())?;
            Ok(())
        }

        Some(Commands::Verify { apk, against }) => {
            let hash = extract::hash_file(&apk)?;
            log::ok("verify", &format!("SHA-256: {}", hash));
            verify::verify_signature(&apk)?;
            if !against.is_empty() {
                verify::permission_check(&apk, &against)?;
            }
            Ok(())
        }

        Some(Commands::Install { apk }) => install::install(&apk),

        Some(Commands::AiExplain { file }) => {
            let client = ai::AiClient::new();
            if !client.health() {
                log::warn("ai", "llama-server not responding at the configured URL");
            }
            // explain_file streams the answer to the terminal as it arrives
            ai::explain_file(&file, &client)?;
            Ok(())
        }

        Some(Commands::Log) => log::show(),
    }
}
