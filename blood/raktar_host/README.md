# Host services

`raktar_host` owns the state home lock, private pipes, child processes and clocks.
It has no workspace imports.
The package uses `Fs`, `Env`, `Process`, `Clock`, `Stdio` and `Scheduler`.
Only the Windows fallback needs a dedicated thread.
Tests need no additional capabilities.

## Ownership

Call `acquire_home` before opening state or binding a listener.
Keep the returned lock until shutdown with `defer lock.release()?`.
Only a live kernel lock gives `LiveOwner` and startup exit code 10.
A stale file or owner record cannot grant ownership.
Use `owner_alive` to check a recorded process before naming it.
Check `lock.status()` to report a missing or replaced lock.

Pass absolute paths and owned arguments to `spawn`.
An environment removal wins over a value for the same key.
Windows rejects batch files.
Use `defer child.dispose()?` to reap the child and release its pipes on every return path.
The caller supplies `ProcessHost`, `std.sys.SystemEnv` and `std.sys.Clock.Live`.
Consumers must allow the native calls in their dependency declaration.

## Prepared commands

Call `prepare_spawn` before starting a worker that needs the same command on each retry.
This step validates the command and resolves explicit environment edits.
The worker calls `PreparedSpawn.spawn` without access to `std.sys.Env`.
Each launch gets a fresh lifetime limit. The [worker tests](prepared_tests.blood) cover reuse and validation.

## Pipes and deadlines

Use `send_control` and `read_control_within` on the parent.
Use `ControlInput.read_within` and `write_control` on the child with inherited standard streams.
Each control line carries one UTF-8 JSON object of at most 65,536 bytes.
Only a message can request a stop.
A timeout preserves partial input.
A closed pipe gives `Closed`, and a partial control line at EOF gives `MalformedFrame`.

`Child.write` makes one nonblocking attempt and returns the accepted byte count.
`write_until` waits for progress up to an absolute deadline.
It returns zero when the deadline expires or pending stdout needs a reader.
After each call, advance by the returned count and retry only the unsent bytes.
Keep the same deadline across retries.
`send_control` counts the line end too.
After a short control write, resume with the remaining bytes of `control_line(text)`.
The [write tests](write_tests.blood) check exact delivery after backpressure.

Read agent output with `read_stdout_within`.
A line over 16,777,216 bytes fails with `LineTooLong` before the reader needs a line end.
Read complete lines until `Closed`.

The first observed exit starts one five-second drain.
An earlier stop deadline still applies when the group is gone and another process holds the pipe open.
Later data and repeated stops cannot extend the drain.
The reader drops an incomplete final agent line.

By default, reads, waits and `write_until` discard stderr between short polls.
This also bounds [stderr buffering after exit](shutdown_tests.blood).
Call `drain_stderr` when polling separately.
If `wait_until` reports `WouldBlock`, consume pending stdout before waiting again.
The host stops reading ahead at 32 MiB of pending output.

The desktop calls `Child.capture_stderr` after spawning its own server, before the first poll.
It calls `Child.take_stderr` to collect a bounded batch of diagnostic lines.
The [diagnostic buffer](diagnostics.blood) holds 128 lines and at most 4096 bytes per line.
It marks truncated lines and counts dropped lines on the next accepted line.
After the final batch, `Child.take_stderr_drops` returns and clears any count that had no following line.
Keep capture off for agents. The [capture tests](diagnostics_tests.blood) check both paths.

Drive timeouts by reading, writing, waiting or calling `try_wait`.
The spawn timeout limits the process lifetime.
A read timeout limits only that read.
For server shutdown, create one `Shutdown.start()` and call `begin_stop` on every child with its `force` deadline.
Then call `stop_until` with the same deadline.
This reserves 250 ms of the five seconds for reaping and server cleanup.
Use monotonic deadlines for waits and Unix time for twelve-hour startup windows.

## Native calls

[The declarations](win_api.blood) are private and target specific.
The tables name failure paths in the linked tests.
A failed launch exercises cleanup after allocation.
The tests do not force the system to run out of memory or handles.

### Linux and macOS

The standard library launches the group and owns its pipes.
A group stop sends TERM, waits up to five seconds and sends KILL only if a member remains.

| Symbol | Purpose | Failure test |
| --- | --- | --- |
| `kill` | Signal a group and check its members | [Unsafe group numbers, a stubborn writer and an early force deadline](unix_tests.blood) |
| `poll` | Bound the wait on inherited stdin | [Idle launch pipe and closed input](inherited_tests.blood) |

### Windows x64

Blood 0.0.23 narrows exit codes and hides the handle of a suspended process after failed assignment.
The host starts the process suspended without a console window.
Only the three child pipe handles cross the launch.
The host reads all 32 exit bits before releasing the process handle.
Closing the job on observed exit ends its remaining members.

