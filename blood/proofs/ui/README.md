# Blood UI proof

This workspace tests Blood 0.0.23 separately from the capture workspace.
The lock file pins the [Blood packages](https://github.com/anomalyco/blood/tree/v0.0.23/pkg/ui) to release commit `f3fc22cb0bea`.
The [Blood workflow](../../../.github/workflows/ci-blood.yml) runs both hosts and keeps each PNG for seven days.

## Run the proof

Use PowerShell 7 here with the matching compiler and host libraries.
Use the Clang wrapper from the workflow on Linux.
Start with a new directory for the package cache, store and native workspace.

```powershell
$PSNativeCommandUseErrorActionPreference = $true
$root = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid()))).FullName
$env:BLOOD_PKG_CACHE = "$root/pkgs"
$env:BLOOD_DB = "$root/store"
$env:BLOOD_NO_VERDICT_CACHE = "1"
blood pkg fetch
./prepare-host.ps1 -Destination "$root/native"
Set-Location "$root/native"
blood check proof/
blood lint proof/
blood test proof/ --engine native
$bin = if ($IsWindows) { "./ui-proof.exe" } else { "./ui-proof" }
blood build proof.main -o $bin
& $bin --png frame.png
```

Expect five fresh tests with no skips or refusals.
The program returns zero only after the requested checks pass.

### Why the native build uses workspace members

The original workspace uses `.Blood` dependencies.
Run `blood test --engine native` there after `blood pkg fetch` to reproduce the external package checks.
The [first CI run](https://github.com/Kiriketsuki/raktar-code/actions/runs/51935908714) refused all five tests on each runner before execution.

- Linux Clang 19 reported `GNU-style inline assembly is disabled` at `linux/shell_linux.c:12`.
  The [Linux header](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/linux/ui_linux.h) uses `__asm__` for ELF library declarations.
- Windows Clang 20.1.8 reported `inline assembly keyword __asm__ is not allowed on MSVC x86 targets` for `ui.desktop/win/desktop_win.c`.
  That file includes Windows headers and has no direct assembly.
  The direct package build passed locally with Clang 21.1.8 and the SDK below.

The [preparation script](prepare-host.ps1) reads the Git repository that `blood pkg fetch` stores in the isolated cache.
It extracts the pinned release packages as local workspace members.
It changes only the dependency declarations in a copy of the proof manifest.
The package sources stay unchanged.
The native build trusts these workspace members.
It does not establish that Blood accepts the same packages as external dependencies on each host.

### Disposable desktop

Use a disposable clipboard for `--native`.
The proof reads a known seed before it writes text.
It leaves the last test value on the Windows clipboard.
Do not use a shared clipboard.

On a Windows runner, use PowerShell.

```powershell
Set-Clipboard -Value "Raktar clipboard probe"
.\ui-proof.exe --native
if ($LASTEXITCODE -ne 0) { throw "Native window failed" }
if ((Get-Clipboard -Raw) -cne "Raktar café") { throw "Clipboard mismatch" }
```

On Linux, run the X11 driver from the repository root.
Pass the path to the binary from the native workspace.

```sh
bash blood/proofs/ui/run-x11.sh /path/to/ui-proof
```

The driver starts a private X server and seeds the clipboard.
It reads the selection with a second client while Blood owns it.
It checks two window sizes and sends a click and a key through X11.
The native proof waits for those events on Linux.

### Windows sandbox

The local sandbox denied `OpenClipboard(NULL)` with Win32 error 5.
It also denied a private window station.
Use `.\ui-proof.exe --window` only for this case.
This mode runs the window checks without clipboard access.
The program rejects this mode in CI.

## Host setup

### Windows

Use the official `blood-0.0.23-windows-x86_64.zip` archive.
Keep `bin` beside `share/blood/std-store`.
Add the Blood and LLVM binary folders to the search path.
Set `BLOOD_CC` to the Clang executable in an x64 MSVC developer shell.
The local run used LLVM 21.1.8, MSVC 14.29.30133 and Windows SDK 10.0.22000.0.
CI sets `BLOOD_UI_FORCE_WARP=1` for software D3D12.

The [Windows host](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/win/shell_win.c) tries DirectComposition before an HWND swap chain.
A successful present alone does not identify the path.
An independent local Win32 check found `WS_EX_NOREDIRECTIONBITMAP` on the visible 480 by 272 window before and after the title change.
The host removes that style on fallback.
CI does not inspect the style.
DirectWrite measures the title.
The proof checks the IME cursor call and the first UI Automation tree update.
It does not drive a system input method or a screen reader.

### Linux

Use the official `blood-0.0.23-linux-x86_64.tar.gz` archive.
Keep `blood` beside `std-store`.
Install the following packages on Ubuntu.

```sh
sudo apt-get install --no-install-recommends \
  clang-19 lld-19 pkg-config libwayland-dev libxcb1-dev libxcb-randr0-dev \
  libxkbcommon-dev libharfbuzz-dev libfreetype-dev libfontconfig-dev \
  libdbus-1-dev fonts-dejavu-core libvulkan1 mesa-vulkan-drivers \
  xvfb xauth xclip xdotool unzip
```

Use the workflow to verify the archive checksums before extraction.
Install `include/webgpu/{webgpu.h,wgpu.h}` from `wgpu-linux-x86_64-release.zip` v29.0.1.1 under `/usr/local/include/webgpu`.
Install `lib/libwgpu_native.so` under `/usr/local/lib` and run `sudo ldconfig`.
The [package manifest](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/package.blood) specifies this absolute search path and runtime path.
Blood rejects relative runtime paths.
Blood also clears `CPATH` during native builds.
The workflow sets `BLOOD_CC` to a Clang wrapper that passes the D-Bus include paths and requires the WebGPU headers.

The native shell needs both Wayland and XCB headers even for an X11 run.
The Linux job selects the Mesa lavapipe Vulkan driver through `VK_DRIVER_FILES`.
It uses XCB under Xvfb with `WAYLAND_DISPLAY` unset.
The runtime needs Wayland client, XCB, XCB RandR, xkbcommon, HarfBuzz, FreeType, Fontconfig, D-Bus, Vulkan and wgpu-native.
The workflow prints the linked libraries with `ldd`.

## What the proof checks

| Scope | Check |
| --- | --- |
| Frame | A real host measures text and presents a column with two rows, a field and a scroll area. The proof checks their bounds. |
| Headless | A native offscreen surface writes a 480 by 272 PNG. Blood decodes it and checks opaque background, cyan bar and bright title pixels separately. |
| Invalid output | Tests reject transparent black, solid white and a truncated PNG. |
| Worker | A dedicated OS thread sends a ticket through a bounded channel. The UI drains `ui.inbox` and presents the new count. |
| Native input | The proof posts pointer, text, key and wheel events to the host. It polls them and checks focus, selection, scroll offset and theme changes. |
| Clipboard | The host reads an external seed. The field copies text and pastes Unicode. Another process verifies the system clipboard on each CI host. |
| Placement | The proof saves the origin and viewport in memory. It moves the window, restores the origin within one point, enlarges the window and restores its size. |
| Size | Windows checks the backing pixels. XCB exposes pixel counts only for headless surfaces. The X11 driver checks live geometry with `xdotool`. |
| Editor | Tests cover selection, cut, paste, undo and provisional composition. |
| Desktop | Tests validate links. Linux checks for `Unsupported` on a valid link, file dialog and PNG clipboard read. |

## Limits for the desktop specs

- Areas 08 and 15 need custom chrome, placement and themes.
  The proof changes app colors. Linux returns false for a native chrome theme change on a live window.
  The standard window API has no custom title bar drag region or maximized state restore.
  A floating panel has different behavior.
- Areas 09 through 12 and 16 need focus, editing, scrolling, links and files.
  The proof injects host events and checks X11 input from another process. It does not prove physical devices or a full multiline composer.
  The [UI guide](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/README.md) lists left button input only and no horizontal scroll on Linux.
  Windows exposes file dialogs and link opening. The proof does not launch a browser or a dialog there.
- Areas 13 and 14 need background updates.
  A direct `ui.WindowHost.post_event` call inside a `fork` fails the Blood access check.
  The compiler reports `worker_violation` because `ui.WindowHost` lacks `shareable`.
  The proof receives one completion on the UI thread. It does not prove a wake from an indefinitely blocked window poll.
- The [Linux host](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/linux/AGENTS.md) disables AT-SPI and lacks Wayland text input bindings.
  Wayland selection ownership depends on the compositor and an input serial.
  The proof does not exercise Wayland, multiple live windows or persistent placement across restarts.
