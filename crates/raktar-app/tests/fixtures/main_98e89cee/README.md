# App local state fixture from main at 98e89cee

This folder holds app local state files matching the `98e89cee` `FileStateStore` schema.

## Contents

- `drafts.json`: one saved project draft for `project-fixture-98e8` with draft text and model choices.
- `sidebar.json`: expanded project state, project order, thread visit time, and `sidebar_open`.
- `thread-texts.json`: one unsent composer reply for `thread-fixture-98e8`.
- `last-choice.json`: last provider and model choice.
- `device-preferences.json`: saved device preferences.
- `window-placement.json`: saved window size and position.

## How to make this fixture again

1. Check out commit `98e89cee` in a separate detached worktree.
2. Read `environment-identity` from the `main_98e89cee` server fixture.
3. Save the draft, sidebar, thread text, last choice, preferences, and window placement through `98e89cee` `FileStateStore`.
4. Copy the six JSON files here, and inspect each file for private data.
