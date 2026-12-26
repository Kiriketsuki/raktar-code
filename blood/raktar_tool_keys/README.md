# Session tool credentials

Use one `CredentialStore` for the life of the server. Give one owner exclusive access.
Blood requires the owner to close the store. Close it on all exit paths.

```blood
let store = raktar_tool_keys.CredentialStore.new()
defer store.close()
```

The caller supplies `std.sys.Random` for issuance and turn start.
Each `ClockReading` holds wall time and monotonic time in milliseconds.
Use the same monotonic clock for the life of the store.

## Open a worker

1. Call `issue_or_reuse` with the environment, thread, provider, clock reading and `.Claim(claim_id)`.
2. Use the returned credential ID to borrow `injection_secret`. Call `expose()` only to fill the private process entry.
3. If the start succeeds, call `promote_claim_to_worker` with the original credential ID and a fresh clock reading.
4. If the start fails, call `release_claim(thread_id, credential_id, claim_id)`.

```blood
store.promote_claim_to_worker(thread_id, issued.credential_id, now, claim_id: claim_id, worker_id: worker_id)?
```

Promotion checks the live credential and exchanges the claim for a worker in one call.
If the credential changed, promotion returns `LeaseError.StaleCredential` and leaves the replacement alone.
Stop the late process. Never retry its handoff with a different credential ID.
An absent claim or a worker ID conflict leaves the other leases intact.

Use a distinct ID for each worker and each start attempt.
For an additional start, call `claim_for_start(thread_id, credential_id, claim_id, now)`.
Use `attach_worker(thread_id, credential_id, worker_id, now)` only for a worker that needs no start claim.
Keep the worker attached across process restarts.
On worker close, call `release_worker(thread_id, credential_id, worker_id)`.
The last release revokes the credential when no worker or claim remains.

## Start a turn

Call `start_turn` with the current credential ID, the ability to reactivate the conversation and the clock reading.

| Result | Action |
| --- | --- |
| `KeepLive` | Keep the current process. The store has renewed the credential. |
| `KeepExpired` | Keep the current process. Tool requests will fail until a new worker opens. |
| `Replaced(id)` | Update the worker to use the new ID. Restart the process, inject the new secret and reactivate the conversation. |

Turn replacement keeps the attached workers and cancels pending start claims.
Use the new credential ID for later worker releases.

Call `refresh_live` with the credential ID each hour during a turn.
Use `refresh_thread_live` only when the caller owns the current worker for that thread.
For idle threads, call `expire_idle` with the current clock reading.
After 24 hours on either clock, the store wipes the secret. A refresh cannot revive it.

## Check a request

Pass the authorization header to `parse_bearer_header`. Use an empty string for a missing header.
One or more ASCII spaces must separate the Bearer scheme from the value.
For `MissingOrMalformed`, send the Bearer challenge.
For `Presented(value)`, pass the environment ID, value and clock reading to `authenticate`.
Use the same invalid token challenge for every `InvalidCredential` error.

A successful check returns only the credential, environment, thread and provider IDs.
It renews the credential even if the tool then fails.
Keep `record` and `state` internal to the server.
Never save a credential or log a header or injection entry.

## Screen outgoing text

`credential_filter()` takes a snapshot of the digests of all current records.
Use `detects` to check a string before it can enter a reply or warning.
The filter never exposes a secret or renews a credential.
Keep a snapshot only for the life of the call. For a delayed reply, check a fresh snapshot too.
The store keeps no history of removed digests.

## End access

Use `revoke_thread` or `revoke_credential` to end access immediately.
Both return the removed record with state `Revoked`, or `None` if it was absent.
Revocation wipes the secret and removes the record from both lookups.
Later calls to `record` and `state` return `None` for that ID.
The store keeps at most one live or expired credential per thread.
On restart, call `discard_all` to remove all credentials.
