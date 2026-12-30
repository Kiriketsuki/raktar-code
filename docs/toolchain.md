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
It builds `raktar`, `raktar-server`, `window_picture_check` and `linux_package_proof` in the release profile with `--locked`.
The build checks each release program with `packaging/check-linux-elf.sh`.
It rejects missing or invalid version information and any requirement above `GLIBC_2.35`.

The build makes the third-party licence file with `cargo-about` 0.9.3, `about-linux.toml` and `about-linux.hbs`.
The build stops when a library has an unknown or unaccepted licence.
The archive holds `raktar`, `raktar-server`, `LICENSE`, `THIRD-PARTY-LICENSES.txt`, `raktar-code.desktop` and `raktar-code.png`.
The archive has no top folder.
The file name is `raktar-<version>-linux-x64.tar.gz`, and its `.sha256` file stands beside it.
The workflow keeps the proof helpers in a separate artifact.

Two clean proof jobs run in parallel after `package`, each with no Rust toolchain.
Each job downloads the archive and helpers, installs only the runtime libraries in `README.md`, checks SHA-256 and unpacks the archive.
Each job reads the full `ldd` output for each program and both helper programs.
The proof rejects a failed command, empty stdout or any output on stderr.
It also rejects missing libraries and shared crypto libraries, with or without the `lib` prefix.
Each job runs `linux_package_proof verify-package` to check the exact six archive entries, file permissions and desktop keys.

The `prove` job runs in `ubuntu:26.04` and runs `linux_package_proof run --mode picture`.
It starts `raktar` under Xvfb, waits for the local server ready line and checks one picture with `window_picture_check`.
The `prove-glibc-235` job runs in `ubuntu:22.04` (glibc 2.35) and runs `linux_package_proof run --mode startup`.
It starts `raktar` under Xvfb, waits for the local server ready line, checks a clean exit with no leftover server and checks clean logs.

The artifact names are:
- `raktar-<version>-linux-x64` holds the `tar.gz` archive and its `.sha256` file.
- `linux-package-proof-helpers-<version>-linux-x64` holds `window_picture_check`, `linux_package_proof` and `linux-package-ldd.sh`.
- `linux-package-proof` holds the picture and logs of the `ubuntu:26.04` proof job.
- `linux-package-proof-glibc-235` holds the summary and logs of the `ubuntu:22.04` proof job.

## App window run

The `App window run` workflow starts the real app in a window on a `windows-latest` or `ubuntu-latest` runner.
It runs on each push to `main` that changes `crates/**`, `Cargo.toml`, `Cargo.lock` or `rust-toolchain.toml`.
It also runs on changes to `.github/workflows/app-window-run.yml`, `.github/scripts/app-window-run.ps1`, `.github/scripts/app-window-run/**` or `packaging/linux-package-ldd.sh`.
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

