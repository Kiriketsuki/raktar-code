# Raktar Code Toolchain

This page lists the Windows toolchain for Raktar Code.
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

The Windows toolchain uses the MSVC host target.
The repository toolchain file pins channel 1.100.1 and both components.
On a Windows host with a GNU default, the directory override selects the MSVC host.
A Linux or macOS host uses the same channel with its own host.
GPUI 0.3.0 provides the UI and window types.
gpui_platform 0.3.0 selects the Win32 and Direct3D 11 backend.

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

Check formatting and lints:

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
```

Run the app:

```powershell
cargo run --bin raktar
```

The app opens one empty window titled Raktar Code.
Closing the window exits the process with code 0.

## CI

The `Rust` workflow runs on pull requests to `main` and on pushes to `main`.
It skips changes that touch only Markdown files or the `docs/` folder.
The workflow has two jobs, `rust` and `rust-linux`.
The jobs run on `windows-latest` and `ubuntu-latest` runners.
Each job has a 45 minute limit. A new run cancels a superseded run of the same pull request.

Each job checks out the repository and installs the toolchain from `rust-toolchain.toml`.
The `rust` job runs these checks in order:

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The `rust-linux` job runs these checks in order:

```sh
cargo clippy --workspace --exclude raktar-app --all-targets -- -D warnings
cargo test --workspace --exclude raktar-app
```

`raktar-app` stays out of `rust-linux`. See issue #189 for the follow-up.
The `rust-linux` job covers the `cfg(unix)` code and tests.

The `Rust macOS` workflow runs each day at 05:17 UTC and by manual dispatch.
It has the same 45 minute limit and pinned actions as the `Rust` workflow.
Its `rust-macos` job runs these checks in order on a `macos-latest` runner:

```sh
cargo clippy --workspace --exclude raktar-app --all-targets -- -D warnings
cargo test --workspace --exclude raktar-app
```

`raktar-app` stays out of `rust-macos`. See issue #189 for the follow-up.
A pull request with `cfg(unix)` changes gets a manual run on its branch when a runner is free.

The `Swatinem/rust-cache` action caches the cargo registry and the `target` directory.
The cache key includes the Rust version, `Cargo.lock` and the workspace `Cargo.toml` files.
Each job restores the cache before the checks and saves it when the job ends.
A later run with the same key skips most dependency builds.

## Blood trial

Product code stays Rust during the trial.
All Blood code lives under `blood/`.
The trial uses the pinned Blood compiler `0.0.19`.

### Install on Linux

A Linux x86-64 host needs x86-64-v3 and glibc 2.27 or newer.
Blood needs Clang 16 or later.
A host with Clang 16 or later on `PATH` sets no `BLOOD_CC` and runs no Clang setup step.
Blood uses that Clang and its default library paths.

Run these commands as a normal user.
The download folder must be new and empty.

```sh
set -eu
version=0.0.19
archive=blood-$version-linux-x86_64.tar.gz
base=https://github.com/anomalyco/blood/releases/download/v$version
sha256=1ed9c1a22f26a5de04901a0cd2ac4e5dc86fc74dc1151231d30cc01f88a1b9c8
downloads=$(mktemp -d)
cd "$downloads"
curl -fsSL "$base/$archive" -o "$archive"
curl -fsSL "$base/SHA256SUMS.txt" -o SHA256SUMS.txt
line=$(grep "  $archive\$" SHA256SUMS.txt)
test "$line" = "$sha256  $archive"
printf '%s\n' "$line" | sha256sum -c -
test ! -e "$HOME/.local/blood"
mkdir -p "$HOME/.local/blood"
tar -xzf "$archive" -C "$HOME/.local/blood"
rm -rf "$downloads"
```

The archive holds `blood` and its `std-store/` folder at the root.
Keep both in the same folder.
Do not add the folder to a shell profile.
Set `PATH` for each command:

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

### Linux check

The `Blood` workflow lives in `.github/workflows/ci-blood.yml`.
It runs on pull requests to `main` and pushes to `main` that touch `blood/**` or the workflow.
It also runs by manual dispatch.
The job uses `ubuntu-latest` with a 30 minute limit and read-only contents.
It pins each action to a full commit SHA.
It prints the Clang version and fails below Clang 16.
It downloads the `0.0.19` archive and checks the pinned SHA-256 value.
It runs `blood check`, `blood lint` and `blood test` in `blood/`.
It runs no cargo command.

### Remove the install

Run these commands as a normal user:

```sh
chmod -R u+rwX "$HOME/.local/blood"
rm -rf "$HOME/.local/blood"
rm -rf "$HOME/.cache/blood"
```

To remove the local store of this repository, run `rm -rf blood/.blood`.
