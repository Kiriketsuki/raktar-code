# AGENTS.md

This file is a map, not a manual. It lists only the commands and rules that you
cannot guess, and it links to the docs that hold the detail.

## Always

- `ktemplate.json` turns each module of this repo on or off. Change a module with `{{cli}} toggle <module> on|off`, never by hand.
- Run `{{cli}} check` before you push. It exits 0 when the repo is clean.
- When a check fails, fix the cause. Do not turn the check off to pass.
- Name a branch `<type>/<issue>-<slug>` from its issue. Never push a `t3/`, `claude/`, `codex/` or `copilot/` branch.

## Modules
