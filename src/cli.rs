use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "reaa", version, about = "Reverse Engineer Android Applications")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Decode an APK with apktool and show its manifest info
    Extract {
        apk: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Merge two or more decoded/extracted APKs into one app
    Merge {
        #[arg(required = true, num_args = 2..)]
        apks: Vec<PathBuf>,
        #[arg(short, long, default_value = "merged")]
        out: PathBuf,
        #[arg(long)]
        auto_rename: bool,
    },
    /// Rebuild and sign a decoded/merged folder into an installable APK
    Build {
        decoded_path: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
        #[arg(long)]
        keystore: Option<PathBuf>,
    },
    /// Hash, signature-check, and permission-diff a built APK
    Verify {
        apk: PathBuf,
        #[arg(long)]
        against: Vec<PathBuf>,
    },
    /// Install a signed APK (Termux package installer, or adb on Linux)
    Install { apk: PathBuf },
    /// Ask the local llama-server model to explain a decompiled file
    AiExplain { file: PathBuf },
    /// Show the pipeline log
    Log,
    /// Launch the interactive menu (default if no subcommand given)
    Menu,
}