Only a refused job assignment permits one silent retry without a job.
The first process must stop before its primary thread runs.
The host confirms that exit before it retries.
The retry starts with `DEBUG_PROCESS` on a dedicated thread.
Windows delivers events for the new tree even when an intermediate parent exits between reads.
The child can detect a debugger.
The host reads no child memory and forwards exceptions after the initial breakpoint.
A stop ends the observer thread and its attached tree.
A natural leader exit detaches surviving descendants.
If the thread cannot start, the host reports a launch error before running the program.

An explicit `own_group: false` instead requests a direct launch.
This preserves an existing parent group or event chain.
A direct stop checks creation times and follows the parent links still visible in process snapshots.
Use the default ownership mode for agents.

| Symbol | Purpose | Failure test |
| --- | --- | --- |
| `CreatePipe` | Create separate input, output and error pipes | [Launch fails after pipe setup](spawn_tests.blood) |
| `SetHandleInformation` | Mark only the child ends for inheritance | [Invalid pipe handle](fault_tests.blood) |
| `SetNamedPipeHandleState` | Keep writes to child stdin nonblocking | [Invalid handle](fault_tests.blood) and [blocked writer](tree_tests.blood) |
| `GetStdHandle` | Locate inherited stdin | [Closed launch pipe](inherited_tests.blood) |
| `PeekNamedPipe` | Check for bytes or EOF before reading | [Invalid pipe](fault_tests.blood) |
| `ReadFile` | Read available output | [Failed read preserves the buffer](fault_tests.blood) |
| `WriteFile` | Write to child stdin | [Closed input](fault_tests.blood) and [partial writes](write_tests.blood) |
| `LocalAlloc`, `LocalFree` | Own the process attribute list | [Missing executable after allocation](spawn_tests.blood) |
| `InitializeProcThreadAttributeList` | Query the required size and initialise the list | [Failed launch after the size probe](spawn_tests.blood) |
| `UpdateProcThreadAttribute` | Restrict inherited handles | [Missing executable after handle setup](spawn_tests.blood) |
| `DeleteProcThreadAttributeList` | Release the list on every launch path | [Failed launch cleanup](spawn_tests.blood) |
| `CreateProcessW` | Start a suspended program with Unicode arguments and environment | [Missing program](spawn_tests.blood) and [console check](windows_tests.blood) |
| `CreateJobObjectW` | Own the process tree | [Refused assignment releases the job](windows_tests.blood) |
| `SetInformationJobObject` | End descendants on job close | [Invalid job](fault_tests.blood) |
| `AssignProcessToJobObject` | Attach the suspended program | [Zero process limit permits one retry](windows_tests.blood) |
| `ResumeThread` | Run the selected child once | [Invalid thread](fault_tests.blood) and [single start marker](windows_tests.blood) |
| `WaitForSingleObject` | Confirm termination before retry or status read | [Invalid process](windows_tests.blood) |
| `GetExitCodeProcess` | Preserve the raw exit code, including 259 | [Invalid handle and high exit codes](windows_tests.blood) |
| `TerminateProcess` | Stop a suspended or directly launched process | [Unconfirmed exit and direct stop](windows_tests.blood) |
| `TerminateJobObject` | Stop the whole job | [Invalid job](fault_tests.blood) |
| `WaitForDebugEventEx` | Track the fallback tree from launch | [Exited intermediate parent](win_ancestry_tests.blood) and [denied observer](win_event_tests.blood) |
| `ContinueDebugEvent` | Resume after each event and forward exceptions | [Later breakpoints and event handle cleanup](win_event_tests.blood) |
| `DebugSetProcessKillOnExit` | Release survivors on natural exit | [Late writer](win_orphan_tests.blood) and [forced tree stop](tree_tests.blood) |
| `CreateToolhelp32Snapshot` | Find a generation for an explicit direct launch | [Direct stop without a job](windows_tests.blood) |
| `Process32FirstW`, `Process32NextW` | Walk parent and child identifiers | [Invalid snapshot](fault_tests.blood) |
| `OpenProcess` | Open a candidate descendant for query and termination | [Missing process](fault_tests.blood) |
| `GetProcessTimes` | Exclude unrelated processes after identifier reuse | [Creation outside the parent lifetime](fault_tests.blood) |
| `GetLastError` | Translate system failures at the call site | [Missing executable](spawn_tests.blood) and [invalid handles](fault_tests.blood) |
| `CloseHandle` | Release owned handles and close the job on exit | [Job refusal](windows_tests.blood) and [late writer without a job](win_orphan_tests.blood) |
