# Raktar Code

A native control plane for coding agents. One desktop app starts, directs and reviews many agent sessions across providers.

Built for **rattle, rust, and blood**.

## Status

This is early work. Nothing is ready to use yet. The first milestone sets up the toolchain, the project rules and the behaviour specs.

## Stack

| Part | Language | State |
|:---|:---|:---|
| Desktop app | Rust with GPUI | In progress |
| Logic | Rust now, Rattle later | Rattle waits for a toolchain that is reliable on our hosts |
| Process and system parts | Rust now, Blood later | A Blood trial runs now. Product code stays Rust until the user decides on the trial result |

## How the work runs

Agent threads do the work. [AGENTS.md](AGENTS.md) holds their rules. The rewrite is clean room, and [docs/clean-room.md](docs/clean-room.md) holds those rules.

## Repository workflow

This repository uses [kTemplate](https://github.com/Kiriketsuki/kTemplate) at `v0.1.1`. [.github/CI-CD-Guide.md](.github/CI-CD-Guide.md) describes the issue templates, the branches and the releases.

## License

[MIT](LICENSE)
