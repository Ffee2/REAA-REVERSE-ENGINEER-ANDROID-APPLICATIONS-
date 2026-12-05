# REAA Manual

## Contents
1. [Install](#1-install)
2. [Interactive menu](#2-interactive-menu)
3. [Command reference](#3-command-reference)
4. [Workflows](#4-workflows)
5. [AI assistant](#5-ai-assistant)
6. [Files and environment variables](#6-files-and-environment-variables)
7. [Troubleshooting](#troubleshooting)

---

## 1. Install

```bash
bash install.sh
```

The script detects Termux or your distro, installs dependencies, verifies each one, downloads `apktool.jar` and `uber-apk-signer.jar` into `~/.reaa/vendor`, runs `cargo build --release`, and links the binary as `ra`.

- **Termux:** also install the *Termux:API* app from F-Droid so `termux-open` can launch Android's installer.
- **Re-running** is safe: existing jars are skipped.
- **Low-memory phone:** build manually with `cargo build --release -j 1`.

## 2. Interactive menu

Type `ra` with no arguments.

| # | Option | Notes |
|---|---|---|
| 1 | Extract an APK | Asks for the APK and an output folder (an existing folder is replaced) |
| 2 | Merge multiple APKs | Asks for the APKs, output folder and whether to auto-rename collisions |
| 3 | Build | Rebuilds a decoded folder, then signs it. Offers your own keystore |
| 4 | Verify | Hash, signature, optional permission diff against originals |
| 5 | Install APK | Termux: Android installer prompt. Linux: `adb install -r` |
| 6 | File operations | Browse, copy, move |
| 7 | AI assistant | See [section 5](#5-ai-assistant) |
| 8 | View pipeline log | Every stage with timestamp and status |
| 9 | Exit | |

Every path prompt lets you **type** the path or **browse** with arrow keys.

## 3. Command reference

```text
ra                                  open the menu
ra extract <apk> [-o <dir>]         decode and show manifest info
ra merge <apk> <apk>... [-o <dir>] [--auto-rename]
ra build <decoded-dir> [-o <apk>] [--keystore <file>]
ra verify <apk> [--against <orig.apk>]...
ra install <apk>
ra ai-explain <file>                stream an AI explanation of a file
ra log                              show the pipeline log
```

| Flag | Meaning |
|---|---|
| `-o`, `--out` | Output folder or file |
| `--auto-rename` | Rename colliding classes in the non-primary app and rewrite every smali reference |
| `--keystore` | Sign with your own keystore instead of the bundled debug key |
| `--against` | Original APK(s) to diff permissions against (repeatable) |

## 4. Workflows

**Inspect an app**
```bash
ra extract app.apk -o decoded
```
Read `decoded/AndroidManifest.xml`, then use menu 7 to have the AI explain it.

**Modify and reinstall**
```bash
ra extract app.apk -o decoded
# edit files under decoded/
ra build decoded -o output/app.apk
ra verify output/app.apk --against app.apk
ra install output/app.apk
```

**Merge two apps**
```bash
ra merge main.apk plugin.apk -o merged --auto-rename
ra build merged
```
The first APK is the primary. Collisions are renamed in the others.

## 5. AI assistant

### Set up the model server
```bash
llama-server -m /path/to/model.gguf --port 9931 -c 8192
export REAA_LLM_URL=http://127.0.0.1:9931
```
Wait for the `listening on http://127.0.0.1:...` line before opening menu 7. Without `REAA_LLM_URL`, REAA uses `http://127.0.0.1:8080`.

### Features
1. **Explain a decompiled file**: answer streams token by token as the model writes it.
2. **Security review of a manifest**: flags sensitive permissions and components.
3. **Suggest a rename** for a class that collided during a merge.
4. **Edit a file with the AI** (see below).

### Edit mode
1. Pick a file and say what to change (blank = the model finds and fixes the main problem).
2. Enter a test command. Inside a Cargo project the default is `cargo build --release`. Blank skips testing.
3. The model streams its proposed edit, then asks **Allow it?** Nothing changes until you say yes. Choose *No* to tell it what to do differently.
4. If allowed, the change is written on screen (red = removed, green = added). The original is saved as `<file>.reaa.bak`.
5. Your test runs with live output. On failure, the errors go back to the model, which proposes a fix and asks again. Maximum 4 attempts, then REAA offers to restore the original.

**Limits:** files over about 5000 characters are refused because the small model's context is short. Raise `-c` on llama-server for bigger context. The model edits only the file you chose.

### Speed tips
- Prompt processing takes about a minute on a phone before the first word appears.
- Smaller files and shorter goals are faster.
- Slow generation is normal; REAA waits (idle timeout) instead of giving up.

## 6. Files and environment variables

| Path | Purpose |
|---|---|
| `~/.reaa/vendor/` | `apktool.jar` and `uber-apk-signer.jar` |
| `reaa_pipeline.log` | Log written in the folder where you ran `ra` |
| `<file>.reaa.bak` | Backup made by AI edit mode |

| Variable | Default | Purpose |
|---|---|---|
| `REAA_LLM_URL` | `http://127.0.0.1:8080` | Address of llama-server |
| `REAA_LLM_TIMEOUT` | `600` | Seconds of silence before the AI request is abandoned |
| `REAA_HOME` | unset | Extra folder searched for `vendor/` jars |

To keep a variable permanently, add its `export` line to `~/.bashrc`.

## Troubleshooting

| Problem | Fix |
|---|---|
| `llama-server isn't responding` | Start it, wait for the *listening* line, check `echo $REAA_LLM_URL` matches its port, then answer `y` to "Try anyway?" |
| AI request timed out | Raise `REAA_LLM_TIMEOUT`, use a smaller file, or a faster model |
| Answer cut off | Hit the 600-token limit; ask for less or raise `max_tokens` in `src/ai.rs` |
| `Could not find apktool.jar` | Re-run `bash install.sh`, or put the jar in `~/.reaa/vendor/` |
| `uber-apk-signer` download fails | Download the versioned `.jar` from its GitHub releases into `~/.reaa/vendor/` |
| `build` fails in `aapt2` on ARM Linux | Install your distro's `aapt2` package |
| `ra: command not found` | Open a new terminal or run `source ~/.bashrc` |
| Install does nothing on Termux | `pkg install termux-api` and install the Termux:API app |
| Install fails on Linux | Run `adb devices`; your phone must show as `device` |
| `cargo build` out of memory | `cargo build --release -j 1` |
| git push: hash algorithm error | The repo's hash format must match: `git init --object-format=sha256` for a SHA-256 remote |
