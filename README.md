# REAA - Reverse Engineer Android Applications

Extract, merge, rebuild, and verify Android APKs, driven by a menu.

## Setup (Termux or any common Linux)

REAA runs on Termux and on regular Linux: Debian/Ubuntu/Kali/Mint (apt),
Arch/Manjaro (pacman), Fedora/RHEL (dnf), openSUSE (zypper), Alpine (apk)
and Void (xbps). From the project folder:

```bash
bash install.sh
```

On Termux, first install the **Termux:API** companion app from F-Droid
(not Play Store - Termux packages only work with the F-Droid build). It is
what lets `termux-open` hand a file to Android's installer later.

The script:

1. Detects Termux or your distro's package manager (uses `sudo`/`doas`
   when needed on Linux)
2. Installs Rust, a C compiler, Java (JRE), curl/wget, unzip, git and adb
   (Termux: `termux-api` instead of adb). If your distro's Rust is older
   than 1.80 it installs a current one with rustup into `~/.cargo`
3. **Verifies each one landed** (`command -v` on every binary, prints
   versions) and stops with a clear error if anything is missing
4. Termux only: runs `termux-setup-storage` so REAA can read APKs outside
   its sandbox
5. Downloads `apktool.jar` and `uber-apk-signer.jar` into `vendor/`,
   checks the download isn't suspiciously small, and prints the SHA-256 of
   each so you can cross-check it against the project's release page
6. Runs `cargo build --release`
7. Symlinks the binary as `ra` (Termux: `$PREFIX/bin/ra`; Linux:
   `~/.local/bin/ra`, adding that folder to your PATH if needed), so
   **typing `ra` in any terminal launches REAA's menu**

If it stops partway (a failed package, a bad download), fix that one thing
and re-run `bash install.sh` - it skips vendor jars already in place.

## Everyday use

```bash
ra                                         # interactive menu
ra extract app.apk
ra merge app1.apk app2.apk --auto-rename
ra build merged/
ra verify output/merged-signed.apk
ra install output/merged-signed.apk
```

`install` picks the right method for where you are. On Termux it calls
`termux-open`, which hands the APK to Android's own package-installer
prompt (allow "install unknown apps" for Termux the first time). On Linux
it runs `adb install -r`, so connect your phone with USB debugging on and
check `adb devices` lists it.

## Picking files

Every prompt that asks for a path (an APK, a folder, a keystore) gives
you a choice: **type the path**, or **browse for it** - an arrow-key
directory listing starting from wherever you ran `ra`, with ".." to go
up and the option to jump straight to typing if you already know the
path. There's also a standalone **File operations** menu entry for
browsing, copying, or moving files without running a pipeline stage -
handy for pulling a signed APK out of `output/` into `~/storage/shared`
before installing it, for example.

### Linux notes

- On non-x86 CPUs (Raspberry Pi, ARM laptops) apktool's bundled `aapt2`
  won't run; install your distro's `aapt2` package if `build` fails there.
- Keep it simple: the installer never does a full system upgrade on Linux.
  On Arch, if pacman says packages weren't found, run `sudo pacman -Syu`
  once and re-run `bash install.sh`.

### Termux-specific notes

- Build on **arm64** Termux (the default on virtually all modern phones).
  Some crates with native code (`zip`'s backend, in particular) build
  fine on Termux's clang toolchain, but if one fails to compile, paste
  the exact error back and I'll swap the dependency.
- Keep APKs and output under `$HOME` or `~/storage/shared/...`
  (after `termux-setup-storage`), not raw `/sdcard/...`, for fewer
  permission surprises.
- If `cargo build` is slow or runs out of memory on an older phone, add
  `-j 1` to limit parallel codegen: `cargo build --release -j 1`.

## What each stage does

- **extract**: SHA-256 hashes the input, decodes it with apktool, parses
  AndroidManifest.xml for package name, permissions, activities, services,
  receivers, and SDK versions.
- **merge**: detects colliding class names across apps, optionally
  auto-renames the non-primary app's colliding classes (and rewrites
  every smali reference to them), copies smali/res/assets/lib into one
  output tree, and merges the manifests (union of permissions and
  components).
- **build**: apktool rebuilds the folder into an unsigned APK, then
  uber-apk-signer zipaligns and signs it (bundled debug key by default,
  or your own keystore with `--keystore`).
- **verify**: re-hashes the output, runs `apksigner verify` if available,
  and diffs the output's permissions against the original source APKs so
  nothing was added silently during the merge.
- **install**: hands the signed APK to Android's package installer via
  Termux's `termux-open`, or pushes it with `adb install -r` on Linux.
- **file operations**: browse directories, or copy/move a file, from
  inside the menu - also used under the hood by every path prompt above.
- **AI assistant**: talks to a local `llama-server` instance (e.g. Gemma
  3n E2B) over its OpenAI-compatible HTTP API, entirely offline - no data
  leaves the device. Three uses: explain a decompiled smali/java file in
  plain language, flag sensitive-looking permissions/components in a
  manifest, or suggest a rename for a class that collided during a merge.
  Extraction also offers an optional "review this manifest?" prompt right
  after decoding.

## Using the local AI assistant

Start `llama-server` first, however you normally do, e.g.:

```bash
llama-server -m /path/to/gemma-3n-e2b.gguf --port 8080
```

REAA talks to it at `http://127.0.0.1:8080` by default. If you run it on
a different port or host, set `REAA_LLM_URL` before launching REAA:

```bash
export REAA_LLM_URL=http://127.0.0.1:8081
ra
```

**AI edit mode** (option 7 -> "Edit a file with the AI"): pick a file and say
what to change. The model proposes SEARCH/REPLACE edits (streamed live) and
asks before touching anything. If you allow it, the change is written on
screen, your test command runs live (default `cargo build --release` inside
a Cargo project), and if it fails the errors go back to the model for up to
4 rounds. The original is saved as `<file>.reaa.bak` and can be restored.
Files must be under ~5000 chars (the model's context is small).

Answers stream to the terminal token by token as the model generates them.
The timeout is an idle timeout (default 600s of silence), so slow phones
are fine. Raise it with `REAA_LLM_TIMEOUT=1200` if the first token takes
longer than that.

REAA checks `/health` before sending anything, and tells you plainly if
the server isn't reachable rather than hanging. This is a convenience
layer for quick, offline context, not a substitute for actually reading
the code or a real static-analysis tool - small local models can and do
miss things or get details wrong.

Every stage appends a timestamped JSON line to `reaa_pipeline.log` in the
working directory - view it anytime with menu option 5 or `reaa log`.

## Known limitations (be upfront with yourself about these)

- The manifest merge is a targeted text insertion, not a full AXML
  object-model merge. It covers the common case (permissions, activities,
  services, receivers) but won't handle every exotic manifest attribute.
- Resource ID collisions (two apps both defining `R.id.button1`, say) are
  caught at the file-path level and the first copy wins with a warning,
  not renumbered. A from-scratch resource remapper is a good v2 addition
  if you hit real collisions.
- Multidex layout (`smali`, `smali_classes2`, ...) is assigned per source
  app; apktool's build step handles the actual dex packing from there.
- Only test and modify apps you own or have explicit permission to
  modify. Merging in a third party's app brings along their copyright,
  trademark, and signing identity, and redistributing that mix can be a
  real legal problem even for personal projects.
