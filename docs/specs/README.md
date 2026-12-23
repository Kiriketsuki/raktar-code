# Behaviour specs

This folder holds the behaviour specs for Raktar Code. Each spec describes what a user or a client sees, sends and gets. Specs are language neutral. The logic moves to another language later, so no spec names a type, crate or library.

The spec lane owns this folder. The build lane reads only these files. [../clean-room.md](../clean-room.md) holds the full clean-room rules.

Files in this folder:

- `README.md` holds the spec template and the rules for spec text.
- `00-overview.md` holds the product overview, actors, subsystems and outside interfaces.
- `areas.md` lists each spec area, its priority, dependencies and size.
- `NN-kebab-name.md` files hold one spec area each.
- `cases/` holds cases of some rules as data that a test can run. The text of the spec leads.

## File naming

A spec file name has a two-digit order prefix and a kebab-case name. The form is `NN-kebab-name.md`, such as `01-environment-runtime.md`. The prefix matches the area order in `areas.md`. Use lower case words joined by hyphens. Use the terms from the overview and write no other name.

## Spec template

Each spec uses these parts in this order. Remove a part only when the area has nothing to say there. State the reason in the spec.

1. Purpose
2. Scope and out of scope
3. Actors
4. Terms
5. Behaviour
6. States and transitions
7. Data
8. Messages and protocols
9. Errors and edge cases
10. Acceptance criteria
11. Open questions

### Purpose

One short paragraph. Say what the area does and why it exists.

### Scope and out of scope

List what the area covers and what it leaves to other specs. Name the other spec for each item that sits outside.

### Actors

List each person, client and outside tool that takes part. Describe each actor by its role.

### Terms

Define each term that the spec uses in its own way. Share terms with `00-overview.md`. Use one name for one thing in every spec.

### Behaviour

Write numbered testable requirements. Give each one an id, such as `B1`. One requirement states one observable rule. A test can check each requirement without reading the source.

Write each requirement as a rule for a user or client. Do not name files, functions, types, tables or routes of the baseline. Leave out code, pseudo-code and storage layout unless a client can see it.

### States and transitions

List the states that an object can hold. List each allowed transition with its trigger and result. Name each state and transition in our own words.

### Data

Describe each conceptual record and its fields in our own names. For each field give its name, meaning, type and whether it is required. Say which fields are visible to a client. State only the storage rules that affect visible behaviour.

### Messages and protocols

Describe each internal message with its sender, receiver, content and reply. Use our own names for every message, field and event. When the product drives an outside tool, name its public protocol and link its public docs. State which side names the fields. Copy no protocol from the baseline.

### Errors and edge cases

List each failure and boundary case with the result that a user or client sees. Cover empty input, missing data, duplicates, timeout, cancel and offline where they apply. Give each case an id, such as `E1`.

### Acceptance criteria

Write numbered checks that prove the behaviour. Give each one an id, such as `A1`. Link each check to the requirement or error id that it proves. Keep each check free of baseline text and real user data.

### Open questions

List each unresolved choice with an id, such as `Q1`. For each question give the owner lane, the blocking requirement and the current default. Mark each question as open, answered or dropped. Before a spec exists, a question may name the blocked spec files instead of a requirement id.

## Clean-room rules for spec text

These six rules apply to every file in this folder.

1. Describe behaviour: what a user or a client sees, sends and gets.
2. Describe data and protocols in our own words and with our own names.
3. Copy no source code, no pseudo-code that mirrors the source, and no source identifiers. This covers file, function, type, table, event and route names.
4. Copy no text and no assets. This covers prompts, docs text, icons, images and test data. Describe a UI label by its purpose.
5. Call the source "the baseline". Never name it in a spec, issue, commit or pull request.
6. Write no product code and no test code.

A spec may name a public protocol of an outside tool that the product drives. Link the public docs of that tool in the spec.

## Names

- The spec lane bans every name that the baseline coined. This covers both internal identifiers and product-specific feature names.
- A common industry term stays when a public source outside the baseline uses it with the same meaning. Examples include checkpoint, command palette, worktree, session, provider, terminal and diff.
- Describe a product-specific UI label by its purpose.
- If a term is in doubt, use a plain descriptive phrase.
- Grep the baseline for each new name before you use it.

Reviewers judge names against this section and against nothing stricter.

## Writing rules

- Write short plain sentences with 25 words or fewer.
- Use no em dash, no en dash, no semicolon, no contraction and no emoji.
- Use the active voice and the present tense.
- Use one name for one thing. Repeat it instead of using a synonym.
- Describe what a user or client can observe. Leave out internal design choices.
- Put one rule in each numbered requirement.
- Use no real user data, real prompts or real assets in examples.
- Run kilint on each file before you commit it. Fix every finding.

## How a build-lane question becomes a spec change

1. A build-lane thread records the question with the spec name, section and id. It states what blocks the work.
2. The build-lane coordinator sends the question to the spec lane. The build lane never reads the baseline.
3. The spec lane answers from the spec or from the baseline. The spec lane writes the answer as a spec change.
4. The spec lane edits the spec in a new commit on the spec branch. The same lane updates every file that depends on the answer.
5. The answer names the requirement, term or error that changed. It answers the question in the pull request thread too.
6. A reviewer in the spec lane checks the changed text against the clean-room rules. The build lane uses the new text after it merges.
7. A build-lane thread that finds a gap during build follows the same steps. It does not write behaviour into product code alone.
