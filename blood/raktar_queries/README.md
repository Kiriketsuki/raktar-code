# Committed queries

Use `read_snapshot` with a published store snapshot.
It borrows the snapshot and returns owned records in `Projections`.
The caller retains responsibility for releasing the snapshot.
Use `snapshot_thread` to read one thread and its records.

For a queued read, implement `StoreReader.read` with the store request queue.
Use `read_store` for a complete view or `store_thread` for one thread.
Both calls compare the full cursor before and after the read.
On `ChangedGeneration`, repeat the read or use a published snapshot.

The store dependency requires the clock, file and standard stream grants.
The query functions use no host operations.

## Records and positions

Use the snake case name of each record kind as the store kind.
For example, an activity item uses `activity_item` and its item ID.
Store the record text from `raktar_messages.encode_record`.
Set the thread index on runs, attempts, items and requests for scoped queue reads.
Use the saved place for the order of keyboard bindings.

Use `lookup_snapshot` or `lookup_store` for a single record.
They retain deletion times and distinguish a deleted record from an absent record.
A thread snapshot and its history exclude deleted threads.

Keep all four fields of the returned cursor together.

- The generation identifies one published view.
- The latest sequence includes project changes and gives the catalog position.
- The projection position tracks the last applied thread event.
- The replay boundary gives the earliest safe resume point.

## Catalog and history

Call `read_catalog` on the complete view.
It returns active projects, active threads and the newest 25 retired threads with ties.
The retirement time sets the cutoff.
The latest activity time uses user messages and run times before the thread update time.

Call `read_thread_snapshot` for the first page and its related records.
Pass its `older_page_token` to `read_thread_history`.
For each later page pass `next_cursor` until it is absent.
A token names an item within one thread and works across sessions.
The page excludes that item and lists the oldest returned item first.

## Events

The store supplies event columns and a JSON payload object.
The message codec checks the complete envelope with both assigned positions.
Use `read_events` for a filtered range and `decode_events` for a store event page.
The start is exclusive and the end is inclusive.

In client mode, log each entry of `skipped` as a warning.
Use `scanned_to` to advance past skipped events.
Internal reads reject unknown events outside settings.
Pass the complete startup range to `startup_events` to select the last saved values.
Use `read_replay` for a bounded resume.
On `FreshSnapshot`, discard the replay and read a new snapshot.

## Lists and transcripts

Use `list_projects`, `show_project`, `show_threads`, `show_thread` and `get_run_status` with a committed view.
Check access before the read.
Each result carries its cursor separately from the reply in `value`.
List cursors count rows after filtering.
Transcript positions count visible items across both views.
Continue one cut text with its item ID and `next_text_from` in UTF-16 code units.
