# Capture case list

This file maps the Rust capture cases to the Blood program and tests under `blood/capture`.

## Interface

The program reads one JSON request from standard input and writes one JSON reply.
The request holds the serde fields of `StartProcess`: `program`, `arguments`, `environment`, `remove_environment`, and `working_folder`.
Each `environment` item has `name` and `value`.
The request also holds `timeout_ms` and the four `CaptureLimits` fields: `stdout_bytes`, `stderr_bytes`, `stop_on_stdout_limit`, and `stop_on_stderr_limit`.

A success reply holds `exit_code`, `stdout`, `stderr`, `stdout_overflow`, and `stderr_overflow`.
`exit_code` holds a number or null.
`stdout` and `stderr` hold arrays of byte values.
An error reply holds `{"error":{"tag":"<tag>","message":"<message>"}}`.
The tag and message text come from `error.rs`.

All process cases carry `@target(os: "linux")`.
Windows runs report those cases as skipped.
The Linux cases use `/bin/sh` and `/tmp`.

## Case 1

Rust test: `append_capped_allows_exact_limit_and_flags_extra_byte`.
Blood test: `append_capped_allows_exact_limit_and_flags_extra_byte`.
Input: append `b"abcd"` with limit 4, then append `b"e"` with limit 4.
Expected after the first append: target text `abcd`, overflow false.
Expected after the second append: target text `abcd`, overflow true.

## Case 2

Rust test: `process_spawns_with_environment_folder_arguments_and_exit_code`.
Blood test: `process_spawns_with_environment_folder_arguments_and_exit_code`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms, limits 4096, both stop flags true.
The argument script runs `printf '%s\n' "$RAKTAR_HOST_TEST_VALUE"; printf '[%s]\n' "$RAKTAR_HOST_REMOVED"; pwd; exit 7`.
The environment holds `RAKTAR_HOST_TEST_VALUE=hello-env` and `RAKTAR_HOST_REMOVED=secret-value`.
The remove list holds `RAKTAR_HOST_REMOVED`.
Expected: exit code 7.
Stdout text: `hello-env\n[]\n/tmp\n`.
Stderr: empty.
Overflow flags: both false.
This case matches the Rust test with working folder `/tmp`.

## Case 3

Rust test: `process_pipes_write_input_close_and_read_stdout_stderr`.
Blood test: `process_pipes_write_input_close_and_read_stdout_stderr`.
This case covers the output half only.
Reason: a captured run writes no input.
The program closes child input at spawn.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms, limits 4096, both stop flags true.
The argument script runs `printf 'out\n'; printf 'err\n' >&2; cat`.
The closed input gives `cat` an end of file.
Expected: exit code 0.
Stdout text: `out\n`.
Stderr text: `err\n`.
Overflow flags: both false.

## Case 4

Rust test: `a1_exit_report_waits_bounded_for_descendant_pipes`.
Blood test: `a1_exit_report_waits_bounded_for_descendant_pipes`.
This case omits the stop call at the end of the Rust test.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms, limits 4096, both stop flags true.
The argument script runs `sleep 2 &`.
The leader exits at once while the descendant holds the pipes.
Expected: exit code 0.
Stdout and stderr: empty.
Overflow flags: both false.
The reply arrives in under 3 seconds.

## Case 5

Rust test: `a3_start_accepts_absolute_program_and_working_folder_only`.
Blood test: `a3_start_accepts_absolute_program_and_working_folder_only`.
Input one: relative program `sh` with working folder `/tmp`.
Expected one: error tag `invalid-program`, message `program is not valid`.
Input two: program `/bin/sh` with working folder `relative-folder`.
Expected two: error tag `invalid-working-folder`, message `working folder is not valid`.

## Case 6

These cases cover the limit checks of `a11`, `a12`, and `a13` at the capture level.
Rust runs these checks through Git calls with a stand-in program.
The Blood tests use a 4 byte limit to keep each JSON reply small.
The rule matches the Rust checks at the capture level.

### Case 6a

