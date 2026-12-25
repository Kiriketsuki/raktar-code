# App local state fixture from v0.1.0

This folder holds app local state files matching the `v0.1.0` (`d5c8a29c`) `FileStateStore` schema.

## Contents

- `drafts.json`: one saved project draft with no `first_message_id` field.
- `sidebar.json`: expanded project state, project order, and thread visit time with no `sidebar_open` field.
- `device-preferences.json`: saved appearance, language, clock format, and send shortcut preferences.

## How to make this fixture again

1. Check out tag `v0.1.0` in a separate detached worktree.
2. Read the `environment-identity` value from the `v0.1.0` server fixture.
3. Save one `Draft`, one `SidebarState`, and one `DevicePreferences` through `v0.1.0` `FileStateStore`.
4. Copy `drafts.json`, `sidebar.json`, and `device-preferences.json` here, and inspect them for private data.
