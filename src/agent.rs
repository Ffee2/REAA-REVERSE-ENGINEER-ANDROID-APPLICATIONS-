use crate::ai::AiClient;
use crate::fileops;
use crate::log;
use anyhow::{Context, Result};
use colored::*;
use dialoguer::{Confirm, Input, Select};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// How many write -> test -> fix rounds the model gets before giving up.
const MAX_TRIES: u32 = 4;
/// The local model has a small context window (llama-server showed
/// n_ctx = 4096), so the file has to fit alongside the prompt and answer.
const MAX_FILE_CHARS: usize = 5000;
/// How much of a failed test's output is fed back to the model.
const MAX_ERR_CHARS: usize = 2000;
const AGENT_TOKENS: u32 = 700;

const AGENT_SYSTEM: &str = r#"You are a careful coding assistant that edits exactly ONE file.
Reply with a one-line summary, then one or more edit blocks in EXACTLY this format:

<<<<<<< SEARCH
(existing lines, copied exactly from the file)
=======
(the new lines that replace them)
>>>>>>> REPLACE

Rules:
- SEARCH lines must be copied exactly from the file, including indentation.
- Keep each SEARCH block short but unique in the file.
- Use several blocks if you need several changes.
- Never rewrite the whole file. No other commentary."#;

struct Edit {
    search: String,
    replace: String,
}

/// First `max` bytes of `s`, cut on a character boundary (slicing a &str at
/// an arbitrary byte offset panics on non-ASCII text).
pub fn head_str(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Last `max` bytes of `s`, cut on a character boundary.
pub fn tail_str(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

/// Find the project the file belongs to. A Cargo.toml in any parent folder
/// means we can offer `cargo build --release` as the default test.
fn detect_project(file: &Path) -> (PathBuf, String) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d.join("Cargo.toml").exists() {
            return (d.to_path_buf(), "cargo build --release".to_string());
        }
        dir = d.parent();
    }
    (
        file.parent().unwrap_or(Path::new(".")).to_path_buf(),
        String::new(),
    )
}

fn build_prompt(path: &Path, goal: &str, content: &str, feedback: Option<&str>) -> String {
    let mut p = format!(
        "File: {}\nTask: {}\n\nCurrent file content:\n```\n{}\n```\n",
        path.display(),
        goal,
        content
    );
    if let Some(f) = feedback {
        p.push_str(&format!(
            "\nProblem with your previous attempt:\n{}\n\nFix it. Reply with new SEARCH/REPLACE blocks \
             written against the file content shown above (it already includes your earlier edits).\n",
            f
        ));
    }
    p.push_str("\nReply with a one-line summary, then SEARCH/REPLACE blocks only.");
    p
}

/// Pull every complete SEARCH/REPLACE block out of the model's answer.
/// A block cut off by the token limit is ignored.
fn parse_edits(answer: &str) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut state = 0; // 0 = outside, 1 = in SEARCH, 2 = in REPLACE
    let mut s: Vec<&str> = Vec::new();
    let mut r: Vec<&str> = Vec::new();

    for line in answer.lines() {
        let t = line.trim();
        match state {
            0 => {
                if t.starts_with("<<<<<<<") {
                    state = 1;
                    s.clear();
                    r.clear();
                }
            }
            1 => {
                if t == "=======" {
                    state = 2;
                } else {
                    s.push(line);
                }
            }
            _ => {
                if t.starts_with(">>>>>>>") {
                    edits.push(Edit {
                        search: s.join("\n"),
                        replace: r.join("\n"),
                    });
                    state = 0;
                } else {
                    r.push(line);
                }
            }
        }
    }
    edits
}

