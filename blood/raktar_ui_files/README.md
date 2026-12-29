# Work panel

The work panel presents file previews and one file diff per thread.
It uses the thread and environment identifiers together.
It keeps tabs in memory until the window releases the panel.
The package opens no files and requests no capabilities.

## Connect the panel

1. Create one `WorkPanel` per window with `WorkPanel.new()`.
2. Call `refresh` with the current `FileSource` before each route, scope, connection or shortcut change takes effect.
3. Pass timeline intents `OpenPreview` and `OpenDiff` to `open`.
4. Draw `work_panel` in the window stack. Supply the sidebar width and top bar height in logical pixels.
5. Draw the thread heading and conversation in the two callbacks.
6. Route each `FileEvent` to `handle`. Deliver each returned `ViewIntent` once.

Pass the effective bindings and current shortcut context to the panel.
Include key repeats, composition, terminal focus and any open menu, list or dialog.
When the sidebar covers the panel, give the sidebar the first Escape press.
Pass the elapsed milliseconds to `advance_hints` for pointer hints.

## Deliver a read

For each `ReadPanel` intent, keep the original `PanelRead` until the reply arrives.
Pass the request and the matching `FileReply` to `receive`.
The method rejects a late or mismatched reply and returns false.
A read failure carries a reason code and an optional resolved path.
Use the session kind for `Environment.local`. A loopback address alone does not make a session local.

A preview keeps its text while a new read waits.
A failure removes the text. When file access ends, the panel clears the contents of every tab in that environment.
The window owns the clipboard. A `Copy` intent supplies both the target and the text.

Send the server totals, the patch and the truncation flag in `FileDiff`.
The panel uses `diff.patch_rows` to read the patch. It never calculates a diff.
Copy path uses the file path in the record and the separators of the environment.

## Finish each layout

1. After layout, call `sync_layout` with the scene and the panel root.
2. If it returns true, draw again and repeat the first step.
3. Pass the scene, panel root and composer control identifier to `next_input`.
4. Route each returned input through the scene. Repeat from the first step until no input remains.

This sequence cancels old pointer presses, restores focus and keeps the selected line in view.
The scroll area declares only the visible rows, with space for the rest.
The native tests use a headless scene and a fake shell.
