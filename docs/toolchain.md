# Raktar Code Toolchain

This page lists the toolchain for Raktar Code on Windows and Linux.
It also lists the machine-local setup and the build commands.

## Tools

| Tool | Version | Install command |
| --- | --- | --- |
| rustup | 1.29.4 | Install from https://rustup.rs |
| Rust | 1.100.1 | `rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --component rustfmt --component clippy` |
| rustfmt | 1.11.0-stable | Included with the command above |
| Clippy | 0.1.100 | Included with the command above |
| MSVC build tools | 14.29.30133 | `.\vs_BuildTools.exe --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended` |
| Windows SDK | 10.0.22000.0 | Select a Windows 10 or Windows 11 SDK in the Visual Studio Installer |
| GPUI | 0.3.0 | Declared in `crates/raktar-app/Cargo.toml` |
| gpui_platform | 0.3.0 | Declared in `crates/raktar-app/Cargo.toml` |
| embed-resource | 3.0.12 | Declared as a build dependency of `raktar-app` |
| cargo-about | 0.9.3 | Downloaded by the `Windows package` and `Linux package` workflows |

The Windows toolchain uses the MSVC host target.
The repository toolchain file pins channel 1.100.1 and both components.
On a Windows host with a GNU default, the directory override selects the MSVC host.
A Linux or macOS host uses the same channel with its own host.
GPUI 0.3.0 provides the UI and window types.
gpui_platform 0.3.0 selects the Win32 and Direct3D 11 backend on Windows.
On Linux it selects the X11 or Wayland backend with wgpu.

## Machine-local setup

The setup below applies to all Raktar Code worktrees on this host.
It lives outside the repository and is never committed.

Run this command once on this host:

```powershell
rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --component rustfmt --component clippy
```

Run `rustup override set 1.100.1-x86_64-pc-windows-msvc` once in `<repo-root>` and once in each new worktree under `<worktree-root>`, from inside that folder.

The placeholder `<worktree-root>` is the folder that holds the worktrees of this repository.
The placeholder `<repo-root>` is the main checkout of this repository.

The toolchain file pins only the channel, and a Windows host with a GNU default then selects the GNU host.
A toolchain file has priority over an override on a parent folder.

Create `<worktree-root>\.cargo\config.toml` with this content:

```toml
[build]
target-dir = "D:/raktar-build/target"
jobs = 2
```

On this host the Build Tools are not registered with vswhere.
The same file also sets the MSVC linker, cl.exe, rc.exe and fxc.exe paths.
It also sets the INCLUDE and LIB paths for the MSVC tools and the Windows SDK.
These entries let cargo build work without a developer shell.
Set the target directory to a folder on a drive with free space, for example `D:/raktar-build/target`.
The job limit of 2 keeps memory use low on the shared host.

Check the active toolchain from a worktree:

```powershell
rustup show active-toolchain
```

The command must name `1.100.1-x86_64-pc-windows-msvc`.

## Build and run

Check that at least 3 GiB of memory is free before a build.
Wait five minutes and check again if free memory is lower.

Build the workspace:

```powershell
cargo build
```