Rust checks: `a11 check_state_bound`, `a12 check_line_count_bound`, `a12 check_untracked_list_bound`, and `a12 check_patch_bound`.
Blood test: `capture_stdout_exact_limit_and_one_over`.
Input exact: script `printf abcd`, both limits 4, both stop flags true.
Expected exact: exit code 0, stdout text `abcd`, stdout overflow false.
Input over: script `printf abcde`, both limits 4, both stop flags true.
Expected over: exit code null, stdout text `abcd`, stdout overflow true.
The stop ends the child group before the program reads an exit event.

### Case 6b

Rust check: `a11 check_state_error_bound`.
Blood test: `capture_stderr_exact_limit_and_one_over`.
Input exact: script `printf abcd >&2`, both limits 4, both stop flags true.
Expected exact: exit code 0, stderr text `abcd`, stderr overflow false.
Input over: script `printf abcde >&2`, both limits 4, both stop flags true.
Expected over: exit code null, stderr text `abcd`, stderr overflow true.

### Case 6c

Rust check: `a12 check_patch_stderr_and_exit` with the `stderr_fill` control.
Blood test: `capture_stderr_overflow_without_stop`.
Input: script `printf ok; printf abcde >&2`.
Limits: 4 bytes for both streams.
`stop_on_stdout_limit`: true.
`stop_on_stderr_limit`: false.
Expected: exit code 0.
Stdout text: `ok`.
Stderr text: `abcd`.
Stdout overflow: false.
Stderr overflow: true.
The stderr cut does not stop the run.

### Case 6d

Rust check: `a13 check_timeouts`.
Blood test: `capture_time_limit`.
Input: script `sleep 1`, timeout 150 ms, limits 4096, both stop flags true.
Expected: error tag `process-wait-timeout`, message `process exit timed out`.

## New case 7

New case: no Rust test covers the capture-level check that no descendant survives the time limit.
Blood test: `time_limit_ends_descendants`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 250 ms.
The argument script runs `sleep 30 & echo $$ $! > /tmp/raktar-capture-<pid>-<time>-timeout.pid; wait`.
The file name holds the test process id and the clock time.
Expected: error tag `process-wait-timeout`.
Both recorded pids exit before the 2 second bound.

## New case 8

New case: a descendant ignores the normal end signal.
Blood test: `time_limit_ends_term_ignoring_descendant`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 250 ms.
The argument script runs `sh -c "trap '' TERM; exec sleep 30" & echo $$ $! > /tmp/raktar-capture-<pid>-<time>-term.pid; wait`.
The file name holds the test process id and the clock time.
Expected: error tag `process-wait-timeout`.
Both recorded pids exit before the 2 second bound.

## New case 9

New case: a leader ends by itself while a descendant still runs.
Rust `process.rs` and `process_tree.rs` send a normal end to the group on leader exit.
After the exit read timeout they force the end of the group.
The Blood program drains ready output and then calls `IoChild.abort`.
The library abort still signals the retained process group after the leader exits.
Blood test: `leader_exit_ends_descendants`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms.
The argument script runs `sleep 30 & echo $$ $!; exit 7`.
Expected: exit code 7.
Stdout text: the two pids on one line.
Stderr: empty.
Both recorded pids exit before the 2 second bound.

## New case 10

New case: reading both streams together.
Blood test: `captures_large_stdout_and_stderr_together`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 10000 ms, both limits 1100000, both stop flags false.
The argument script writes 1100000 `e` bytes to stderr first.
Then it writes 1100000 `o` bytes to stdout.
Expected: exit code 0.
Stdout holds 1100000 `o` byte values.
Stderr holds 1100000 `e` byte values.
Overflow flags: both false.
The run does not block on a full error pipe.

## New case 11

New case: one whole-run timer across reads.
Blood test: `time_limit_counts_from_start_across_reads`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 300 ms.
The argument script writes `x` eight times with 100 ms sleeps, then sleeps 30 seconds.
Expected: error tag `process-wait-timeout`.
The call finishes in under 700 ms.
This case proves the timer does not restart on each read.

## New case 12