`blood/workspace.blood` pins `capture`, `group_signal` and `windows_host` to [Blood 0.0.23](https://github.com/anomalyco/blood/releases/tag/v0.0.23).
This release rejects older workspace pins.
It includes official x86-64 archives for Linux and Windows.
Windows support remains experimental.

All app code stays in Rust.
The Blood packages and their tests stay in `blood/`.
Issue #8 tracks the trial.

### What the first trial proved

- A small host part works on Linux and Windows.
  It starts a program, reads its output and ends it with its children at a time limit.
- The ordered end of a process group works on Linux.
  It needs an FFI entry in the manifest.
- The Windows compiler builds from source on a GitHub runner.
  The build needs about 12 GiB of memory.

The first trial did not test long agent sessions, terminals or macOS.
The manual `Blood Windows build` workflow in `.github/workflows/blood-windows-build.yml` keeps the original source build.
The steps below use the release archives.

### Workspace stores and test results

Blood 0.0.23 keeps the workspace store in `<cache>/v1/ws/<key>/f36/` and locked packages in `<cache>/v1/pkgs/`.
The default cache root is `~/.cache/blood` on Linux and `%LOCALAPPDATA%\blood\cache` on Windows.
`BLOOD_CACHE_DIR` selects another root.
Removing a worktree or its `.blood/` folder leaves the cache in place.

For a clean run, set `BLOOD_DB` to a new folder outside the checkout.
Give each workspace its own folder, including each copy that you stage for tests.
A shared store can return test results from another workspace with exit code 0.
Keep the same store for commands in one workspace.

Set `BLOOD_NO_VERDICT_CACHE=1` to run the tests again.
Check `executed=` in the result line against the expected count.
A cached test can increase `passed=` without increasing `executed=`.

### Install on Linux

Use an x86-64-v3 host with glibc 2.27 or later and Clang 16 or later.
Run these commands as a normal user in a shell with Clang on `PATH`.
Keep the executable and `std-store/` together at the archive root.

```sh
set -eu
archive=blood-0.0.23-linux-x86_64.tar.gz
sha256=22bc7b4896607dfc0d69dab91db54416b94367b81646e77d12054f682866ec9a
base=https://github.com/anomalyco/blood/releases/download/v0.0.23
install_dir="$HOME/.local/blood/0.0.23"
mkdir -p "$HOME/.local/blood"
mkdir "$install_dir"
curl -fsSL --retry 3 --proto '=https' "$base/$archive" -o "$install_dir/$archive"
echo "$sha256  $install_dir/$archive" | sha256sum -c -
tar -xzf "$install_dir/$archive" -C "$install_dir"
test -x "$install_dir/blood"
test -s "$install_dir/std-store/sysroot.k2"
export PATH="$install_dir:$PATH"
blood --version
```

From the repository root, run the checks in the same shell.
Expect 24 tests on Linux.

```sh
cd blood || exit 1
run_dir=$(mktemp -d)
export BLOOD_DB="$run_dir/db"
export BLOOD_NO_VERDICT_CACHE=1
blood check
blood lint
blood test
blood build capture.main -o "$run_dir/raktar-capture"
```

### Install on Windows

Use an x64 developer PowerShell session with MSVC and the Windows SDK.
The development host uses MSVC 14.29.30133 and Windows SDK 10.0.22000.0.
If the developer shell cannot find Build Tools 2019, set these paths in PowerShell.

```powershell
$msvc = 'C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Tools\MSVC\14.29.30133'
$sdk = 'C:\Program Files (x86)\Windows Kits\10'
$headers = "$sdk\Include\10.0.22000.0"
$libs = "$sdk\Lib\10.0.22000.0"
$env:PATH = @("$msvc\bin\Hostx64\x64", "$sdk\bin\10.0.22000.0\x64", $env:PATH) -join [IO.Path]::PathSeparator
$env:INCLUDE = @("$msvc\include", "$headers\ucrt", "$headers\um", "$headers\shared") -join [IO.Path]::PathSeparator
$env:LIB = @("$msvc\lib\x64", "$libs\ucrt\x64", "$libs\um\x64") -join [IO.Path]::PathSeparator
```

If you already have LLVM 21.1.8, set `$llvmDir` to its root and skip the LLVM download.

```powershell
$ErrorActionPreference = 'Stop'
$llvmDir = Join-Path $HOME '.local\llvm-21.1.8'
$archive = 'clang+llvm-21.1.8-x86_64-pc-windows-msvc.tar.xz'
$url = "https://github.com/llvm/llvm-project/releases/download/llvmorg-21.1.8/$archive"
$sha256 = '749d22f565fcd5718dbed06512572d0e5353b502c03fe1f7f17ee8b8aca21a47'
$file = Join-Path ([IO.Path]::GetTempPath()) $archive
curl.exe -fsSL --retry 3 --proto '=https' -o $file $url
if ($LASTEXITCODE -ne 0) { throw 'LLVM download failed' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $sha256) { throw 'LLVM SHA-256 mismatch' }
New-Item -ItemType Directory -Path $llvmDir | Out-Null
tar.exe -xf $file --strip-components=1 -C $llvmDir
if ($LASTEXITCODE -ne 0) { throw 'LLVM unpack failed' }
```

Download the Blood ZIP and check its SHA-256 digest before you unpack it.
Keep `bin\blood.exe` and `share\blood\std-store\sysroot.k2` in their original folders.

```powershell
$ErrorActionPreference = 'Stop'
$root = Join-Path $HOME '.local\blood\0.0.23'
$archive = 'blood-0.0.23-windows-x86_64.zip'
$base = 'https://github.com/anomalyco/blood/releases/download/v0.0.23'
$sha256 = '5db3eb5c56217271f373b0000e5e6f8943a2eb22bf043af9d9da8aa95a2869dc'
$zip = Join-Path ([IO.Path]::GetTempPath()) $archive
curl.exe -fsSL --retry 3 --proto '=https' "$base/$archive" -o $zip
if ($LASTEXITCODE -ne 0) { throw 'Blood download failed' }
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) { throw 'Blood SHA-256 mismatch' }
if (Test-Path -LiteralPath $root) { throw 'Choose a new Blood folder' }
Expand-Archive -LiteralPath $zip -DestinationPath $root
foreach ($file in 'bin\blood.exe', 'share\blood\std-store\sysroot.k2') {
    if ((Get-Item -LiteralPath "$root\$file").Length -le 0) { throw "Empty Blood file $file" }
}
```

Set these variables for this session only.
Run the checks from the repository root.
Expect eight `windows_host` tests and three portable `capture` tests.

```powershell
$env:PATH = @("$llvmDir\bin", "$root\bin", $env:PATH) -join [IO.Path]::PathSeparator
$env:BLOOD_CC = "$llvmDir\bin\clang.exe"
foreach ($name in 'BLOOD_STD_STORE','BLOOD_LLVM_DLL','BLOOD_LIBLLVM','BLOOD_WIN_DIRECT_LLD') {
    [Environment]::SetEnvironmentVariable($name, $null, 'Process')
}
$runDir = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Path $runDir | Out-Null
$env:BLOOD_DB = "$runDir\db"
$env:BLOOD_NO_VERDICT_CACHE = '1'
$env:BLOOD_JOBS = '2'
$env:BLOOD_THREADS = '2'
Set-Location blood
blood --version
blood check
blood lint
blood test windows_host
blood test capture
blood build capture.main -o "$runDir\raktar-capture.exe"
```

### Known limits on Windows

Blood 0.0.23 still stores ordinary exit codes in eight bits.
For a nonzero code with a zero low byte, Blood returns 1.
The Windows host tests start PowerShell with `[Environment]::Exit` and check the result of `IoChild.wait`.

| Windows exit code | Blood result | Capture reply field `exit_code` |
| ---: | --- | ---: |
| 7 | `Code(7)` | `7` |
| 255 | `Code(255)` | `255` |
| 256 | `Code(1)` | `1` |
| 300 | `Code(44)` | `44` |
| -1073741510 | `Signal(2)` | `null` |

The last value is the Windows Ctrl+C status.
For arguments with quotes, `cmd.exe` needs the raw argument form.

### Blood workflow

The `Blood` workflow lives in `.github/workflows/ci-blood.yml`.
It runs on pull requests to `main` and pushes to `main` that change `blood/**`, the workflow or the Windows toolchain action.
Both jobs verify the release archive before use.
Each job has a 30 minute limit, read-only contents and a fresh `BLOOD_DB` in the runner temp folder.
The checkout keeps no credentials.

- `blood-linux` runs on `ubuntu-latest`.
  It checks Clang, then runs `blood check`, `blood lint` and `blood test` on the workspace.
  It requires at least 24 tests, with 22 from `capture` and two from `group_signal`.
  It builds `capture.main` and checks both output streams, exit code 7, a timeout and invalid JSON.
  It also checks the length and overflow flags of a 16 MiB capture.
- `blood-windows` runs on `windows-latest` with LF line endings.
  The `windows-build-toolchain` action sets up MSVC and LLVM 21.1.8.
  The job checks and lints `windows_host` and the whole workspace.
  It requires at least eight `windows_host` tests and three `capture` tests.
  It builds `capture.main` and checks both output streams, exit code 7, a timeout and batch file refusal.

Update the minimum counts when the tests change.
A manual run with a nonempty `test_filter` runs only `blood test -k` on Linux.
At least one matching test must execute.
An empty filter runs both jobs.
