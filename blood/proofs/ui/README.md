# Blood UI proof

This workspace tests Blood 0.0.23 separately from the capture workspace.
The lock file pins the [Blood packages](https://github.com/anomalyco/blood/tree/v0.0.23/pkg/ui) to release commit `f3fc22cb0bea`.
The [Blood workflow](../../../.github/workflows/ci-blood.yml) runs both hosts and keeps each PNG for seven days.

## Run the proof

Use a fresh Blood store for this workspace.
Run these commands here with the matching compiler and host libraries.

```sh
blood pkg fetch
blood check
blood lint
blood test --engine native
blood build proof.main -o ui-proof
./ui-proof --png frame.png
```

Set `BLOOD_NO_VERDICT_CACHE=1` to require five fresh tests.
On Windows, use `ui-proof.exe` for the output and `.\ui-proof.exe` to run it.
The program returns zero only after the requested checks pass.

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

On Linux, start a private X server.

```sh
unset WAYLAND_DISPLAY
xvfb-run -a -s '-screen 0 1280x800x24' bash -euo pipefail -c '
  printf %s "Raktar clipboard probe" | xclip -selection clipboard -in
  ./ui-proof --native
'
```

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
DirectWrite measures the title.
The proof checks the IME cursor call and reports the accessibility flag.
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
  xvfb xauth xclip unzip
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
The runtime needs Wayland client, XCB, XCB RandR, xkbcommon, HarfBuzz, FreeType, Fontconfig, Vulkan and wgpu-native.
The workflow prints the linked libraries with `ldd`.

## What the proof checks

| Scope | Check |
| --- | --- |
| Frame | A real host measures text and presents a column with two rows, a field and a scroll area. The proof checks their bounds. |
| Headless | A native offscreen surface writes a 480 by 272 PNG. Blood decodes it and checks opaque background, cyan bar and bright title pixels separately. |
| Invalid output | Tests reject transparent black, solid white and a truncated PNG. |
| Worker | A dedicated OS thread sends a ticket through a bounded channel. The UI drains `ui.inbox` and presents the new count. |
| Native input | The proof posts pointer, text, key and wheel events to the host. It polls them and checks focus, selection, scroll offset and theme changes. |
| Clipboard | The host reads an external seed. The field copies selected text. The host writes Unicode text and the field pastes it. |
| Placement | The proof saves the origin in memory, moves the standard window and verifies its return within one logical point. |
| Editor | Tests cover selection, cut, paste, undo and provisional composition. |
| Desktop | Tests validate links. Linux checks for `Unsupported` on a valid link, file dialog and PNG clipboard read. |

## Limits for the desktop specs

- Areas 08 and 15 need custom chrome, placement and themes.
  The proof changes app colors. Linux returns false for a native chrome theme change on a live window.
  The standard window API has no custom title bar drag region or maximized state restore.
  A floating panel has different behavior.
- Areas 09 through 12 and 16 need focus, editing, scrolling, links and files.
  The proof injects host events. It does not simulate physical devices or prove a full multiline composer.
  The [UI guide](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/README.md) lists left button input only and no horizontal scroll on Linux.
  Windows exposes file dialogs and link opening. The proof does not launch a browser or a dialog there.
- Areas 13 and 14 need background updates.
  A direct `ui.WindowHost.post_event` call inside a `fork` fails the Blood access check.
  The compiler reports `worker_violation` because `ui.WindowHost` lacks `shareable`.
  The proof receives one completion on the UI thread. It does not prove a wake from an indefinitely blocked window poll.
- The [Linux host](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/ui/linux/AGENTS.md) disables AT-SPI and lacks Wayland text input bindings.
  Wayland selection ownership depends on the compositor and an input serial.
  The proof does not exercise Wayland, multiple live windows or persistent placement across restarts.
