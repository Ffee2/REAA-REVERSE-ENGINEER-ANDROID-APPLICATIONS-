use anyhow::{Context, Result};
use chrono::Local;
use colored::*;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const LOG_FILE: &str = "reaa_pipeline.log";

#[derive(Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub stage: String,
    pub status: String,
    pub detail: String,
}

/// Append one structured log line for a pipeline stage.
pub fn record(stage: &str, status: &str, detail: &str) -> Result<()> {
    let entry = LogEntry {
        timestamp: Local::now().to_rfc3339(),
        stage: stage.to_string(),
        status: status.to_string(),
        detail: detail.to_string(),
    };

    let line = serde_json::to_string(&entry)?;

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(LOG_FILE)
        .with_context(|| format!("Could not open {}", LOG_FILE))?;

    writeln!(file, "{}", line)?;
    Ok(())
}

pub fn ok(stage: &str, detail: &str) {
    println!("{} {} {}", "[✓]".green().bold(), stage.bold(), detail);
    let _ = record(stage, "ok", detail);
}

pub fn warn(stage: &str, detail: &str) {
    println!("{} {} {}", "[!]".yellow().bold(), stage.bold(), detail);
    let _ = record(stage, "warn", detail);
}

pub fn fail(stage: &str, detail: &str) {
    println!("{} {} {}", "[✗]".red().bold(), stage.bold(), detail);
    let _ = record(stage, "fail", detail);
}

/// Print every entry currently in the pipeline log, newest last.
pub fn show() -> Result<()> {
    if !Path::new(LOG_FILE).exists() {
        println!("No log entries yet. Run a stage first.");
        return Ok(());
    }

    let contents = fs::read_to_string(LOG_FILE)?;
    println!("{}", "=== REAA Pipeline Log ===".bold());

    for line in contents.lines() {
        if let Ok(entry) = serde_json::from_str::<LogEntry>(line) {
            let status_colored = match entry.status.as_str() {
                "ok" => entry.status.green(),
                "warn" => entry.status.yellow(),
                "fail" => entry.status.red(),
                _ => entry.status.normal(),
            };
            println!(
                "{}  [{}] {} - {}",
                entry.timestamp, status_colored, entry.stage, entry.detail
            );
        }
    }
    Ok(())
}
