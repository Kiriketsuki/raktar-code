# Raktar Code

A native control plane for coding agents. One desktop app starts, directs and reviews many agent sessions across providers.

Built for **rattle, rust, and blood**.

## Status

This is early work. Nothing is ready to use yet.
The desktop app runs on Windows.
On Linux it opens its window, and the main steps there still need a check (#704).
On macOS it comes later, and today it shows no text there yet (#706).

## Log files

The desktop app writes its local server log to the `logs` folder of the state home.
The app state home is the `raktar-code` folder in the local data folder of the app.
On Windows it is under `%LOCALAPPDATA%`.
On Linux and macOS it is under `~/.local/share` unless `XDG_DATA_HOME` is set.
Inspect a log file before you send it to somebody.
A path in the log can hold the name of a person.

## Linux system libraries

The Linux x64 release package needs glibc 2.35 or newer.
Building the desktop app on Debian or Ubuntu needs `pkg-config`, `libfontconfig-dev`, `libfreetype-dev`, `libxcb1-dev`, `libxkbcommon-dev` and `libxkbcommon-x11-dev`.
Running the desktop app on Linux needs `libxcb1`, `libxcb-xkb1`, `libxkbcommon0` and `libxkbcommon-x11-0`.
Wayland sessions also need `libwayland-client0` and `libwayland-egl1`.
Drawing needs `libvulkan1` or `libegl1` with a Vulkan or OpenGL ES driver, such as `mesa-vulkan-drivers`, `libegl-mesa0` or `libgl1-mesa-dri`.
Text needs a font package, such as `fonts-dejavu-core`.
Install `fonts-noto-cjk` as an optional package for Chinese, Japanese and Korean text.
Opening web links needs `xdg-utils` (`xdg-open`).
See [docs/toolchain.md](docs/toolchain.md) for the full list and font notes.

## Stack

| Part | Language | State |
|:---|:---|:---|
| Desktop app | Rust with GPUI | In progress |
| Logic | Rust now, Rattle later | Rattle waits for a toolchain that is reliable on our hosts |
| Process and system parts | Rust now, Blood later | All app code stays in Rust. The small Blood parts stay in `blood/` with their tests. The next trial starts when a Blood release has a Windows download. |

## How the work runs

Agent threads do the work. [AGENTS.md](AGENTS.md) holds their rules. The rewrite is clean room, and [docs/clean-room.md](docs/clean-room.md) holds those rules.

## Repository workflow

This repository uses [kTemplate](https://github.com/Kiriketsuki/kTemplate) at `v0.1.1`. [.github/CI-CD-Guide.md](.github/CI-CD-Guide.md) describes the issue templates, the branches and the releases.

## License

[MIT](LICENSE)
