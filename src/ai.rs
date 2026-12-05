use crate::fileops;
use crate::log;
use crate::manifest::ManifestInfo;
use anyhow::{Context, Result};
use dialoguer::{Input, Select};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

const DEFAULT_URL: &str = "http://127.0.0.1:8080";
const DEFAULT_SYSTEM_PROMPT: &str =
    "You are a concise Android reverse-engineering assistant. Explain things \
     plainly, flag anything security-relevant, and keep answers short unless \
     asked for detail.";

/// Everything talks to llama-server's OpenAI-compatible endpoint
/// (/v1/chat/completions) - this is a thin client around that, local only,
/// nothing ever leaves the device.
pub struct AiClient {
    base_url: String,
}

impl AiClient {
    /// Reads REAA_LLM_URL from the environment if set, otherwise assumes
    /// llama-server's default localhost:8080.
    pub fn new() -> Self {
        let base_url =
            std::env::var("REAA_LLM_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
        AiClient { base_url }
    }

    /// Quick reachability check before trying anything real, so a cold or
    /// not-yet-started server fails with a clear message instead of a
    /// confusing connection error mid-task.
    pub fn health(&self) -> bool {
        ureq::get(&format!("{}/health", self.base_url))
            .timeout(std::time::Duration::from_secs(3))
            .call()
            .is_ok()
    }

    /// How long to wait on a single socket read before giving up. This is an
    /// *idle* timeout, not a total one: a slow phone can spend a minute on
    /// prompt processing before the first token and then crawl at ~4 t/s,
    /// so a total cap kills perfectly healthy requests mid-answer.
    /// Override with REAA_LLM_TIMEOUT (seconds).
    fn read_timeout() -> Duration {
        let secs = std::env::var("REAA_LLM_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(600);
        Duration::from_secs(secs)
    }

    /// Streams the reply from llama-server (SSE). When `live` is true every
    /// token is printed to the terminal the moment it arrives, so you can
    /// watch the model think instead of staring at a frozen prompt. The full
    /// text is returned either way.
    pub fn chat(&self, system: &str, user: &str, live: bool) -> Result<String> {
        self.chat_ex(system, user, live, 600)
    }

    /// Same as `chat` but with a caller-chosen token limit.
    pub fn chat_ex(&self, system: &str, user: &str, live: bool, max_tokens: u32) -> Result<String> {
        let body = json!({
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ],
            "temperature": 0.3,
            "max_tokens": max_tokens,
            "stream": true
        });

        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Self::read_timeout())
            .build();

        let resp = agent
            .post(&format!("{}/v1/chat/completions", self.base_url))
            .send_json(body)
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => {
                    let detail = r.into_string().unwrap_or_default();
                    anyhow::anyhow!("llama-server at {} returned HTTP {}: {}", self.base_url, code, detail)
                }
                other => anyhow::anyhow!(
                    "Could not reach llama-server at {} ({other}). Is it running?",
                    self.base_url
                ),
            })?;

        let reader = BufReader::new(resp.into_reader());
        let mut full = String::new();
        let mut finish: Option<String> = None;
        let stdout = std::io::stdout();

        if live {
            println!();
        }

        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(e) => {
                    if full.is_empty() {
                        return Err(anyhow::anyhow!(
                            "Connection to llama-server died before any output ({e}). \
                             Raise REAA_LLM_TIMEOUT if the model is just slow."
                        ));
                    }
                    log::warn("ai", &format!("Stream cut off early ({e}) - showing partial answer"));
                    break;
                }
            };

            let data = match line.strip_prefix("data:") {
                Some(d) => d.trim(),
                None => continue, // blank keep-alive lines, comments
            };
            if data == "[DONE]" {
                break;
            }
            let v: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => continue,
            };

            if let Some(tok) = v["choices"][0]["delta"]["content"].as_str() {
                full.push_str(tok);
                if live {
                    let mut out = stdout.lock();
                    let _ = out.write_all(tok.as_bytes());
                    let _ = out.flush();
                }
            }
            if let Some(f) = v["choices"][0]["finish_reason"].as_str() {
                finish = Some(f.to_string());
            }
        }

        if live {
            println!("\n");
        }
        if finish.as_deref() == Some("length") {
            log::warn("ai", "Answer was cut off by the max_tokens limit");
        }

        let full = full.trim().to_string();
        if full.is_empty() {
            anyhow::bail!("llama-server sent an empty response");
        }
        Ok(full)
    }
}

