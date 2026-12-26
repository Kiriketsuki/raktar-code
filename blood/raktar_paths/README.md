# Path checks and private files

`raktar_paths` has no workspace imports.
Product code needs file access.
Tests also need the environment for temporary folders and processes for host fixtures.

## Use the package

Grant the dependency `caps: [.Fs]` and `allow_ffi: true` in the adapter.
Give the adapter its own `ffi: Ffi {}` grant for the standard native services.
Provide `raktar_paths.NativePaths` and `std.sys.SystemFs` at the host boundary.
The lexical functions need no services.

- Use `workspace_path_in` for project input and `file_path_in` for read requests.
  They take the target system, working folder, home folder and input path.
  Unix reads treat `C:notes` and `C:\notes` as relative names under 16 B70.
  Windows rejects drive-relative paths.
- Use `resolve_path` for absolute paths.
  The result keeps the missing tail and reports no entry when part of the path is missing.
  Each link target gets a network check before the next lookup.
  Local refusals include the remaining path without a lookup on the target host.
- Call `resolve_confined(folder, repository, path, roots)` for each current and previous path of a remote diff.
  The function checks the request folder first.
  Relative Git names start at the repository root.
  They keep a literal `~` and have no preview length limit.
  A repository on a Windows share can contain the request folder.
  Network file paths and link targets must still stay inside the request folder.
  The workspace check precedes the repository check for absolute names under 19 E13 and E14.
- Use `inspect_file` for a read.
  Pass the state home, database suffix, lock file name and secrets folder in `ServerFiles`.
  Pass the session kind and its workspace roots in `ReadScope`.
  Remote refusals omit the target.
- Use `read_verified` with a byte limit or close the descriptor from `open_verified` after use.
  The file adapter owns the preview size, text checks and timeout.
  Call `path()` and `identity()` to read the inspected values.
  Only this package can set them.

## Private writes

Use local absolute paths without links for private writes.

- Use `create_owner_directory` to restrict the last directory and each new directory.
- Use `enforce_owner_file` to restrict an existing regular file.
  On Windows it checks the type and identity on the handle that receives the access list.
- Use `unwritable_paths` to check the directory and every named file without truncating them.

`atomic_write_bytes` creates a private sibling, writes all bytes, syncs and closes it, then replaces the destination.
On Unix the write keeps one parent descriptor.
On Windows it holds the parent directories open and denies their replacement.
A failed write removes its temporary file.
A failure to remove it returns `CleanupFailed`.

A hard stop can leave a sibling named `.raktar-value.blood-tmp-<pid>-<number>`.
The value store owns recovery under 15 B203 to B205.
It removes incomplete values at startup and clean stop after it accepts the settings.

## Native calls

The Blood standard library supplies the descriptor operations through `std.os.Libc`.
They inspect one component at a time and open without following links.
Unix also uses descriptor operations to create directories, set modes, remove files and rename files.
The tests cover a changed parent, a replaced file, a FIFO and a rename during a write.

All direct bindings below target Windows.
The two native services live in [windows.blood](windows.blood) and [windows_permissions.blood](windows_permissions.blood).
The last column names a [native test](windows_tests.blood) or a [failure injection test](windows_failure_tests.blood).
The [handle layer](windows_handles.blood) lets tests report failures without passing invalid pointers to Windows.
Tests close each handle or free each allocation before they return a simulated cleanup error.

| Symbol | Purpose | Failure test |
| --- | --- | --- |
| `CreateFileW` | Open the entry itself or create a private sibling | `failed_private_creation_and_reopen_release_native_resources` |
| `CloseHandle` | Release directory and file handles on each exit | `a_failed_close_still_releases_every_parent_handle` |
| `GetLastError` | Convert a failed Windows call to an IO error | `failed_private_creation_and_reopen_release_native_resources` |
| `GetFileInformationByHandleEx` | Check file type, link tag, volume and file index | `refuse_owner_change_after_a_regular_file_swap` |
| `GetFinalPathNameByHandleW` | Get the full name and case on disk | `inspect_on_disk_case_and_missing_windows_paths` |
| `DeviceIoControl` | Read the link target that Windows uses | `resolve_windows_junction_before_missing_leaf_and_root_check` |
| `QueryDosDeviceW` | Refuse links to remote or unknown drive mappings | `reject_remote_drive_mappings_before_following_a_link` |
| `GetTokenInformation` | Find the current account | `refuse_missing_account_data_and_short_sid_buffers` |
| `ConvertSidToStringSidW` | Get the account identifier as text | `a_failed_sid_conversion_leaves_no_private_sibling` |
| `WideCharToMultiByte` | Copy the identifier into a bounded buffer | `refuse_missing_account_data_and_short_sid_buffers` |
| `ConvertStringSecurityDescriptorToSecurityDescriptorW` | Build the private security descriptor | `refuse_a_missing_access_list_or_a_handle_without_permission` |
| `GetSecurityDescriptorDacl` | Reject a missing or null access list | `refuse_a_missing_access_list_or_a_handle_without_permission` |
| `SetSecurityInfo` | Restrict an existing file or folder | `refuse_a_missing_access_list_or_a_handle_without_permission` |
| `LocalFree` | Free the identifier and descriptor on failure or success | `a_failed_local_free_reports_cleanup_failure_and_closes_the_file` |
| `CreateDirectoryW` | Restrict a new folder at creation | `failed_private_creation_and_reopen_release_native_resources` |
