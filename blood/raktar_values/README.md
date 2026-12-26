# Private provider values

The server stores one nonempty sensitive value per file under the state home.
The package uses only `raktar_paths` and the standard library.
Provide `raktar_paths.NativePaths` and `std.sys.SystemFs` at the host boundary.

## Keys and reads

Pass the absolute local state home as `root`.
Use `values_directory(root)` as `ServerFiles.secrets_dir` for client file checks.
This protects complete files and partial files.

Use `value_key(provider_id, variable_name)` to trim and check each name.
The file name holds the two lowercase names and a bit for each original letter case.
The bit pattern keeps case variants distinct on Windows.
No part of the value enters the file name.
Only the exact file name in the directory identifies a record.
Reads and cleanup ignore other spellings, even when Windows can open them by the same path.
The server refuses a write that would replace a different spelling.

Use `read_value` for one key.
Use `read_provider` for executable lookup and process startup only.
Pass the keys of sensitive variables that have the redacted flag.
A missing file gives an empty string and keeps the flag.
An unreadable file stops that provider and names the variable.
It leaves the settings in use.
Keep values and save plans out of replies, events and logs.

## Save order

The server serializes saves, reads and sweeps.
Pass the active redacted keys from the last committed settings as `prior_committed_keys`.
Pass the proposed variables for **all providers** as `variables`.
An omitted key counts as a removal.

1. Call `prepare_save(root, prior_committed_keys, variables)` before the settings commit.
   A redacted variable ignores any supplied text.
   It keeps a file only if its key was active in the last commit.
   A new redacted key must start empty.
   If an old file blocks that change, the save fails before the commit.
   Each replacement uses a complete private file.
   The plan holds all readable previous bytes in memory, including invalid text.
   If the server cannot verify the size after a complete read, it stops the save before replacement.
2. Use `plan.active_keys()` for the redacted flags.
   Commit the settings with names and flags only.
3. If the commit fails, call `rollback_save`.
   It restores complete backups and removes new files.
   A regular file that denies reads can still receive a new value.
   If no complete backup was possible, rollback removes the uncommitted replacement.
   It attempts every restore and reports any failure.
4. If the commit succeeds, call `finish_save`.
   Log each returned warning and keep the commit.

Use `write_migrated_value` for each current nonempty sensitive value during migration.
The caller owns the removal of older copies from persistent settings and history.

## Recovery

Call `sweep` at startup and at a clean stop.
Use the active keys from the committed settings.
After a hard stop, a replacement can survive before commit.
The sweep removes new orphan files, pending removals and partial siblings.
It checks the names and each case bit before it deletes a value file.
It recognizes the private temporary names from `raktar_paths`.

While the server rejects the settings, pass `settings_rejected` as true and skip provider reads.
Call `delete_all_for_reset` only after a successful reset commit.
Log each warning from cleanup.
The next sweep retries failed deletions.