/// Summarize/explain a decompiled file (smali or java). Truncates long
/// files since a local small model has a limited context window - this
/// is meant for "what does this roughly do", not a full audit.
pub fn explain_file(path: &Path, client: &AiClient) -> Result<String> {
    let content = fs::read_to_string(path)
        .with_context(|| format!("Reading {}", path.display()))?;

    const MAX_CHARS: usize = 6000;
    let truncated = if content.len() > MAX_CHARS {
        format!(
            "{}\n...[truncated, {} chars total]",
            crate::agent::head_str(&content, MAX_CHARS),
            content.len()
        )
    } else {
        content
    };

    let prompt = format!(
        "Explain what this decompiled Android code does, in plain language. \
         File: {}\n\n```\n{}\n```",
        path.display(),
        truncated
    );

    client.chat(DEFAULT_SYSTEM_PROMPT, &prompt, true)
}

/// Ask the model to flag anything security-relevant in a manifest's
/// permissions and components. This is a quick local sanity check, not a
/// substitute for a real static analysis tool.
pub fn security_review(manifest: &ManifestInfo, client: &AiClient) -> Result<String> {
    let perms: Vec<&String> = manifest.permissions.iter().collect();
    let activities: Vec<&String> = manifest.activities.iter().collect();

    let prompt = format!(
        "Review this Android app manifest summary and flag anything that \
         looks sensitive, unusual, or worth a second look. Be specific \
         about which permission or component concerns you and why.\n\n\
         Package: {}\nPermissions ({}): {:?}\nActivities ({}): {:?}\n\
         Services: {}\nReceivers: {}",
        manifest.package,
        perms.len(),
        perms,
        activities.len(),
        activities,
        manifest.services.len(),
        manifest.receivers.len()
    );

    client.chat(DEFAULT_SYSTEM_PROMPT, &prompt, true)
}

/// Ask the model to suggest a clean rename for a class that collided
/// during a merge, given which source app it came from.
pub fn suggest_rename(class_name: &str, source_package: &str, client: &AiClient) -> Result<String> {
    let prompt = format!(
        "During an APK merge, the class '{}' from app package '{}' collided \
         with a class of the same name in another app. Suggest a short, \
         clear, collision-free fully-qualified rename (reverse-domain \
         style). Reply with just the new class name, nothing else.",
        class_name, source_package
    );
    client.chat(
        "You rename Java/Android classes concisely. Reply with only the new \
         fully-qualified class name, no explanation.",
        &prompt,
        false,
    )
}

/// Interactive wrapper used by the menu.
pub fn run_interactive() -> Result<()> {
    let client = AiClient::new();

    if !client.health() {
        log::warn(
            "ai",
            "llama-server isn't responding - start it first (llama-server -m <gemma-3n-e2b gguf path>)",
        );
        let proceed = dialoguer::Confirm::new()
            .with_prompt("Try anyway?")
            .default(false)
            .interact()?;
        if !proceed {
            return Ok(());
        }
    }

    let options = vec![
        "Explain a decompiled file (smali/java)",
        "Security review of a manifest",
        "Suggest a rename for a merge collision",
        "Edit a file with the AI (asks first, writes, tests, auto-fixes)",
    ];
    let choice = Select::new()
        .with_prompt("Local AI assistant")
        .items(&options)
        .default(0)
        .interact()?;

    match choice {
        0 => {
            let path = fileops::pick_path("File to explain")?;
            println!("Asking local model... (first words can take a minute on a phone)");
            match explain_file(Path::new(&path), &client) {
                Ok(_) => {
                    log::ok("ai", &format!("Explained {}", path));
                }
                Err(e) => log::fail("ai", &format!("{:#}", e)),
            }
        }
        1 => {
            let manifest_path = fileops::pick_path("Path to AndroidManifest.xml")?;
            let manifest = crate::manifest::parse(Path::new(&manifest_path))?;
            println!("Asking local model... (first words can take a minute on a phone)");
            match security_review(&manifest, &client) {
                Ok(_) => {
                    log::ok("ai", "Ran security review");
                }
                Err(e) => log::fail("ai", &format!("{:#}", e)),
            }
        }
        2 => {
            let class_name: String = Input::new()
                .with_prompt("Colliding class name (e.g. com.example.MainActivity)")
                .interact_text()?;
            let source_package: String = Input::new()
                .with_prompt("Which app package did it come from?")
                .interact_text()?;
            println!("Asking local model... (first words can take a minute on a phone)");
            match suggest_rename(&class_name, &source_package, &client) {
                Ok(answer) => {
                    println!("\nSuggested rename: {}\n", answer);
                    log::ok("ai", &format!("Suggested rename for {}", class_name));
                }
                Err(e) => log::fail("ai", &format!("{:#}", e)),
            }
        }
        3 => {
            if let Err(e) = crate::agent::run(&client) {
                log::fail("agent", &format!("{:#}", e));
            }
        }
        _ => {}
    }

    Ok(())
}
