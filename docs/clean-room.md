# Clean-room rules

Raktar Code is a clean-room rewrite. Its behaviour follows an existing product, which these rules call the baseline. No file in this repo comes from the baseline source. Two lanes keep that true.

## The two lanes

| Lane | Reads | Writes |
|:---|:---|:---|
| Spec lane | The baseline source and its behaviour | Behaviour specs in `docs/specs/` |
| Build lane | `docs/specs/` and the public docs of the tools we use | Product code, tests and build docs |

- A thread stays in one lane for its whole life.
- A thread that has read the baseline source never joins the build lane.
- The project owner and each build-side coordinator stay in the build lane.

## Rules for the spec lane

1. Describe behaviour: what a user or a client sees, sends and gets.
2. Describe data and protocols in your own words and with your own names.
3. Copy no source code, no pseudo-code that mirrors the source, and no source identifiers. A common industry term is not a source identifier.
4. Copy no text and no assets: no prompts, docs text, icons, images or test data. Describe a UI label by its purpose.
5. Call the source "the baseline". Do not name it in the repo, in an issue or in a pull request.
6. Write no product code and no test code.

## Rules for the build lane

1. Read `docs/specs/` only. Never open the baseline source, in a local checkout or on the web.
2. Do not search the web for the baseline source or its docs.
3. If a spec is unclear or incomplete, ask your coordinator. The spec lane answers with a spec change.
4. Design the code from the spec and from the architecture plan. Choose your own names and your own structure.
5. If you see baseline source by accident, stop and tell your coordinator.

## Review

- A spec-lane reviewer checks each spec against spec rules 3 to 5 before the merge.
- A build-lane reviewer never receives baseline material.
- Each question from the build lane gets its answer in a spec or in the pull request.

## Interfaces and names

- Raktar Code can implement a public protocol of an outside tool that it drives, such as a provider CLI. The public docs of that tool are open to both lanes.
- Raktar Code uses its own names for crates, types, commands and settings.
