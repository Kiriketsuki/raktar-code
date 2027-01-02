# Native desktop

The desktop uses the server protocol for local and saved environments.
The packaged app starts the server beside the desktop executable.
For development, set `RAKTAR_SERVER_BIN` to the absolute path of the server.

## Startup and shutdown

The shell locks the state home and starts the log before it launches the local server.
By default, Slice 1 permits only loopback.
Start the desktop with `--slice-2` to use the Network mode switch on the local Access page.
The switch shows the running mode, including a fallback to loopback.
After confirmation, the shell checks the addresses and saves the mode.
The app stops the server, saves device changes and releases the desktop lock before it restarts with the same option.
The desktop can show migration progress while the server starts.
The first frame uses the saved placement and the device preferences.

The background worker owns the device store and a client for each environment.
It passes the local session directly from the shell to the local client.
The Access page receives temporary row keys for active sessions.
The worker resolves these keys when it handles a request to revoke a session.
Separate workers check environment cards and join environments.
The UI thread owns the window, the scene and the view state.
The shell inbox carries replies to the UI thread.
Each reply matches one environment, generation and request.
A local restart keeps the original ticket for a message replay in the same environment.
If a repeat cannot start, the desktop waits for live evidence before it restores a dispatched first message.
The desktop combines repeated edits to each draft, conversation and sidebar setting.
At shutdown, it drains the latest edits and reserves the final window placement for the shell.
It finishes pending device writes before it releases the log and the home lock.

## Input and views

The landing page owns route history.
The sidebar, settings, project dialog, file panel and editor share a single scene.
The selected thread supplies its timeline, approval requests and operation controls.
The desktop applies the focus and scroll requests from each visible view after layout.
It returns each clipboard result to the control that requested it.
Settings, setup and the main window share a stack of up to three notices.
The client controls retries for each message.
The editor keeps the pending message visible until the thread reports its run.

## Checks

The native UI job uses `test-ui.ps1` and the pinned Blood toolchain.
It builds the server for the loopback test and checks the desktop binary on each platform.
The desktop tests use a headless scene and temporary device directories.
They test exposure changes with saved preferences and sample interfaces.
They open no native window or system dialog.

The local replay test sends through the composer and checks the message identifier from a second desktop.
It holds the reply at the sender and restarts the loopback server with the same state.
The test supplies the failure to start the repeat request.
Separate tests control the order of catalog snapshots, thread details and live markers.
