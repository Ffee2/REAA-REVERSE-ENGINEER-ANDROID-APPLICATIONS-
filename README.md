# REAA — Reverse Engineer Android Applications

A menu-driven terminal toolkit for taking Android apps apart, changing them, and putting them back together. It runs on your phone (Termux) or on any Linux box. It also has a **fully offline AI assistant** that can explain code and even edit, test and self-fix files using a local model.

> **Use only on apps you own or have permission to analyse.** Respect licences and local law.

---

## What it does

| Menu | Command | What you get |
|---|---|---|
| 1 | `ra extract app.apk` | Decodes an APK with apktool and prints package, SDK versions, permissions, activities, services and receivers |
| 2 | `ra merge a.apk b.apk` | Merges apps into one tree, auto-renames colliding classes and merges the manifests |
| 3 | `ra build folder/` | Rebuilds, zipaligns and signs into an installable APK |
| 4 | `ra verify out.apk` | SHA-256 hash, signature check and a permission diff against the originals |
| 5 | `ra install out.apk` | Installs on the phone (Termux) or over `adb` (Linux) |
| 6 | (menu only) | Browse, copy and move files |
| 7 | `ra ai-explain file` | Local AI: explain code, security-review a manifest, suggest renames, **edit files and test them** |
| 8 | `ra log` | Pipeline log of every step |

## Quick start

```bash
git clone https://github.com/Ffee2/REAA-REVERSE-ENGINEER-ANDROID-APPLICATIONS-.git reaa
cd reaa
bash install.sh
ra
```

`install.sh` detects your system, installs Rust, Java, a C compiler and adb, downloads apktool and uber-apk-signer, builds the project, and puts `ra` on your PATH.

**Supported:** Termux, Debian/Ubuntu/Kali/Mint, Arch/Manjaro, Fedora/RHEL, openSUSE, Alpine, Void.

## Typical workflow

```bash
ra extract app.apk            # 1. decode and inspect
# ...edit smali/resources in the decoded folder...
ra build decoded/             # 2. rebuild and sign
ra verify output/app.apk --against app.apk   # 3. check nothing was added silently
ra install output/app.apk     # 4. install
```

## The offline AI assistant

REAA talks to a local `llama-server` (for example Gemma 3n E2B). Nothing leaves your device.

```bash
llama-server -m model.gguf --port 9931 -c 8192
export REAA_LLM_URL=http://127.0.0.1:9931
ra          # menu option 7
```

- **Explain** a smali/java file in plain language, streamed live
- **Security-review** a manifest
- **Suggest** a collision-free rename during a merge
- **Edit mode**: the model proposes a change, **asks your permission**, writes it on screen, runs your test command live, and if the test fails feeds the errors back and fixes its own change (up to 4 rounds, original always backed up)

## Requirements

Rust 1.80+, Java 8+ (JRE), a C compiler, curl, unzip, adb (Linux, for installing). `install.sh` handles all of these.

## Docs

Full reference: **[docs/MANUAL.md](docs/MANUAL.md)**

## Project layout

```
src/
  main.rs      menu and command routing      extract.rs  apktool decode + manifest
  merge.rs     merge and class renaming      build.rs    rebuild + sign
  verify.rs    hash / signature / perms      install.rs  termux-open or adb
  ai.rs        streaming local-AI client     agent.rs    ask → write → test → auto-fix
  fileops.rs   browse / copy / move          paths.rs    vendor jar lookup
install.sh     one-command installer
```

## Troubleshooting

See the table at the end of the [manual](docs/MANUAL.md#troubleshooting).
