# Device state

Create a `DeviceStore` with the device state directory.
Use one directory per device profile.
The package imports only `raktar_crypto`.

## Local records

Preferences, the welcome mark, exposure, the default link, the local pin and the last choice each have a file.
A missing preference file gives defaults.
On a read error, keep the file and offer a retry.
Slice 1 accepts English (`en`) and `SystemDefault` for the interface language.
Placement and sidebar records have separate files.

Each environment has its own cache and draft files.
A digest of the environment ID selects each file.
A draft file holds drafts, composer text and send copies.

Before the first send, call `promote` with the thread ID, command ID and first message ID.
Save the returned draft before sending the command.
The `prepare_send` method saves a send copy and clears the composer in one write.

After live data arrives, call `reconcile_send` or `reconcile_promotion`.
For a promotion, check the saved target thread and first message against the live data.
If the server lacks the target, the draft returns to Saved with its text and choices.
When the composer has newer text, both methods return a notice with the earlier text.
For a send copy, `dismiss_send` removes the copy when the person closes the notice.

The caller schedules writes with the delay constants and flushes pending changes on close.
Keep one `SaveRetryTracker` per pending save.
If a save fails, keep the change in memory.
Each write stages a private sibling file and replaces the destination after the write succeeds.
A record can hold up to 64 MiB.

## Remote entries

Use `WindowsStorage` on Windows or `LinuxStorage` on Linux.
For dedicated threads, supply `WindowsWorkerStorage` or `LinuxWorkerStorage` at the root.
Install `SecureBackend.Worker` inside each thread. It uses the same platform protection and record formats.
Call `check_secure_storage` before the first remote card request.
Call `load_environments` and read the result with `status()`.
`Empty` means the file does not exist.
An `Issue` returns no entries and leaves the file in place.
Local work can continue without this store.

Use the returned `EnvironmentStore` for each change.
If the save succeeds, keep the new store.
On `Conflict`, reload the store before another change.
An ordinary save may add, reorder or update entries.
If it omits a saved environment ID, the store returns `RemovalRequired`.
Use `remove_environment` to delete an entry and its local data together.

When you replace a credential at a reported address, that route becomes the stored owner of the same token entry.
Its host determines its class after the change.
The previous owner keeps its place without a credential.
Only reported routes that can use the new credential keep their binding.
The remaining routes keep their order and last use.

A save checks the file under the store lock.
If a file appeared, changed or disappeared since the last load or save, the store returns `Conflict`.
An `Empty` store can create a file only if none exists.
A `Ready` store checks both the saved and current environment IDs.
If the file becomes unreadable, the save returns `Conflict` without a backup or replacement.

Only a load with an `Issue` can start a repair.
If the file becomes readable again, the repair returns `Conflict`.
If the same bytes still contain damaged data, the store saves a copy as `environments.bin.bak.N` before replacement.
A backup failure stops the save.

Use `display_order` for rows without credentials.
On removal, the store locks the environment and stages the protected entry file.
It clears the cache and drafts before it replaces the entry file.
If cleanup fails, the entry stays available for a retry.
If the final replacement fails, the store restores both local records.
`RestoreFailed` reports a second error during recovery.
Use `clear_environment_data` for a local identity change.
Removal preserves sidebar visits, work panel state and the separate possession key.

Use `public_jwk`, `jwk_thumbprint`, `sign_proof` and `fresh_proof` on the device store.
The first call creates a protected P-256 key.
A damaged key stops the call and stays in place.

## Native storage

Windows uses the current account and forbids prompts.
The record purpose supplies the extra entropy for each operation.
The Windows x64 adapter uses these symbols.
The failure tests are in `protection_tests.blood`.
The cleanup test injects failures after each native operation.
It reads the allocation after the wipe and counts releases of each nonempty result.

| Symbol | Purpose | Failure test |
| --- | --- | --- |
| `CryptProtectData` | Protect the input for the current account. | Windows rejects empty input and damaged ciphertext. |
| `CryptUnprotectData` | Recover data for the same record purpose. | Windows protects binary data and refuses damaged or misplaced data. |
| `memchr` | Borrow the first byte address for the input record. | Windows rejects empty input and damaged ciphertext. |
| `memcpy` | Copy the bounded output into an owned buffer. | Windows wipes and releases each native output once despite a copy, wipe or release failure. |
| `raktar_device_wipe` | Pass the native allocation to `std.mem.volatile_zero` through a local Blood export. | Windows wipes and releases each native output once despite a copy, wipe or release failure. |
| `LocalFree` | Release the native output and check the result. | Windows wipes and releases each native output once despite a copy, wipe or release failure. |

Linux uses Secret Service through `/usr/bin/secret-tool`.
Each child has two seconds to finish.
A private pipe carries the wrapping key.
Only its random lookup ID goes into `keyring-id`.
`raktar_crypto` protects each record with AES-256-GCM and authenticates its record purpose.
Each record starts with a fresh 12-byte nonce, followed by the ciphertext and a 16-byte tag.
Without the service, remote storage returns `SecureStorageUnavailable`.

The tests use a memory keyring by default.
For the live Linux disk test, use a disposable session bus and an unlocked test keyring.
Give that test process `RAKTAR_PRIVATE_TEST_KEYRING=1`.
The test creates a key in that keyring.