Check formatting and lints on Linux or macOS:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
```

On Windows, check formatting one crate at a time because one workspace call hits the Windows command line limit:

```powershell
Get-ChildItem -Directory crates | ForEach-Object { cargo fmt -p $_.Name -- --check; if ($LASTEXITCODE -ne 0) { throw "Format check failed in $($_.Name)" } }
cargo clippy --workspace --all-targets -- -D warnings
```

Run the app:

```powershell
cargo run --bin raktar
```

The app opens one empty window titled Raktar Code.
Closing the window exits the process with code 0.

## Icon and version resource

The placeholder mark of the app is a rounded accent square with a white `R`.
The script `crates/raktar-app/windows/make-icon.ps1` draws this mark.
It writes `crates/raktar-app/windows/raktar.ico` at sizes 16 to 256 pixels.
The icon file stays in the repository.
The build script `crates/raktar-app/build.rs` uses `embed-resource` 3.0.12.
It compiles `crates/raktar-app/windows/raktar.rc` for the `raktar` binary.
The resource holds the icon and the version resource.
The version text and the four version numbers come from the workspace version in `Cargo.toml`.
The Linux placeholder icon `crates/raktar-app/linux/raktar-code.png` uses the 256 pixel image from that icon file.
The Linux desktop entry lives in `crates/raktar-app/linux/raktar-code.desktop`.

## Linux system libraries

Building `raktar-app` on Debian or Ubuntu needs these development packages:

- `pkg-config`
- `libfontconfig-dev`
- `libfreetype-dev`
- `libxcb1-dev`
- `libxkbcommon-dev`
- `libxkbcommon-x11-dev`

Running the desktop app on Linux needs these runtime packages:

- `libxcb1` and `libxcb-xkb1`
- `libxkbcommon0` and `libxkbcommon-x11-0`
- `libwayland-client0` and `libwayland-egl1` for Wayland sessions
- `libvulkan1` or `libegl1` with a Vulkan or OpenGL ES driver, such as `mesa-vulkan-drivers`, `libegl-mesa0` or `libgl1-mesa-dri`
- One sans-serif and monospace font package, such as `fonts-dejavu-core`
- `xdg-utils` (`xdg-open`) to open web links in the default browser

Install `fonts-noto-cjk` as an optional package for Chinese, Japanese and Korean text.

On Linux the app reads installed font family names at startup.
It chooses one text family and one code family from two fixed lists.

- Text order: `IBM Plex Sans`, `Inter`, `Ubuntu`, `Noto Sans`, `Liberation Sans`, `DejaVu Sans`, `Cantarell`
- Code order: `JetBrains Mono`, `IBM Plex Mono`, `Ubuntu Mono`, `Noto Sans Mono`, `Liberation Mono`, `DejaVu Sans Mono`

The Linux text system compares real family names only.
Generic aliases such as `monospace` do not match.
When no family from a list is installed, the app logs one line and keeps the default fallback.
On X11 the window crate shows the window before its first paint, so an empty window can show for a moment.

## CI

The `Rust` workflow runs on pull requests to `main` and on pushes to `main`.
It skips changes that touch only Markdown files, the `docs/` folder, `blood/**`, or the Blood workflow files.
The workflow has two jobs, `rust` and `rust-linux`.
The jobs run on `windows-latest` and `ubuntu-latest` runners.
Each job has a 45 minute limit. A new run cancels a superseded run of the same pull request.

Each job checks out the repository and installs the toolchain from `rust-toolchain.toml`.
The `rust` job runs these checks in order:

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

The `rust-linux` job checks formatting because one workspace call hits the Windows command line limit.
The `rust-linux` job runs these checks in order:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p raktar-server --bin raktar-server -- -D warnings
cargo test --workspace --no-fail-fast
```

The `rust-linux` job installs the Linux build packages through `.github/actions/linux-build-deps` before the Rust checks.
The `Repeat Rust test` and `App window run` Linux jobs use the same action.
The `rust-linux` job runs the checks and tests of `raktar-app`.
The job covers the `cfg(unix)` code and tests.
In `rust-linux`, the lint and test steps still run after a failed format check or lint.
In `rust`, the test step still runs after a failed lint.
Each step skips a cancelled run or a failed setup.

The `Rust macOS` workflow runs each day at 05:17 UTC and by manual dispatch.
It has the same 45 minute limit and pinned actions as the `Rust` workflow.
Its `rust-macos` job runs these checks in order on a `macos-latest` runner:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

The `macos-latest` image has the system libraries that GPUI needs.
The job installs no extra package.
The `rust-macos` job runs the checks and tests of `raktar-app`.
A pull request with `cfg(unix)` changes gets a manual run on its branch when a runner is free.

The `Swatinem/rust-cache` action caches the cargo registry and the `target` directory.
The cache key includes the Rust version, `Cargo.lock` and the workspace `Cargo.toml` files.
Each job restores the cache before the checks and saves it when the job ends.
A later run with the same key skips most dependency builds.

## Windows package

The `Windows package` workflow lives in `.github/workflows/windows-package.yml`.
It runs each day at 04:17 UTC, by manual dispatch, and from `Release` on a tag.
It does not run on each push to `main`.
The daily run builds only when `main` changed since the last successful daily package.
A manual run and a tag run always build.

The `changed` job runs only for the daily run.
It has `actions: read` and compares the `main` SHA with the last successful daily run.
The `package` job runs on `windows-latest` with `contents: read` only.
It builds `raktar`, `raktar-server` and `raktar-fake-agent` in the release profile with `--locked`.
It makes the third-party licence file with `cargo-about` 0.9.3 and `about.toml`.
The build stops when a library has an unknown or unaccepted licence.
The zip holds `raktar.exe`, `raktar-server.exe`, `LICENSE` and `THIRD-PARTY-LICENSES.txt`.
The zip has no top folder.
The file name is `raktar-<version>-windows-x64.zip`.
The file `raktar-<version>-windows-x64.zip.sha256` stands beside the zip.
The workflow keeps `raktar-fake-agent.exe` as a file of its own beside the zip and never inside it.
The fake agent stays an artifact and never goes on the release page.
The version comes from the workspace version in `Cargo.toml`.
A tag must be `v<version>`, or the build stops.
The `Release` workflow calls the package workflows on a tag.
Its `release` job waits for both package workflows, so a failed package stops the release.
Its `publish-package` job has `contents: write` only.
That job puts the Windows zip, the Linux `tar.gz` archive and their `.sha256` files on the release page.
Other runs keep the packages as artifacts of the run.
A manual run of the `Release` workflow builds both packages and makes no release.

The artifact names are:
- `raktar-<version>-windows-x64` holds the zip and its `.sha256` file.
- `raktar-fake-agent-<version>-windows-x64` holds `raktar-fake-agent.exe`.
- `app-window-run` holds the pictures and logs of the window check.

The release build of `raktar` has `windows_subsystem = "windows"` and opens no console window.
The server, the agents, Git and `taskkill` start with `CREATE_NO_WINDOW` (spec 01 B51).
The app log of #451 holds the panic text and the server log.
The package job runs the app window check with the programs of the unpacked zip.
It sets `APP_WINDOW_RUN_PROGRAMS_DIR` to the unpacked folder.
The fake agent comes from `target\release\raktar-fake-agent.exe` in that mode.
In that mode the check skips the pictures from the example programs.
The check uploads the `app-window-run` artifact.

## Linux package

The `Linux package` workflow lives in `.github/workflows/linux-package.yml`.
It runs each day at 04:37 UTC, by manual dispatch, and from `Release` on a tag.
It does not run on each push to `main`.
The daily run builds only when `main` changed since the last successful daily package.
A manual run and a tag run always build.

The `changed` job runs only for the daily run.
It has `actions: read` and compares the `main` SHA with the last successful daily run.
The `package` job runs on `ubuntu-22.04` with `contents: read` only.
That runner is the oldest Ubuntu runner that GitHub provides, so the binaries need glibc 2.35 or newer.
It builds `raktar`, `raktar-server`, `window_picture_check` and `linux_package_proof` in the release profile with `--locked`.
It checks the lowest required glibc version of `raktar` and `raktar-server` with `readelf` and fails above `GLIBC_2.35`.

The build makes the third-party licence file with `cargo-about` 0.9.3, `about-linux.toml` and `about-linux.hbs`.
The build stops when a library has an unknown or unaccepted licence.
The archive holds `raktar`, `raktar-server`, `LICENSE`, `THIRD-PARTY-LICENSES.txt`, `raktar-code.desktop` and `raktar-code.png`.
The archive has no top folder.
The file name is `raktar-<version>-linux-x64.tar.gz`, and its `.sha256` file stands beside it.
The workflow uploads `window_picture_check` and `linux_package_proof` in a separate artifact and never puts them in the archive.

Two clean proof jobs run in parallel after `package`, each with no Rust toolchain.
Each job downloads the archive and helpers, installs only the runtime libraries in `README.md`, checks `ldd`, checks SHA-256 and unpacks.
Each job runs `linux_package_proof verify-package` to check the exact six archive entries, file permissions and desktop keys.

The `prove` job runs in `ubuntu:26.04` and runs `linux_package_proof run --mode picture`.
It starts `raktar` under Xvfb, waits for the local server ready line and checks one picture with `window_picture_check`.
The `prove-glibc-235` job runs in `ubuntu:22.04` (glibc 2.35) and runs `linux_package_proof run --mode startup`.
It starts `raktar` under Xvfb, waits for the local server ready line, checks a clean exit with no leftover server and checks clean logs.

The artifact names are:
- `raktar-<version>-linux-x64` holds the `tar.gz` archive and its `.sha256` file.
- `linux-package-proof-helpers-<version>-linux-x64` holds `window_picture_check` and `linux_package_proof`.
- `linux-package-proof` holds the picture and logs of the `ubuntu:26.04` proof job.
- `linux-package-proof-glibc-235` holds the summary and logs of the `ubuntu:22.04` proof job.

## App window run

The `App window run` workflow starts the real app in a window on a `windows-latest` or `ubuntu-latest` runner.
It runs on each push to `main` that changes `crates/**`, `Cargo.toml`, `Cargo.lock` or `rust-toolchain.toml`.
It also runs on changes to `.github/workflows/app-window-run.yml`, `.github/scripts/app-window-run.ps1` or `.github/scripts/app-window-run/**`.
A push to `main` runs both Windows and Linux with the full check.
A new push to `main` cancels an older run of the same workflow for that ref.
It does not run on each pull request.
Start it by hand from the Actions tab, or run `gh workflow run app-window-run.yml --ref <branch>`.
Use the branch of a pull request to get a picture for that pull request.
The summary names the branch and the head SHA.
It has read-only contents permissions and no secret.
The job has a 30 minute limit.
The workflow pins each action to a full commit SHA.
The checkout keeps no git credentials.

The workflow builds `raktar` and `raktar-server` in the dev profile with the same cache action as the `Rust` workflow.
It sets `LOCALAPPDATA` to a new folder below the runner temp folder for the app process only.
The state home is the `raktar-code` folder inside that folder.
It waits up to 60 seconds for a window with the process `MainWindowHandle` and the title `Raktar Code`.
When the window has another title, the run names the title that it saw.
Then it waits 5 seconds for the connection view.
It takes a picture of the whole screen and a picture of the window alone.

The workflow closes the window with `CloseMainWindow`.
It waits up to 15 seconds for the app and the server to end.
A process that is still there is a failure and the script kills it.
It checks the app exit code 0 and the content of the placement file.
It reports the server process id and path before each close.

Before the second start, the script writes a placement file that fits the display.
It writes `device-preferences.json` with the dark appearance.
It checks that the second window size equals the written size.
It checks that the Win32 client origin is within 8 pixels of the written position on each axis.
It deletes the placement file after the window shows.

It checks that the window buttons are light on the dark palette.
It saves `screen-dark.png` and `window-dark.png`.
After the close, it checks that the app wrote the file with the same position and size.

Before the third start, the script writes a placement file outside every display.
It checks that the third window opens with the default size and closes it.

Before the fourth start, the script writes a placement file 700 logical pixels wide.
It checks that the fourth window has this size and saves the narrow window pictures.
It tries to send the sidebar shortcut with the Windows input functions.
It saves the open overlay picture when the runner sends the key.
It skips that picture when the runner sends no key.

A fatal startup error step checks spec 08 B5, E3 and A2 on Windows and on Linux.
It starts the app with `RAKTAR_SERVER_BIN` set to a missing file.
It checks that only the error window opens, with no main window and no server process.
It checks that the log records the startup error window and clicks Quit to end the app with code 0.

A top bar drag step checks spec 08 B11 and A5 on Windows and on Linux.
It drags the window at free space on the top bar and checks that the window moves.
It then drags starting on the sidebar control of the top bar and checks that the window does not move.
When a runner cannot drag reliably, the summary states that limit and the run goes on.

The summary of the run lists each measured fact.
The artifact holds the pictures, the logs, the placement files and the two programs.

The workflow keeps the artifact for 7 days.
The upload also runs after a failed check.

The workflow also walks the short run of `docs/manual-checks.md` with the built app, the real server and the test agent.
Use the `short_run` input to choose `on`, `off` or `only`.
The default is `on`.
Use the `profile` input to choose `debug` or `release`.
The default is `debug`.
Use the `system` input to choose `windows`, `linux` or `both`.
The default is `windows`.
Use the `quiet_wait` input to run the 305 second quiet connection check.
The default is `false`.
Push runs on `main` and `short_run=only` runs skip the quiet connection check.
When `quiet_wait` is `true`, both Windows and Linux keep the app and server connected for 305 seconds without input.
The `window_picture_check quiet-wait` command waits for a stable socket list, holds 305 seconds and proves no reconnect happens.
After the wait, the run sends `answer` to the fake agent and confirms the kept socket stays open.
This step covers spec 02 B168 to B170 and spec 14 B3 and B139 to B141.
On Windows, the `console_window_watch` example of `raktar-win32` listens for new or shown console windows with `SetWinEventHook`.
It runs from app start to app close during the file diff step and the short run.
A self-test step opens a 10 millisecond console window and runs `verify-self-test` on `check-log` to confirm the hook catches it.
The Linux job runs the app in a real window on X11 and on Wayland.
It runs `openbox` and composited `xfwm4` under `Xvfb`, and headless `sway` on Wayland, with Mesa software drivers and `fonts-dejavu-core`.
Run `gh workflow run app-window-run.yml --ref <branch> -f system=linux` to run the Linux window check alone.
Run `gh workflow run app-window-run.yml --ref <branch> -f short_run=only -f profile=release` to check the release GUI binary with no console window.
Run `gh workflow run app-window-run.yml --ref <branch> -f quiet_wait=true -f system=both` to prove the 305 second quiet connection check on both systems.
Steps that need a real agent stand as not possible here.
Steps that need an eye for colour or glyph checks stand as picture only.
The script scans the logs and summary file for secret values and pass parameters.

When the runner cannot draw a GPUI window, the run fails and the summary holds the error text and the app output.
The script tries at most two settings.
The second setting is `GPUI_DISABLE_DIRECT_COMPOSITION=1`.

The workflow proves spec 08 A1 for the start order, the visible main window and the app close.
It proves spec 08 A2 for a fatal startup error, the error dialog and quit.
It proves part of A4 for the saved placement file and the restored position and size.
It proves part of A5 for the light window buttons on the dark palette and for top bar drag.
It proves part of A6 for the app and server quit on window close.
It does not check boot screen timing, migration progress, resize on Windows or display removal.
It does not check the macOS keep or every pixel of a picture.
The pictures show the wide window, the narrow window, the fatal startup dialog and the open overlay when the key press works.
It does not run on each pull request.

The package job runs the same steps with the programs of the unpacked package.
It sets `APP_WINDOW_RUN_PROGRAMS_DIR` to that folder.
The scripts take `raktar.exe` and `raktar-server.exe` from that folder when `APP_WINDOW_RUN_PROGRAMS_DIR` has a value.
In that mode the fake agent comes from `target\release\raktar-fake-agent.exe`.
A missing program stops the run with an error that names its path.
In this mode the run skips the pictures from the example programs.

## Blood trial

The decision of 24 December 2026 is: stay in Rust, watch Blood.
All app code stays in Rust.
The small Blood parts stay in `blood/` with their tests.
The next trial starts when a Blood release has a Windows download.
Issue #8 is the place for the next trial.
The Blood parts use the pinned Blood compiler `0.0.19`.

### What the first trial proved

- A small host part works on Linux and Windows.
  It starts a program, reads its output and ends it with its children at a time limit.
- The ordered end of a process group works on Linux.
  It needs an FFI entry in the manifest.
- The Windows compiler builds from source on a GitHub runner.
  The build needs about 12 GiB of memory.

### What it did not test

- An agent that runs for hours.
- Terminals.
- macOS.

### Known defect

Blood keeps only 8 bits of an exit code on Windows.
A program that ends with 256 reads as 1, and one that ends with 300 reads as 44.
The other Windows limits are in [Known limits on Windows](#known-limits-on-windows).

### Install on Linux

These steps ran on a GitHub `ubuntu-latest` runner in the `Blood` workflow.
A Linux x86-64 host needs x86-64-v3 and glibc 2.27 or newer.
Blood needs Clang 16 or later.
The runner has Clang 21 on `PATH`, so it sets no `BLOOD_CC`.
A host with Clang 16 or later on `PATH` runs no Clang setup step.

Run these commands as a normal user:

```sh
set -eu
version=0.0.19
archive=blood-$version-linux-x86_64.tar.gz
sha256=1ed9c1a22f26a5de04901a0cd2ac4e5dc86fc74dc1151231d30cc01f88a1b9c8
base=https://github.com/anomalyco/blood/releases/download/v$version
install_dir="$HOME/.local/blood"
mkdir -p "$install_dir"
curl -fsSL --proto '=https' "$base/$archive" -o "$install_dir/$archive"
echo "$sha256  $install_dir/$archive" | sha256sum -c -
tar -xzf "$install_dir/$archive" -C "$install_dir"
rm "$install_dir/$archive"
if [ ! -x "$install_dir/blood" ] || [ ! -s "$install_dir/std-store/sysroot.k2" ]; then
  echo "Blood archive is incomplete" >&2
  exit 1
fi
```

The archive holds `blood` and its `std-store/` folder at the root.
Keep both in the same folder.
Do not add the folder to a shell profile.
The workflow adds `$HOME/.local/blood` to the runner `GITHUB_PATH` file.
In a local shell, set `PATH` for each command:

```sh
PATH="$HOME/.local/blood:$PATH" blood --version
```

From the repository root, run the checks in `blood/`:

```sh
cd blood
PATH="$HOME/.local/blood:$PATH" blood check
PATH="$HOME/.local/blood:$PATH" blood lint
PATH="$HOME/.local/blood:$PATH" blood test
```

These commands match the check, lint and test steps of the `Blood` workflow.

### WSL

The WSL steps are not run.
GitHub proves Linux.
The planned steps include a Clang `23.1.5-1` unpack into `~/.local/blood-clang` without root.
The WSL setup and its times have no proof.

### Linux check

The `Blood` workflow lives in `.github/workflows/ci-blood.yml`.
It runs on pull requests to `main` and pushes to `main` that touch `blood/**` or the workflow.
It also runs by manual dispatch.
The job uses `ubuntu-latest` with a 30 minute limit and read-only contents.
The checkout step keeps no git credentials.
It pins each action to a full commit SHA.
It prints the Clang version and fails below Clang 16.
It downloads the `0.0.19` archive and checks the pinned SHA-256 value.
It runs `blood check`, `blood lint` and `blood test` in `blood/`.
It runs no cargo command.
The `Run Blood tests` step fails when fewer than 24 tests execute.
Change the expected number in `.github/workflows/ci-blood.yml` when the test count changes.
A manual dispatch has a `test_filter` input with an empty default.
With a value, the job skips the check, lint, build and capture steps.
It runs only `blood test -k` with that value.
The value enters through an environment variable.
With no value, the steps match push and pull request runs.

### Build the Windows compiler

The `Blood Windows build` workflow lives in `.github/workflows/blood-windows-build.yml`.
A manual dispatch with an empty `compiler_run_id` builds the compiler.
The workflow checks out the Blood source at the pinned tag `v0.0.19`.
The `ir` job runs on `ubuntu-latest` and writes the Windows IR.
The `windows` job runs on `windows-2025` and builds the compiler and the std-store.
A build takes 21 to 30 minutes.
Peak memory is about 12 GiB on both runners.
The log lists memory in MiB.
To load the source on Linux takes 11.9 to 12.2 GiB.
To build the real compiler on Windows takes 10.2 to 11.8 GiB.
The workflow uploads the compiler as artifact `blood-windows-x86_64-0.0.19`.
The artifact stays 7 days.

### Test the Windows host package

The test job is `windows-host` in the `Blood Windows build` workflow.
It runs when `compiler_run_id` is not empty.
Start it by manual dispatch with two inputs:

- `compiler_run_id` holds the run id of the compiler artifact.
- `compiler_digest` holds the SHA-256 digest of that artifact.

The default `compiler_digest` is the digest of run `51334940423`.
Read the digest of a new run in its artifacts list.
For example, run `gh api "repos/<owner>/<repo>/actions/runs/<run-id>/artifacts"`.
The artifact of run `51334940423` ends on 30 December 2026.
After that date, run the workflow without inputs and read the new digest.
The test job checks the artifact digest and each SHA-256 value in `SHA256SUMS.txt`.
It runs `blood check`, `blood lint` and `blood test` on the `windows_host` package.
It also checks the whole `blood` workspace and builds the `capture` package.
The `Test the host package` step fails when fewer than 6 tests execute.
Change the expected number in `.github/workflows/blood-windows-build.yml` when the test count changes.

### Windows host steps

The steps ran on 24 December 2026 on the development host.
The host used the Build Tools 2019 and LLVM 21.1.8.
A script ran the commands with the same variables.
The script gave each workspace its own store folder.
It used at most 4 Blood jobs and a priority below normal.

The table gives the measured time and peak memory.

| Step on the host, first time | Time | Peak memory | Result |
|:---|---:|---:|:---|
| Build of `capture` | 3.6 s | 334 MiB | passed |
| Tests of `windows_host` | 14.4 s | 354 MiB | 6 of 6 passed |
| Test of a new package | 1.6 s | 194 MiB | 1 of 1 passed |
| Build of a new package | 2.0 s | 231 MiB | passed |

The numbers come from one run.
The script sampled memory about every 50 ms.
The Blood store was clean at the start.
21 of the 22 tests of `capture` need Linux.
The test of the whole workspace at once has no result.
It reached 552 MiB, above the 512 MiB limit, so the script stopped it.

Each workspace needs its own `BLOOD_DB` folder.
With a shared folder, Blood warned on its error output.
It tested another package from its cache and still ended with code 0.
The warning names the workspace that owns the store.
The warning line starts with this text:

```text
warning: BLOOD_DB '...' belongs to workspace '...'
```

Compare `picked=` with the number of tests in the package.
A lower number means that Blood tested something else.
`cached=` alone is normal for a second run with no change.
For a proof, use a new store folder, so that `executed=` equals `picked=`.
For example, `windows_host` has 6 tests, and this false result shows `picked=1`:

```text
ok listed=0 picked=1 executed=0 passed=1 failed=0 skipped=0 refused=0 cached=1
```

Use these placeholders in the steps:

- `<owner>` and `<repo>` name the GitHub owner and repository.
- `<download-dir>` is a new empty folder for downloaded files.
- `<llvm-dir>` is a new empty folder for LLVM 21.1.8.
- `<artifact-dir>` is a new empty folder for the compiler artifact.
- `<blood-state>` is a folder for the Blood stores and caches.
- `<workspace>` is the folder name of the workspace for the Blood command.
- `<msvc>` is the MSVC tools folder for version 14.29.30133.
- `<sdk>` is the Windows SDK folder for version 10.0.22000.0.

Unpack LLVM 21.1.8 as a portable copy:

```powershell
$downloadDir = '<download-dir>'
$llvmDir = '<llvm-dir>'
$archive = 'clang+llvm-21.1.8-x86_64-pc-windows-msvc.tar.xz'
$url = "https://github.com/llvm/llvm-project/releases/download/llvmorg-21.1.8/$archive"
$sha256 = '749d22f565fcd5718dbed06512572d0e5353b502c03fe1f7f17ee8b8aca21a47'
curl.exe -fsSL --retry 3 --retry-delay 5 --proto '=https' -o "$downloadDir\$archive" $url
$got = (Get-FileHash -LiteralPath "$downloadDir\$archive" -Algorithm SHA256).Hash.ToLowerInvariant()
if ($got -ne $sha256) { throw 'LLVM SHA-256 mismatch' }
tar.exe -xf "$downloadDir\$archive" --strip-components=1 -C $llvmDir
& "$llvmDir\bin\clang.exe" --version
```

Run these artifact commands from a clone of this repository:
Set `GH_TOKEN` to a token that can read Actions in this repository.

```powershell
$artifactDir = '<artifact-dir>'
$artifactDigest = 'sha256:df65a15dc419b2b846fd4268484d1d0f8c5cc33dd9d2e4c66c6080231887b09d'
$got = gh api "repos/<owner>/<repo>/actions/artifacts/17666175819" --jq '.digest'
if ($got -ne $artifactDigest) { throw 'Artifact digest mismatch' }
gh run download 51334940423 --name blood-windows-x86_64-0.0.19 --dir $artifactDir
$lines = Get-Content -LiteralPath "$artifactDir\SHA256SUMS.txt"
foreach ($line in $lines) {
    if ($line -notmatch '^([0-9a-f]{64})  (.+)$') { throw "Bad SHA256SUMS line: $line" }
    $want = $Matches[1]
    $file = Join-Path $artifactDir ($Matches[2] -replace '/', '\')
    $got = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($got -ne $want) { throw "SHA-256 mismatch for $($Matches[2])" }
}
```

Set these variables for one process:

```powershell
$env:PATH = "<llvm-dir>\bin;<msvc>\bin\Hostx64\x64;<sdk>\bin\10.0.22000.0\x64;$env:PATH"
$env:BLOOD_CC = "<llvm-dir>\bin\clang.exe"
$env:INCLUDE = "<msvc>\include;<msvc>\ATLMFC\include;<sdk>\Include\10.0.22000.0\ucrt;<sdk>\Include\10.0.22000.0\um;<sdk>\Include\10.0.22000.0\shared;<sdk>\Include\10.0.22000.0\winrt;<sdk>\Include\10.0.22000.0\cppwinrt"
$env:LIB = "<msvc>\lib\x64;<msvc>\ATLMFC\lib\x64;<sdk>\Lib\10.0.22000.0\ucrt\x64;<sdk>\Lib\10.0.22000.0\um\x64"
$env:BLOOD_DB = "<blood-state>\store-<workspace>"
$env:BLOOD_OBJ_CACHE = "<blood-state>\objs"
$env:BLOOD_PKG_CACHE = "<blood-state>\pkgs"
$env:BLOOD_JOBS = '4'
$env:BLOOD_THREADS = '4'
```

Set a different `BLOOD_DB` folder for each workspace.
Remove `BLOOD_STD_STORE`, `BLOOD_LLVM_DLL`, `BLOOD_LIBLLVM` and `BLOOD_WIN_DIRECT_LLD` if they are set.
Run the Blood commands in the same process.

### Known limits on Windows

The exit code limit is in [Known defect](#known-defect).
`cmd.exe` needs the raw argument form.

### Remove the install

These removal steps are not run yet.
Run these commands as a normal user:

```sh
chmod -R u+rwX "$HOME/.local/blood"
rm -rf "$HOME/.local/blood"
rm -rf "$HOME/.cache/blood"
```

To remove the local store of this repository, run `rm -rf blood/.blood`.
