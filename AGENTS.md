# Raktar Code: rules for agents

Raktar Code is a control plane for coding agents with a native desktop app. Agent threads do the work in this repo. Each thread follows these rules.

## Languages

- Use Rust, Rattle and Blood only. Use no other language for product code.
- Today all product code is Rust. The desktop app uses GPUI.
- Rattle takes the logic when its toolchain is reliable on our hosts.
- Blood takes the parts that Rattle does not cover. All app code stays in Rust. The small Blood parts stay in `blood/` with their tests. The next trial starts when a Blood release has a Windows download.
- Keep the logic separate from IO, so that it can move to Rattle. The architecture plan gives the exact rules.

[docs/architecture.md](docs/architecture.md) gives the crate layout and the core rules.

## Clean room

The rewrite is clean room. [docs/clean-room.md](docs/clean-room.md) holds the full rules.

- The spec lane reads the baseline and writes behaviour specs in `docs/specs/`. It writes no product code.
- The build lane reads `docs/specs/` only. It never opens the baseline source, in a checkout or on the web.
- Your brief names your lane. If it names no lane, you are in the build lane.

## Workflow

1. Work on one issue. The issue has a branch `<type>/<number>-<slug>` and a draft pull request.
2. Work in your own worktree. Push with `git push -u origin HEAD:<issue branch>`.
3. Give each commit and the pull request a Conventional Commits title: `<type>[(scope)]: <description>`.
4. Write the test first for product code. A change is done when its checks pass.
5. Report to the thread that started you. Merge a pull request only when your brief allows it.

[.github/CI-CD-Guide.md](.github/CI-CD-Guide.md) describes the branches, the labels and the releases.

## Checks

Run these commands before each push. On Windows the first one has another form, see below.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

On Windows, check formatting one crate at a time because one workspace call hits the Windows command line limit:

```powershell
Get-ChildItem -Directory crates | ForEach-Object { cargo fmt -p $_.Name -- --check; if ($LASTEXITCODE -ne 0) { throw "Format check failed in $($_.Name)" } }
```

[docs/toolchain.md](docs/toolchain.md) describes the toolchain and the host setup. On a Windows host with a GNU default, run `rustup override set 1.100.1-x86_64-pc-windows-msvc` once in each new worktree. Many jobs share the development host, so keep parallel build jobs low.

## Code style

- Prefer values that do not change. A function returns a new value in place of a change to its input.
- Keep a function under 50 lines and a file under 800 lines. Give each file one purpose.
- Handle each error where it occurs. Never drop an error.
- Check each input at the boundary of the system.
- Use a named constant in place of a bare value.
- Write a comment only to give the reason for the code.

## Writing

- Write issues, pull requests, commits and docs in short plain sentences. Use 25 words or fewer in a sentence.
- Use no em dash, no semicolon, no contraction and no emoji. CI checks this.
- Use one name for one thing.
