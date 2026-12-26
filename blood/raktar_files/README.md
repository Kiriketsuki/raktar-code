# Workspace folders and file previews

`raktar_files` imports only `raktar_paths` from the workspace.
Provide `raktar_paths.NativePaths` and `std.sys.SystemFs` for folder checks.
Previews also need `std.sys.Clock.Live` and `std.sys.Threads.Live`.
Only tests need the environment and process services for temporary folders, junctions and pipes.

## Add a project

1. Call `project_input_in` with the target platform, input source and optional open project root.
   A typed explicit relative path needs an open project.
   A folder dialog preserves the final name for the white space check.
2. Use `default_title_in` for the proposed title.
   Use `active_project_in` to find the index of a matching active root before you send a command.
3. On the server, call `prepare_project` with the working folder, home folder, request and active project roots.
   It checks the bounds before home expansion or disk access.
   It checks both the normalized name and the resolved folder for duplicates.
   It creates missing parents only when the request asks for them.
4. Use the returned title and workspace root for the project record.
   The catalog owns the project identifier, active state and timestamps.

## Check a workspace folder

Pass active project roots to `allowed_roots_in`.
Supply the server start folder separately.
It adds access only for a local desktop session.
Use `check_workspace_folder` for a diff and `check_write_folder` for a write.
Both return the resolved directory on success.

## Read a preview

Keep a `PreviewReader` across requests.
Call `reader.read(request)` with an absolute folder, the session kind, its allowed roots and the server file locations.
The working folder grants no access by itself.
A drive-less Windows path uses the drive of the request folder.

The server checks the remote folder before it inspects the file.
The path service checks links and protected files.
A worker opens the inspected file again, verifies its identity and reads at most 1 MiB.
The result reports the full byte size.
A relative link to a file outside the folder gets a read-only marker when access succeeds.

The default deadline is ten seconds.
Use `timeout_ms` for a shorter deadline.
The path service runs on the caller thread and its time counts against the deadline.
A blocked host lookup can delay the initial inspection.
A timed out worker keeps its own reply channel and cannot send data to the next request.
Each reader retains at most four unfinished workers.
It collects finished workers on the next read.
Call `reader.close()` at shutdown to join any remaining workers.
