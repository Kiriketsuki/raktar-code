# Blood packaging and proof helpers

Use this guide for [Stages 3 and 4](architecture.md#safe-retirement-of-crates).
Stage 3 builds separate Blood candidates alongside the Rust packages.
Stage 4 rehearses both releases without publication.
The [current package workflows](toolchain.md#windows-package) still build Rust and read Cargo.

## Check the version and assets

Use the root [`VERSION`](../VERSION) file as the single version source for Blood.
Write `MAJOR.MINOR.PATCH` or `MAJOR.MINOR.PATCH-prerelease` and one final LF.
For example, `0.2.0-rc.1` is a valid SemVer prerelease.
Use only ASCII letters, digits and hyphens in each dot-separated prerelease identifier.
Reject empty identifiers, leading zeros in numeric fields, build metadata and extra whitespace.

Use Python 3.11 or later for both checks.
On Ubuntu 22.04, select that Python version before you run the Bash command.
The checks use the standard `tomllib` parser to read `Cargo.toml` while the file exists.
Set `workspace.package.version` to one string that matches `VERSION`.
The parser rejects invalid TOML and duplicate keys.
A release tag must match `v<VERSION>` exactly, including case.
From the repository root, run the check for your platform.
Omit the tag argument for a branch build.

```powershell
.\packaging\check-assets.ps1 -Tag v0.1.0
```

```bash
bash packaging/check-assets.sh --tag v0.1.0
```

Both scripts reject missing or empty assets.
They check the desktop entry and Windows resource even after the Rust files leave the repository.
While `crates/raktar-app/` exists, they also compare both icons and the desktop entry byte for byte.
After that comparison, the checks read the desktop entry as UTF-8 without a byte order mark.
Use LF line endings. The checks reject CR and NUL bytes.
Keep the nine keys in `[Desktop Entry]` with their exact case and values.
The checks reject duplicate keys and extra keys.

| File under [`packaging/`](../packaging/) | Use |
| --- | --- |
| `windows/raktar.ico` | Embed the app icon in `raktar.exe`. |
| `windows/raktar.rc` | Compile the icon and `VERSIONINFO` from the same directory. |
| `windows/make-icon.ps1` | Regenerate the adjacent icon on Windows with Segoe UI. |
| `linux/raktar-code.png` | Supply the desktop icon at 256 by 256 pixels. |
| `linux/raktar-code.desktop` | Launch `raktar` with icon and window class `raktar-code`. |

To test either command on temporary copies, run `python3 packaging/test_check_assets.py bash` or `python packaging/test_check_assets.py pwsh`.
For Windows PowerShell, replace `pwsh` with `powershell`.

## Stage 3. Build parallel candidates

Build `raktar_app` and `raktar_server` with the [verified Blood toolchain](architecture.md#blood-0023-evidence-and-limits).
Add `raktar_tool_helper` for Slice 2.
Keep each app beside its server.
Use separate state homes for each build.
Keep the Rust builds and their checks active.

### Windows version resource

Generate a temporary `version.rc` from `VERSION` in the build directory.
Use a file to keep the shell from stripping quotes around the version text.
Use the three numeric fields and a zero build number.
Windows stores each numeric field as an unsigned 16-bit integer.
Keep the major, minor and patch numbers between 0 and 65535 inclusive.
Keep the full version, including any prerelease, in `RAKTAR_VERSION_TEXT`.
Put all preprocessor directives in the temporary file.
The checks ignore comments and reject preprocessor directives in `raktar.rc`.
For `0.1.0`, the file contains these lines.

```rc
#define RAKTAR_VERSION_MAJOR 0
#define RAKTAR_VERSION_MINOR 1
#define RAKTAR_VERSION_PATCH 0
#define RAKTAR_VERSION_BUILD 0
#define RAKTAR_VERSION_TEXT "0.1.0"
#include "raktar.rc"
```

Set `$work` to the absolute build directory.
Run the Windows SDK compiler from `packaging/windows/` so it finds both `raktar.rc` and `raktar.ico`.

```powershell
rc.exe /nologo /i . /fo "$work\raktar.res" "$work\version.rc"
```

Link `raktar.res` into the app.
Check the icon, original filename, file version and product version in the linked executable.

Use `-CompileResource` on the Windows package command to run this step in a temporary directory.
The command keeps `raktar.res` in `-WorkDir`, or in `-OutDir` when you omit `-WorkDir`.
Use `-ResourceOut` for a separate `.res` path and `-RcPath` for a specific resource compiler.
The command archives the supplied executables unchanged.
After you link the resource, package the linked app again.

### Candidate archives

Use the prefix `raktar-blood-` to keep candidates separate from release files.
Replace `<VERSION>` with the full version without the tag prefix.

| Target | Candidate | Release name after the switch |
| --- | --- | --- |
| Windows x64 | `raktar-blood-<VERSION>-windows-x64.zip` | `raktar-<VERSION>-windows-x64.zip` |
| Linux x64 | `raktar-blood-<VERSION>-linux-x64.tar.gz` | `raktar-<VERSION>-linux-x64.tar.gz` |

Put each file at the archive root.
Reject directories, links, duplicate names and extra entries.
Build `THIRD-PARTY-LICENSES.txt` from the dependencies of the target build.
Stop if a licence is unknown or unacceptable.
Keep the fake agent, tests, proof helpers and proof results outside both archives.

| Target | Slice | Count | Exact entries |
| --- | --- | ---: | --- |
| Windows x64 ZIP | 1 | 4 | `raktar.exe`, `raktar-server.exe`, `LICENSE`, `THIRD-PARTY-LICENSES.txt` |
| Windows x64 ZIP | 2 | 5 | `raktar.exe`, `raktar-server.exe`, `raktar-tool-helper.exe`, `LICENSE`, `THIRD-PARTY-LICENSES.txt` |
| Linux x64 tar.gz | 1 | 6 | `raktar`, `raktar-server`, `LICENSE`, `THIRD-PARTY-LICENSES.txt`, `raktar-code.desktop`, `raktar-code.png` |
| Linux x64 tar.gz | 2 | 7 | `raktar`, `raktar-server`, `raktar-tool-helper`, `LICENSE`, `THIRD-PARTY-LICENSES.txt`, `raktar-code.desktop`, `raktar-code.png` |

Set mode `0755` on each Linux program.
Copy the desktop entry and PNG from `packaging/linux/`.
Write a separate `<archive>.sha256` file beside each archive.
Use one ASCII line with 64 lowercase hexadecimal SHA-256 digits, two spaces, the archive filename and one LF.
Include the extension and omit the directory.
Compute the digest over the finished archive.
Check the filename before extraction.
Compare the digest with `Get-FileHash -Algorithm SHA256` or run `sha256sum -c` on the checksum file.

### Run the package commands

Put only the programs for one target and slice in the programs directory.
Keep the third-party licence file outside that directory.
The commands read the root `LICENSE` and run the asset check for the target.
Both commands default to Slice 1 and the candidate prefix.

```powershell
.\packaging\package-windows.ps1 -ProgramsDir build\windows -ThirdPartyLicenses build\windows-licences.txt -OutDir dist
```

```bash
bash packaging/package-linux.sh --programs-dir build/linux --third-party-licenses build/linux-licences.txt --out-dir dist
```

| Windows | Linux | Use |
| --- | --- | --- |
| `-Slice 2` | `--slice 2` | Require the tool helper. |
| `-Prefix release` | `--prefix release` | Rehearse the release name without publication. |
| `-Tag v0.1.0` | `--tag v0.1.0` | Check a tag against the full version. |
| `-WorkDir build\work` | `--work-dir build/work` | Put temporary files in a private directory under this path. |

Keep the output and work directories outside the programs directory.
The commands check the archive against the staged files and verify the checksum before they publish the files locally.
The Blood checks limit the unpacked ZIP contents and the full uncompressed tar stream to one GiB each.

Run `python packaging/test_packaging.py` on Windows with Git Bash and each available PowerShell version.
Run `python3 packaging/test_packaging.py` on Linux for the Linux commands and display tests.
The tests use synthetic programs and disposable directories.
On a host with both shells and the native Blood toolchain, add `--blood blood` to test all four release archives.
This test copies the archive checks into a temporary workspace and runs them with Blood 0.0.23.

## Stage 4. Rehearse both packages

Coordinate [Windows package](../.github/workflows/windows-package.yml), [Linux package](../.github/workflows/linux-package.yml) and [Release](../.github/workflows/release.yml).
Check each executable version, archive name and checksum filename against `VERSION`.
Supply the real tag to the asset checks for a tag build.
Rehearse Slice 1 for `v0.2.0` and Slice 2 for `v0.3.0` without a tag push or publication.
A manual run of the current Release workflow still tests Rust.
Keep candidate artifacts separate until both host proofs pass and the release checks switch.

### Windows x64

1. Check the ZIP entries and unpack the candidate into an empty directory.
2. Set `APP_WINDOW_RUN_PROGRAMS_DIR` to that directory.
3. Run [`app-window-run.ps1`](../.github/scripts/app-window-run.ps1) in package mode.
4. Confirm the run uses the unpacked `raktar.exe` and `raktar-server.exe`.
5. Check startup, the main window, the short run, console visibility and shutdown.
6. Save the pictures and logs in `app-window-run` even on failure.

Package mode skips example pictures.
It reads `raktar-fake-agent.exe` from `target/release/` and both `window_picture_check.exe` and `console_window_watch.exe` from `target/release/examples/`.
Retarget [the scripts](../.github/scripts/app-window-run/) and [the window workflow](../.github/workflows/app-window-run.yml) to separate Blood test programs during the port.
Keep the unpacked programs directory as the only source of the app and server.

### Linux x64

Build on Ubuntu 22.04.
Check each shipped executable, including the Slice 2 helper.
Set `bin` to the path of each executable in turn.
Use version order to check the highest GLIBC requirement against the ceiling.

```bash
set -eo pipefail
highest=$(readelf --version-info --wide "$bin" |
  grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' |
  sort -uV |
  tail -n 1)
printf '%s\n' "$highest" GLIBC_2.35 | sort -VC
```

Stop if inspection fails, returns no version or reports a requirement above `GLIBC_2.35`.
Run `bash packaging/check-linux-elf.sh build/linux/raktar build/linux/raktar-server` for Slice 1.
Append `build/linux/raktar-tool-helper` for Slice 2.
The command checks the ceiling and runs `ldd` on every program.
Use `--max-glibc GLIBC_X.Y`, `--readelf <command>` and `--ldd <command>` to test other limits and tools.
Run two clean containers with the same archive and separate proof helpers.
Keep compilers and build libraries out of both containers.

1. Install only the documented runtime libraries before the dependency check.
2. Verify the checksum and unpack into an empty directory.
3. Run `ldd` on each program and both helpers. Stop on any missing library.
4. Prove the app can find [its graphics libraries](architecture.md#native-desktop-gates), including `libwgpu_native.so`, without build host paths.
5. Run `linux_package_proof verify-package` with the archive and unpacked directory.
6. Install Xvfb, Openbox, `x11-utils` and `xdotool`. Add `scrot` for the picture proof.
7. Run the proof for each container and keep its logs even on failure.

| Clean image | Mode | Required result |
| --- | --- | --- |
| `ubuntu:22.04` | `--mode startup` | Prove startup on glibc 2.35 without a screenshot. Save `summary.md` and `logs/`. |
| `ubuntu:26.04` | `--mode picture` | Also check the welcome screen and colours. Save `linux-package-window.png`, `summary.md` and `logs/`. |

Both modes start Xvfb and Openbox, launch the packaged app and check the window size.
Require a ready message from the local server within 30 seconds of the size check.
After window close, require exit code zero, no remaining server for the session and clean app and server logs.

## Proof helper CLI contracts

Once `raktar_server` and `raktar_app` land, port both helpers to pure Blood.
Keep the command names, argument order, output streams and exit codes.
Compare both implementations on the same pictures, logs, placement files and packages.
Both helpers return `0` for success, `1` for a failed check or runtime error and `2` for invalid usage.
Angle brackets mark values. Square brackets mark optional arguments.
Pass flags and values in pairs. For repeated flags, the last parsed value wins.

### `window_picture_check`

Use the [command dispatcher](../crates/raktar-app/examples/window_picture_check/main.rs) and its parsers.
Pass 8-bit RGB or RGBA PNG files.
Use signed 32-bit coordinates and unsigned 32-bit window dimensions and DPI.
A button lookup prints `x y` on stdout and its status on stderr.
Other checks print their reports on stdout.

| Command and arguments | Result |
| --- | --- |
| `colors <png> <wx> <wy> <ww> <wh>` | Report `window_size` and `unique_colors`. Require more than one colour. |
| `window-size <ww> <wh>` | Report `window_size`, `error_size` and `too_small`. Reject an error dialog or an undersized window. |
| `logs [<file> ...]` | Accept zero or more paths. Skip missing files. Print `logs_clean=true` or the first `bad_log` location and marker. |
| `welcome <png> <wx> <wy> <ww> <wh>` | Return the second welcome button centre and report `welcome_ok`. |
| `home <welcome.png> <home.png> <wx> <wy> <ww> <wh>` | Compare the two views and report `home_ok` with sidebar and pixel measurements. |
| `error-dialog <png> <wx> <wy> <ww> <wh>` | Return the Quit button centre and report `error_dialog_ok`. |
| `error-dialog-size <ww> <wh>` | Report `error_dialog_size_ok` and `window_size`. |
| `error-dialog-message-bounds <msg_left> <msg_top> <msg_w> <msg_h> <win_left> <win_top> <win_right> <win_bottom> <dpi>` | Use eight finite floating point bounds and positive DPI. Report `error_message_bounds_ok`, `height_ok` and `inside_window`. |
| `fatal-startup-logs <file> [<file> ...]` | Require every file. Find `event=error_window` and `origin=startup` on one line. Reject panic markers. Report `fatal_startup_logs_ok`. |
| `drag-points <wx> <wy> <ww> <wh> <dpi>` | Print `free_x free_y ctrl_x ctrl_y delta_x delta_y`. Require positive dimensions and DPI. |
| `drag-verdict <moved\|stayed> <before_x> <before_y> <after_x> <after_y>` | Report `drag_verdict_ok`. A change in either coordinate counts as movement. |
| `top-bar-buttons <png> <present\|absent> <wx> <wy> <ww> <wh>` | Check all three button slots and report `top_bar_buttons_ok`. |
| `bar-touches-edges <png> <wx> <wy> <ww> <wh>` | Report `bar_touches_edges_ok` for the top, left and right edges. |
| `no-black-border <png> <wx> <wy> <ww> <wh>` | Report `no_black_border_ok` and the dark and checked pixel counts. |
| `add-project-button <png> <wx> <wy> <ww> <wh>` | Return the Add project button centre and report `add_project_ok`. |
| `choose-folder-button <png> <wx> <wy> <ww> <wh>` | Return the Choose folder button centre and report `choose_folder_ok`. |
| `notice-present <before.png> <after.png> <wx> <wy> <ww> <wh>` | Check the changed area and report `notice_ok`. |
| `saved-placement <json> <size-only\|with-pos> <w> <h> <true\|false> <tol>` | Check position fields, size tolerance and maximized state. Report `saved_placement_ok`. |
| `log-has-marker <marker> <file> [<file> ...]` | Require a nonempty marker. Skip missing files. Report `marker_found` and the first matching location on success. |
| `quiet-wait --app-pid <pid> --server-pid <pid> --log-dir <dir>` | Report `quiet_wait=PASS` or `quiet_wait=FAIL`. The table below lists optional flags. |
| `quiet-wait-kept --app-pid <pid> --server-pid <pid> --kept-socket-file <file>` | Recheck the saved socket after activity. Report `quiet_wait_kept=PASS` or `quiet_wait_kept=FAIL`. |

For `saved-placement`, pass signed 32-bit values for width, height and tolerance.
The `size-only` mode forbids both position keys. The `with-pos` mode requires both.
The `logs` command rejects `event=error_window`, `panic location=` and `panicked at`.
The `fatal-startup-logs` command requires the startup error and rejects both panic markers.
For both quiet checks, pass unsigned 32-bit process IDs.
Use unsigned 64-bit seconds for the [quiet wait](../crates/raktar-app/examples/window_picture_check/quiet_wait_check.rs).

| Optional flag for `quiet-wait` | Default | Meaning |
| --- | --- | --- |
| `--wait-seconds <n>` | 305 | Wait at least one second. |
| `--sample-seconds <n>` | 5 | Sample at intervals of at least one second. |
| `--stable-seconds <n>` | 10 | Require stable sockets before timing starts. Zero is valid. |
| `--report-file <file>` | None | Write the samples and verdict. |
| `--kept-socket-file <file>` | None | Save the surviving socket on success for `quiet-wait-kept`. |

Require exactly one surviving initial socket and no new sockets during the wait.
Check for one `server_ready` event, one `access_session_opened` event and no error markers.
Keep the socket text `127.0.0.1:<client>->127.0.0.1:<server>`.
Linux appends `#inode:<inode>`.

### `linux_package_proof`

Use `bash packaging/linux-package-proof.sh` for Blood candidates.
The proof needs Bash, Python 3.10 or later and Linux process information in `/proc`.
Copy `linux_package_proof.py`, `linux_session.py`, `package_files.py` and `check_assets.py` beside the script in each clean image.
Pass `--slice 2` to either command for Slice 2.
The default is Slice 1.
Add `--require-clean-root` to `run` to reject `cargo`, `rustc` or `blood` on `PATH`.

```bash
bash packaging/linux-package-proof.sh verify-package dist/raktar-blood-0.1.0-linux-x64.tar.gz unpacked
bash packaging/linux-package-proof.sh run --mode startup --app-dir unpacked \
  --check-bin helpers/window_picture_check --out-dir proof --work-dir work --require-clean-root
```

The verifier compares each unpacked file with the corresponding tar entry and checks all nine desktop keys.
The runner deletes and recreates the disposable output and work directories.
Keep them separate from each other, the app and the proof tools.
The runner saves `summary.md` and `logs/` on success and failure.

The [Rust helper](../crates/raktar-app/examples/linux_package_proof/main.rs) takes the same two positional arguments for `verify-package`.
The `run` command requires all five flag and value pairs in either mode.

| Command and arguments | Result |
| --- | --- |
| `verify-package [--slice <1\|2>] <archive.tar.gz> <app-dir>` | Check the entry list, executable bits, nonempty files and desktop keys. Print `package_verified=true entries=6` for Slice 1. |
| `run --mode <picture\|startup> --app-dir <dir> --check-bin <bin> --out-dir <dir> --work-dir <dir> [--slice <1\|2>] [--require-clean-root]` | Use the unpacked app and `window_picture_check`. Write logs and a summary. Picture mode also saves the PNG. |

The Rust verifier accepts exactly six entries.
For Slice 2, require the seventh entry and its executable bit. Report `package_verified=true entries=7`.
Both modes call `window-size` and `logs`.
Picture mode also calls `welcome` and `colors` before shutdown.
Read the first stderr line from `welcome` and stdout from the other checks.
On failure, preserve the stderr prefixes `verify_error=` and `proof_error=` for the respective commands.