/// Apply one block. Exact match first; if the model got the indentation or
/// trailing spaces wrong, fall back to a line-by-line match that ignores
/// leading/trailing whitespace (only accepted when it is unambiguous).
fn apply_block(content: &str, search: &str, replace: &str) -> Result<String> {
    if search.trim().is_empty() {
        anyhow::bail!("the SEARCH block was empty");
    }

    let exact = content.matches(search).count();
    if exact == 1 {
        return Ok(content.replacen(search, replace, 1));
    }
    if exact > 1 {
        anyhow::bail!(
            "the SEARCH block matches {} places in the file - make it longer so it is unique",
            exact
        );
    }

    let file_lines: Vec<&str> = content.lines().collect();
    let s_lines: Vec<&str> = search.lines().collect();
    let mut hits: Vec<usize> = Vec::new();
    if !s_lines.is_empty() && s_lines.len() <= file_lines.len() {
        for i in 0..=(file_lines.len() - s_lines.len()) {
            let all = s_lines
                .iter()
                .enumerate()
                .all(|(k, l)| file_lines[i + k].trim() == l.trim());
            if all {
                hits.push(i);
            }
        }
    }

    match hits.len() {
        1 => {
            let i = hits[0];
            let mut out: Vec<&str> = Vec::new();
            out.extend(&file_lines[..i]);
            out.extend(replace.lines());
            out.extend(&file_lines[i + s_lines.len()..]);
            let mut result = out.join("\n");
            if content.ends_with('\n') {
                result.push('\n');
            }
            Ok(result)
        }
        0 => anyhow::bail!(
            "the SEARCH block was not found in the file - copy the lines exactly as they appear"
        ),
        n => anyhow::bail!(
            "the SEARCH block (ignoring indentation) matches {} places - make it longer so it is unique",
            n
        ),
    }
}

/// Show the change as it is written: removed lines in red, added in green,
/// one line at a time so you can watch it happen.
fn show_diff(edits: &[Edit]) {
    for (i, e) in edits.iter().enumerate() {
        println!(
            "\n{}",
            format!("── writing edit {}/{} ──", i + 1, edits.len())
                .bold()
                .yellow()
        );
        for l in e.search.lines() {
            println!("{}", format!("- {}", l).red());
            std::thread::sleep(Duration::from_millis(15));
        }
        for l in e.replace.lines() {
            println!("{}", format!("+ {}", l).green());
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    println!();
}

/// Run the test command and stream its output to the screen line by line.
/// Returns (passed, captured output).
fn run_test(cmd: &str, dir: &Path) -> Result<(bool, String)> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(format!("( {} ) 2>&1", cmd))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("Could not start the test command: {}", cmd))?;

    let mut captured = String::new();
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            println!("  │ {}", line);
            captured.push_str(&line);
            captured.push('\n');
            if captured.len() > 40_000 {
                let keep = tail_str(&captured, 20_000).to_string();
                captured = keep;
            }
        }
    }

    let status = child.wait().context("Waiting for the test command")?;
    Ok((status.success(), captured))
}

