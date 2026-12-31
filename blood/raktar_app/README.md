# Native desktop

The desktop uses the server protocol for local and saved environments.
The packaged app starts the server beside the desktop executable.
For development, set `RAKTAR_SERVER_BIN` to the absolute path of the server.

## Startup and shutdown

The shell locks the state home and starts the log before it launches the local server.
The server uses the loopback policy.
The desktop can show migration progress while the server starts.
The first frame uses the saved placement and the device preferences.

One worker owns the device store and a client for each environment.
The UI thread owns the window, the scene and the view state.
The shell inbox carries replies to the UI thread.
Each reply matches one environment, generation and request.
The desktop closes the window, saves its placement and stops the local server.
It finishes pending device writes before it releases the log and the home lock.

## Input and views

The landing page owns route history.
The sidebar, settings, project dialog, file panel and editor share a single scene.
The selected thread supplies its timeline, approval requests and operation controls.
The desktop applies the focus and scroll requests from each visible view after layout.
It returns each clipboard result to the control that requested it.

## Checks

The native UI job uses `test-ui.ps1` and the pinned Blood toolchain.
It builds the server for the loopback test and checks the desktop binary on each platform.
The desktop tests use a headless scene and temporary device directories.
They open no window or dialog.
