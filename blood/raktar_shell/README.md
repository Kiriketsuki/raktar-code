# Desktop shell

The shell owns the local server process, desktop activation, window and log files.
The app owns feature views, routes and connections to the wire protocol.
Only the UI thread owns `ui.WindowHost`. Keep device access and the server loop on a worker.

At the app entry point, use `provide { raktar_shell.ShellHost }` for desktop services.
Grant `allow_ffi: true` on the shell dependency and declare `ffi: Ffi {}` in the app manifest.
This lets Blood provide transitive services without adding native symbols or a direct host import.

## Start and stop

1. Call `acquire_desktop` with the existing state home before opening a log or a window.
   A second start exits when the primary acknowledges activation.
   The shell names a server only while it holds the home lock and its process is alive.
   The desktop lock and server lock share a 15 second deadline.
2. Start `start_log` and resolve `server_command`. A packaged server runs beside the app and starts in the home folder of the user.
   When the device directory differs from the state home, pass the device store in `ServerConfig.device`.
3. Call `supervise` once and create `WindowBoot.new()`. Submit `Launch` before creating the hidden window with `open_main`.
   Feed each event to `WindowBoot.observe`. Only `Launched` permits window creation.
   After the first complete frame, call `first_paint`. The window can appear before the server reports readiness.
4. Drain replies and submit `Advance` on the 16 ms UI poll, including idle time.
   Use `EventKey` to match the environment, generation and request. Discard old replies before updating the display.
   The [worker tests](worker_tests.blood) show the request and reply sequence.
5. Read migration counts and elapsed time from `Progress`. Use `startup_notice` to distinguish retryable failures from permanent refusals.
   On a fatal failure, call `ShellLog.fatal` with a fixed description.
   Pass the reason from `Quit` or `startup_error` directly to `show_startup_error`.
   This keeps the verified owner details separate from free text. Use `StartupReason.text` for other failure descriptions.
6. On quit, stop accepting activations. Submit `Quit` to the worker.
   Pass the return value of `MainWindow.close` to `ServerWorker.close` to flush placement on the worker.
   After the server stops, close the log and primary.
   Finish other cleanup before calling `PendingLog.exit` at the process exit point.
   The worker also stops a live child when the app closes its request channel.

The [supervisor](supervisor.blood) waits three minutes after the last progress report.
A timeout shows one notice and keeps the child alive. Failed starts retry after 500 ms, then double the delay up to ten seconds.
Each retry scans loopback ports 28173 through 65535 unless the person configured a port.
Readiness resets the delay. Exit 10 identifies another owner. Exit 11 identifies an incompatible database.

The shell generates one startup secret per run. It signs each launch through `raktar_launch` and sends it through the private child stream.
Messages use a single JSON line with a limit of 65,536 bytes.
After `Ready`, use the loopback session. Keep its token in memory.
For a reconnect, request `Session` to sign a token for the current twelve-hour window.
A quit sends a stop request and forces the child down at five seconds.
After an abrupt app exit, the server detects EOF on the same private stream and stops its agents.
The [crash test](crash_tests.blood) ends a separate desktop process and checks both EOF and immediate activation takeover.

## Exposure

The default `ServerConfig.policy` is `Slice1`. It only signs loopback launches and leaves any saved network mode intact.
Use `Slice2` for a server that accepts network access.
The [address adapter](interfaces.blood) preserves interface order.
`Discover` refreshes reachable addresses without changing the listener.
A new external address alone never restarts the server.
The shell probes ports on loopback. The child reports listener failures on its private diagnostic stream.
An unavailable interface or failed network bind selects loopback for the next launch without overwriting the saved setting.

Accept `Select` only from a confirmed local action.
On `SendStop`, keep polling until `Relaunch`. Close the old instance before calling `relaunch`.
The new process reads the saved mode and chooses a port again.

## Window and desktop services

`Chrome.controls` and `Chrome.hit` share logical button bounds. Exclude top bar controls from the drag zone.
Pass primary button input to `MainWindow.pointer` with the hit and click count on press.
Forward movement, release and cancellation to the same method even outside the title bar.
The X11 drag uses the press coordinates and the current client origin on the toolkit connection.

On each geometry change, call `MainWindow.observe`. Poll `Placement.due` and submit `Save` after 500 ms without a change.
On success, call `Placement.saved` with the bounds from that request.
Windows keeps each monitor origin in desktop pixels and scales the offsets and size within that monitor.

The shell hides its buttons on X11 when the window manager draws a title bar.
On Wayland it uses a standard window. It hides the buttons when the compositor advertises the decoration manager.
The shell restores a size that fits any reported output and ignores saved coordinates.
Pass the width and height from each Wayland `ui.Input.Resize` event to `MainWindow.observe` as `resize` in toolkit points.
If the compositor supplies no maximized state, the shell keeps the saved flag.

Blood 0.0.23 keeps the Wayland toplevel, seat and input serial private.
Native Wayland drag, resize, minimize, maximize and focus return `Unsupported`.
On Wayland, `MainWindow.activate` acknowledges a pending request and returns `true` to deliver the activation event to the app.
The compositor decides whether to focus the window.
Windows and X11 have [native calls and failure tests](native.md).
A native test opens a hidden window on Windows and on Linux with a display.

Use `read_preferences` at startup. Refresh `system_dark` when the system palette changes.
The Linux clock uses GNOME settings when available, then the locale.
The [hour table](locale_data.blood) uses Unicode CLDR 47
[time data](https://github.com/unicode-org/cldr-json/blob/47.0.0/cldr-json/cldr-core/supplemental/timeData.json)
and [likely subtags](https://github.com/unicode-org/cldr-json/blob/47.0.0/cldr-json/cldr-core/supplemental/likelySubtags.json).
The [Unicode licence](LICENSE-UNICODE) applies to these data.

The toolkit handles text clipboard operations. The desktop service handles file lists, links and pickers.
On Linux, the shell uses `xdg-open` for approved links and paths. It tries Zenity and then KDialog for a missing native picker.
Commands pass the target as one argument. The editor must have an absolute executable path.

## Logs and tests

Each launch opens a new `logs/shell.0.log` with the app version and OS.
The [writer](logs.blood) queues 128 records and keeps five files of up to 1 MiB each.
It counts dropped records on the next line. The server exit record includes remaining stderr drops.
Only a fatal app failure waits for a receipt, for at most 250 ms.
`ShellLog.close` closes the queue without waiting. It returns totals or a `PendingLog` while the disk worker finishes.
Use `PendingLog.poll` to collect the totals later. At process exit, `PendingLog.exit` takes the app exit code and skips the wait.
Use only fixed app descriptions. The [filter](log_text.blood) discards unknown server text, quoted details and unapproved fields.

Run the workspace guards against the checked out manifests. Run native shell tests in the staged UI workspace.
Use the [pinned UI procedure](../../docs/architecture.md#native-desktop-gates) on both operating systems.
The tests use private temporary directories. They do not run a server on an external interface.