New case: raw bytes from the byte probe.
Blood test: `captures_non_utf8_bytes_byte_for_byte`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms, limits 4, both stop flags true.
The argument script runs `printf '\377\200A'; printf '\376B' >&2`.
Expected: exit code 0.
Stdout byte values: `[255, 128, 65]`.
Stderr byte values: `[254, 66]`.
Overflow flags: both false.

## New case 13

New case: a signal ends the run.
The brief requires exit code null for a signal end.
Blood test: `signal_exit_gives_null_exit_code`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 5000 ms, limits 4096, both stop flags true.
The argument script runs `kill -TERM $$`.
Expected: exit code null.
Stdout and stderr: empty.
Overflow flags: both false.

## New case 14

New case: an endless writer with no stop flags.
Blood test: `time_limit_ends_endless_writer`.
Input: program `/bin/sh`, working folder `/tmp`, timeout 250 ms, limits 4096, both stop flags false.
The argument script runs `trap '' TERM; exec yes`.
Expected: error tag `process-wait-timeout`, message `process exit timed out`.
The call finishes in under 2 seconds.

## New case 15

New case: an inherited environment value with bytes that are not valid UTF-8.
Blood test: `invalid_utf8_inherited_environment_returns_error`.
Input: set `RAKTAR_BAD_UTF8` to byte `255` in `std.sys.Env.Test`.
Then send a valid request with program `/bin/sh` and script `exit 0`.
Expected: error tag `invalid-environment`, message `environment variable is not valid`.

## New case 16

New case: a request larger than the input bound.
Blood test: `oversized_request_returns_error`.
Input: `MAX_REQUEST_BYTES + 1` bytes on standard input.
Expected: error tag `invalid-argument`, message `argument is not valid`.

## New case 17

New case: a request that is not JSON.
Blood test: `invalid_json_request_returns_error`.
Input: `not json` on standard input.
Expected: error tag `invalid-argument`, message `argument is not valid`.

## Differences from Rust

- After a leader exit, Rust sends the normal end signal to the group.
  Rust keeps reading output until the exit read time limit and then forces the end.
  The Blood program drains ready output and then kills the group at once with `IoChild.abort`.
  A descendant writes late output after the leader exit, and the Blood program drops that output.
  The exit drain allows 1024 passes (`EXIT_DRAIN_PASSES`) of at most 8 KiB each, so about 8 MiB.
  Rust caps the same drain by the `exit_read_timeout_ms` time limit.
  This cap matters only if a leader writes more than about 8 MiB and exits with pipes still open.
  A run with no descendant cannot reach the cap in practice because a pipe buffer holds about 64 KiB.
  The stop flags usually end the run first.
- Rust passes an inherited environment value with bytes that are not valid UTF-8 to the child.
  The Blood program returns error tag `invalid-environment` for that value.
  New case 15 checks this difference.
- `std.sys.Exit.Code` holds 8 bits.
  On Windows, codes above 255 wrap to the low 8 bits and a zero low byte becomes 1.
  Known NTSTATUS codes map to `Exit.Signal`, so the Blood program returns null.
  Rust keeps the full 32 bit exit code on Windows.
- A request that is not JSON gets error tag `invalid-argument` and message `argument is not valid`.
  Rust host wire protocol returns tag `invalid-request` for malformed JSON under `docs/specs/02-wire-protocol.md` B6.
  `error.rs` has no `invalid-request` tag.
- The Blood time limit starts just before spawn.
  Rust starts its timer after `spawn_process` returns.
- One request holds at most 1 MiB (`MAX_REQUEST_BYTES`).
  A larger request gets error tag `invalid-argument`.
  Rust `capture_process` takes a typed `StartProcess` value and has no JSON request bound at this layer.
- The Blood tests cover Linux only.
  Windows runs skip those tests through `@target(os: "linux")`.

## Probe tests kept

The package also keeps the two original probe tests on Linux.
Windows runs mark both skipped.
`probe_abort_ends_process_group` checks that `IoChild.abort` ends a child and its grandchild.
`probe_raw_output_bytes_kept` checks that raw reads keep invalid UTF-8 bytes.
Case 12 covers the same raw byte rule through the program.