/// Interactive agent: the model proposes edits, asks you first, writes them
/// on screen, runs your test command live, and if it fails feeds the errors
/// back to the model so it can fix its own change and try again.
pub fn run(client: &AiClient) -> Result<()> {
    let picked = fileops::pick_path("File for the AI to edit")?;
    let path = fs::canonicalize(&picked).with_context(|| format!("Cannot open {}", picked))?;
    let original =
        fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;

    if original.len() > MAX_FILE_CHARS {
        log::fail(
            "agent",
            &format!(
                "{} is {} characters; the local model's context only fits about {}. Pick a smaller file.",
                path.display(),
                original.len(),
                MAX_FILE_CHARS
            ),
        );
        return Ok(());
    }

    let goal: String = Input::new()
        .with_prompt("What should the AI change? (blank = it finds and fixes the main problem)")
        .allow_empty(true)
        .interact_text()?;
    let goal = if goal.trim().is_empty() {
        "Review this file and fix the most important bug or problem you find.".to_string()
    } else {
        goal.trim().to_string()
    };

    let (work_dir, default_cmd) = detect_project(&path);
    let test_cmd: String = Input::new()
        .with_prompt("Test command (blank = don't test)")
        .with_initial_text(default_cmd)
        .allow_empty(true)
        .interact_text()?;
    let test_cmd = test_cmd.trim().to_string();

    let bak = PathBuf::from(format!("{}.reaa.bak", path.display()));
    let mut backed_up = false;
    let mut feedback: Option<String> = None;
    let mut tries: u32 = 0;
    let mut success = false;
    let mut cancelled = false;

    while tries < MAX_TRIES {
        let current = fs::read_to_string(&path)
            .with_context(|| format!("Reading {}", path.display()))?;
        let prompt = build_prompt(&path, &goal, &current, feedback.as_deref());

        println!(
            "\n{}",
            format!("── AI attempt {}/{} ──", tries + 1, MAX_TRIES)
                .bold()
                .cyan()
        );
        let answer = match client.chat_ex(AGENT_SYSTEM, &prompt, true, AGENT_TOKENS) {
            Ok(a) => a,
            Err(e) => {
                log::fail("agent", &format!("{:#}", e));
                cancelled = true;
                break;
            }
        };

        let edits = parse_edits(&answer);
        if edits.is_empty() {
            log::warn("agent", "The model gave no complete edit block - asking it again");
            feedback = Some(
                "Your last reply had no complete edit block. Reply ONLY in the SEARCH/REPLACE \
                 format and end every block with >>>>>>> REPLACE."
                    .to_string(),
            );
            tries += 1;
            continue;
        }

        // The model asks first - nothing is touched until you say yes.
        let choices = vec![
            "Yes - apply it and run the test",
            "No - tell the model what to do differently",
            "Cancel",
        ];
        let choice = Select::new()
            .with_prompt("The AI wants to change this file. Allow it?")
            .items(&choices)
            .default(0)
            .interact()?;
        match choice {
            0 => {}
            1 => {
                let note: String = Input::new()
                    .with_prompt("What should it do differently?")
                    .interact_text()?;
                feedback = Some(format!("The user rejected that edit and says: {}", note));
                continue; // the user's own retry doesn't use up an attempt
            }
            _ => {
                cancelled = true;
                break;
            }
        }

        // Apply every block in memory first; only write if all of them fit.
        let mut updated = current.clone();
        let mut apply_err: Option<String> = None;
        for (i, e) in edits.iter().enumerate() {
            match apply_block(&updated, &e.search, &e.replace) {
                Ok(next) => updated = next,
                Err(err) => {
                    apply_err = Some(format!("Edit {} could not be applied: {}.", i + 1, err));
                    break;
                }
            }
        }
        if let Some(msg) = apply_err {
            log::warn("agent", &msg);
            feedback = Some(msg);
            tries += 1;
            continue;
        }

        if !backed_up {
            fs::write(&bak, &original)
                .with_context(|| format!("Writing backup {}", bak.display()))?;
            backed_up = true;
        }
        show_diff(&edits);
        fs::write(&path, &updated).with_context(|| format!("Writing {}", path.display()))?;
        log::ok("agent", &format!("Wrote changes to {}", path.display()));
        tries += 1;

        if test_cmd.is_empty() {
            log::ok("agent", "Done (no test command was set, so nothing was tested)");
            success = true;
            break;
        }

        println!(
            "\n{}",
            format!("── Testing: {} ──", test_cmd).bold().cyan()
        );
        match run_test(&test_cmd, &work_dir) {
            Ok((true, _)) => {
                log::ok("agent", &format!("Test passed after {} attempt(s)", tries));
                success = true;
                break;
            }
            Ok((false, out)) => {
                log::fail("agent", "Test failed - sending the errors back to the model");
                feedback = Some(format!(
                    "Your edit was applied, but the test command `{}` failed with:\n{}",
                    test_cmd,
                    tail_str(&out, MAX_ERR_CHARS)
                ));
            }
            Err(e) => {
                log::fail("agent", &format!("{:#}", e));
                cancelled = true;
                break;
            }
        }
    }

    if success {
        if backed_up {
            println!("Original saved as {}", bak.display());
        }
        return Ok(());
    }

    if !cancelled {
        log::fail(
            "agent",
            &format!("The model didn't get it working in {} attempts", MAX_TRIES),
        );
    }
    if backed_up {
        let restore = Confirm::new()
            .with_prompt("Restore the original file?")
            .default(true)
            .interact()?;
        if restore {
            fs::write(&path, &original)
                .with_context(|| format!("Restoring {}", path.display()))?;
            log::ok("agent", "Original file restored");
        } else {
            println!("Original is saved as {}", bak.display());
        }
    }
    Ok(())
}
