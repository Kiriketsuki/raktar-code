# Environments and Access

`raktar_ui_access` draws two pages inside the settings screen.
It uses the [settings rules](../../docs/specs/15-settings-and-preferences.md) and the [access rules](../../docs/specs/18-environments-and-access.md).
The window owns navigation, notices and the clipboard.
The host owns storage, network requests, time and restart.

## Supply a snapshot

Keep one `AccessPages.new()` per window.
Provide `raktar_ui_access.Crypto` at the entry point if the shell does not already provide it.
The `refresh`, `edit`, `handle` and `reply` methods use it to filter invitation codes.
The draw function reads only the prepared panels.
Pass the current `raktar_view.SettingsPage` in `AccessSource.page`.
When the settings screen closes, pass a page outside Environments and Access.
This clears the current selection, form and invitation codes.

- Set `local` to the environment of this desktop. Set `host` only for the desktop session on its server machine.
- Supply saved entries in the order of addition. Supply the routes of each entry in their current order.
- Keep reported routes when a profile update omits them. Replace them when the profile includes a list, even an empty list.
- Supply the running exposure mode and the reachable addresses of the host. Keep the saved address class in `exposure.preferred`.
- Supply the current access stream for `selected()`. Set `loaded` to false while a new subscription loads.
- Set `failed` when the stream fails. Clear it when a retry starts, even before the first snapshot.
- Pass a full snapshot after each stream update. Include the revision and every open invitation.
- Advance `generation` when the session changes.
- Give the page public connection facts and the session records from the stream. Never pass tokens or keys.
- Supply times in milliseconds. Use `times` for the exact clock labels of the device.
- Set `composing` while the input method owns Enter.

Call `refresh` after each change and at each clock tick.
The Access picker starts on the local environment.
It also offers saved environments that this device has switched on.
The Environments page lists saved entries only.

The page can receive a create reply before the invitation appears in the stream.
Unrelated updates on the same subscription keep the code until the stream confirms removal.
Set `loaded` to false before a new subscription, even when the next snapshot has the same revision.
Report each disconnect and retry during loading. Ordinary loading updates keep the same subscription.
The new snapshot removes older invitations that it omits. A create during loading belongs to the new subscription.
Once the stream shows an invitation, a later snapshot without it confirms removal, even before the create reply.
A successful invitation revoke clears its code immediately, even before the first snapshot.
Revoking other sessions clears the codes held at the start of the call, even when the server ends zero sessions.
The reply preserves codes from later creations.
The closed list shows the new share panel immediately. Its counts stay at zero until the first snapshot.

The window keeps digests of submitted and created codes to filter public text.
This filter also checks codes inside names and diagnostic words.
The check covers submissions that fail on this device.
When a late reply identifies a code, the page checks the automatic name in the Rename dialog again.
The page keeps edits and blocks a name or invitation label that contains a known code.
The page checks the origin for known codes before it requests the public card.
It checks again before it joins because a code can arrive during the card request.

The page checks each saved environment before it draws the row or copies the details.
It checks the name, route addresses, app version, server version and error text together.
A link or a marked value in any field can identify a code in another field.
After a colon or an equals sign, a code can use the same spacing and dashes as the Add form.
The page also checks codes in quotes or brackets and codes in links and authorization headers.
After a plain label, the page checks compact codes with digits and codes in three groups of four symbols.

The page checks the whole quoted value before it hides a matching name or version.
Spaces or dashes inside the quotes do not start a separate value.
It keeps ordinary status messages and sentences that use the word code.
The page checks all marked values, even when the first one hides the message.
The page keeps ordinary counts in parentheses unless a digest or a label identifies a code.
This check affects only the current entry. It does not change other environments or later joins.

The window releases the shareable code when the Access view ends. It saves no code or digest to disk.

## Draw and handle input

1. Draw `access_page` with a stable key, the available width, the window palette and a message wrapper.
2. Keep the parent settings navigation outside the focus cycle while `modal()` is true.
3. Send each event to `handle` with the latest source.
4. After layout, call `sync_scroll` with the page root. Redraw when it returns true.
5. Route each input from `next_input` through the scene. Repeat the layout steps until no input remains.
6. Finish these steps before the next pointer event. Call `advance_hints` with elapsed milliseconds and redraw when it returns true.

## Apply effects

Deliver each `AccessEffect.intent` once.
Send a notice directly to the window queue. Its ticket is zero.
For each other effect, return the ticket and one typed result to `reply`.
Deliver its next effect in the same way.

- Return `Card` with the identity from the public card. Allow ten seconds for this read.
- Only a successful card check returns a Join intent. Use the origin and code in that intent.
- Return `Created` with the invitation record and its code. Keep the code in memory for this view only.
- Return `Ended` with the count after the server revokes other sessions.
- Return `Done` for other successes. For a failure, return `Failed` with an `AccessFailure`.
- Give invitation and session calls eight seconds. Do not repeat a call after a lost reply.
- Apply successful changes to the source. The access stream controls row removal.
- If `restarting()` returns true, show the startup screen while the desktop restarts.

Keep join and copy values out of notices, logs and saved state.
Closing a pending add dialog keeps the call alive.
A late failure still shows a notice. A late success leaves a newer form alone.

## Checks

Use the [native desktop setup](../../docs/architecture.md#native-desktop-gates) with Blood 0.0.23.
Prepare [static AWS-LC](../raktar_crypto/README.md) for the invitation code digests.
The tests use a headless scene and a fake shell.
Run `blood pkg fetch`, `blood check` and `blood lint --frozen` in the Blood workspace.
Then run `./test-ui.ps1 -Expected @{ raktar_ui_access = 256 }` with fresh stores outside the checkout.
