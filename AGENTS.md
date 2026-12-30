# Raktar Code: rules for agents

Raktar Code is a control plane for coding agents with a native desktop app. Agent threads do the work in this repo. Each thread follows these rules.

## Product language and boundaries

- Write all product code for v0.2.0 and v0.3.0 in Blood. Keep the packages and their tests in `blood/`.
- Use the verified Blood 0.0.23 pin. A later version needs a new pin and passing proofs on Windows and Linux.
- Keep the server and native desktop app separate. The app uses the wire protocol for local and remote access.
- Give `raktar_messages` and `raktar_core` both `caps: []` and `test_caps: []`.
- Give `raktar_messages` no workspace imports. Limit workspace imports in `raktar_core` to `raktar_messages`.
- Keep IO, clocks, randomness, tasks, threads, processes and native calls out of both packages. Pass time, identifiers and observations as values.
- Keep the message codec in `raktar_messages`. Keep decisions and read model rules in `raktar_core`. Test capability and import limits on both platforms.
- Give each adapter only the capabilities it needs. Keep host, storage, provider, wire, client and UI types outside the pure packages.
- Keep the existing Rust build in `crates/` until both slices pass the retirement checks. Add no Rust bridge.

[docs/architecture.md](docs/architecture.md) gives the package graph, platform limits, build order and retirement checks.

## Clean room

The rewrite is clean room. [docs/clean-room.md](docs/clean-room.md) holds the full rules.

- The spec lane reads the baseline and writes behaviour specs in `docs/specs/`. It writes no product code.
- The build lane reads `docs/specs/` only. It never opens the baseline source, in a checkout or on the web.
- Your brief names your lane. If it names no lane, you are in the build lane.

## Workflow

1. Work on one issue. The issue has a branch `<type>/<number>-<slug>` and a draft pull request.
2. Work in your own worktree. Push with `git push -u origin HEAD:<issue branch>`.
3. Use the Conventional Commits form `<type>[(scope)]: <description>` for each commit and the pull request title.
4. Write the test first for product code. A change is done when its checks pass.
5. Report to the thread that started you. Merge a pull request only when your brief allows it.

[.github/CI-CD-Guide.md](.github/CI-CD-Guide.md) describes the branches, the labels and the releases.

## Checks

Before each push, check the diff and the writing. Run the checks below for each part you change.
Keep parallel build jobs low on a shared host.

### Blood changes

In each new worktree, [prepare static AWS-LC](docs/toolchain.md#static-aws-lc) from the repository root.
Use `python3` on Linux or `python` in x64 Developer PowerShell on Windows.
Run `blood/raktar_crypto/bootstrap.py` first, then `blood/raktar_transport/prepare.py`.
For the link proof, pass `--prove` to the first script.

Give each worktree and each staged copy its own `BLOOD_DB` and `BLOOD_CACHE_DIR` outside the checkout.
Reuse both folders across local runs while you edit.
For the final proof, start with two fresh folders and keep them for the whole run.
Always set `BLOOD_NO_VERDICT_CACHE=1`, even with fresh folders.

For Blood changes, run these commands in `blood/`.

```sh
blood pkg fetch
blood check
blood lint --frozen
```

Require `ok: 0 lint findings` and an unchanged `package.lock`.
Follow the [local setup](docs/toolchain.md#local-blood-checks) for tests that need a peer, server or staged UI workspace.
Run `blood test` for each target in the [Blood workflow](docs/toolchain.md#blood-workflow) on the appropriate platform.
Include the native tests for each target package.
Require `executed >= expected > 0` for each test run. Match exact counts where CI requires them.
A cached pass does not count.
Run the relevant platform proofs when a pin, capability or native boundary changes.

### Changes to `crates/` during the transition

Run these checks only when the change touches `crates/`.
[docs/toolchain.md](docs/toolchain.md) describes the host setup.
On Windows with a GNU default, run `rustup override set 1.100.1-x86_64-pc-windows-msvc` once in each new worktree.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

On Windows, replace the first command with a check for each crate.
The workspace command exceeds the Windows command line limit.

```powershell
Get-ChildItem -Directory crates | ForEach-Object {
    cargo fmt -p $_.Name -- --check
    if ($LASTEXITCODE -ne 0) {
        throw "Format check failed in $($_.Name)"
    }
}
```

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
