# Native calls in the desktop shell

[The manifest](package.blood) lists the allowed symbols. Blood owns each handle until the matching release.
All layouts use the x64 ABI. The upstream UI source stays unchanged.

## Windows x64

| Purpose | Symbols | Failure coverage |
| --- | --- | --- |
| [Read active adapters](interfaces_win.blood) in system order | `GetAdaptersAddresses`, `memchr` | [Short address records](interfaces_tests.blood) |
| [Make an owner-only pipe](instance_win.blood) and free its security descriptor | `ConvertStringSecurityDescriptorToSecurityDescriptorW`, `LocalFree`, `CreateNamedPipeW` | [Competing starts](instance_tests.blood) |
| Accept and reset a private connection | `ConnectNamedPipe`, `DisconnectNamedPipe`, `GetLastError`, `CloseHandle` | [Shutdown during activation](instance_tests.blood) |
| Connect without impersonation and give the primary permission to request focus | `CreateFileW`, `SetNamedPipeHandleState`, `GetNamedPipeServerProcessId`, `AllowSetForegroundWindow` | [Unresponsive primary](instance_tests.blood) |
| Send the request and acknowledge focus | `PeekNamedPipe`, `ReadFile`, `WriteFile` | [Client deadline and retry](instance_tests.blood) |
| [Read the system palette and clock](preferences.blood) | `RegGetValueW`, `GetLocaleInfoEx` | [Preference defaults and overrides](preferences_tests.blood) |
| [Open a local path](desktop.blood) or [show a startup error](window_boot.blood) | `ShellExecuteW`, `MessageBoxW` | [Invalid targets](desktop_tests.blood) and [redaction](chrome_tests.blood) |
| [Enumerate display work areas](window_win.blood) and scale | `EnumDisplayMonitors`, `raktar_shell_monitor`, `GetMonitorInfoW`, `GetDpiForMonitor` | [Bad scales and empty rectangles](native_tests.blood) |
| Resolve a hidden window by its temporary title and process | `FindWindowW`, `GetWindowThreadProcessId`, `IsWindow` | [Missing window](native_tests.blood) |
| Remove the caption and apply logical bounds | `GetWindowLongPtrW`, `SetWindowLongPtrW`, `SetWindowPos`, `GetWindowRect`, `MonitorFromWindow` | [Mixed scales](native_tests.blood) and [placement limits](placement_tests.blood) |
| Minimize, maximize, restore or raise a window | `IsIconic`, `IsZoomed`, `ShowWindow`, `SetForegroundWindow` | [Invalid handles](native_tests.blood) |
| Delegate drag and resize to Windows | `GetCursorPos`, `GetCapture`, `ReleaseCapture`, `PostMessageW` | [Invalid handles](native_tests.blood) and [hit tests](chrome_tests.blood) |

[EnumDisplayMonitors](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaymonitors) calls `raktar_shell_monitor` synchronously.
The callback collects monitor handles. The shell releases the collection before it returns.
A foreground request can fail even after a successful pipe connection. The primary acknowledges success only after focus succeeds.

## Linux x64

| Purpose | Symbols | Failure coverage |
| --- | --- | --- |
| [Read and release interface records](interfaces.blood) | `getifaddrs`, `freeifaddrs`, `strnlen`, `memcpy` | [Short address records](interfaces_tests.blood) |
| [Connect to X11](xcb.blood) and release replies | `xcb_connect`, `xcb_disconnect`, `xcb_connection_has_error`, `free` | [Missing display or process](native_tests.blood) |
| Find the root of the selected screen | `xcb_get_setup`, `xcb_setup_roots_length`, `xcb_setup_pixmap_formats`, `xcb_setup_pixmap_formats_length`, `xcb_screen_sizeof` | [Unavailable display](native_tests.blood) |
| Find the hidden window and verify its title and process | `xcb_query_tree`, `xcb_query_tree_reply`, `xcb_query_tree_children`, `xcb_query_tree_children_length` | [Missing window](native_tests.blood) |
| Resolve named window properties | `xcb_intern_atom`, `xcb_intern_atom_reply` | [Unavailable display](native_tests.blood) |
| Read the active work area, window frame and maximized state | `xcb_get_property`, `xcb_get_property_reply`, `xcb_get_property_value`, `xcb_get_property_value_length` | [Missing extents](chrome_tests.blood) |
| Ask for a borderless window and check requests | `xcb_change_property_checked`, `xcb_request_check` | [Closed window](native_tests.blood) |
| Raise a window or send a manager request | `xcb_map_window_checked`, `xcb_send_event_checked` | [Invalid handles](native_tests.blood) and [message layout](x11_tests.blood) |
| Check [keyboard focus](https://xcb.freedesktop.org/manual/structxcb__get__input__focus__reply__t.html) and set focus without a window manager | `xcb_set_input_focus_checked`, `xcb_get_input_focus`, `xcb_get_input_focus_reply` | [Focus deadline](x11_tests.blood) |
| Read the [X11 client size](https://xorg.freedesktop.org/archive/X11R7.7/doc/xproto/x11protocol.html) | `xcb_get_geometry`, `xcb_get_geometry_reply` | [Missing window](native_tests.blood) and [invalid dimensions](x11_tests.blood) |
| [Read connected monitors](randr.blood) | `xcb_randr_get_monitors`, `xcb_randr_get_monitors_reply` | [Truncated monitor records](x11_tests.blood) |

The [window manager specification](https://specifications.freedesktop.org/wm/latest-single/) defines the state and focus requests.
[Dragging and resizing](drag.blood) use toolkit events, `set_panel_origin` and `set_logical_size`.
The toolkit keeps its pointer grab until release. The shell makes no second grab.
The toolkit reports the screen origin. X11 supplies the client size because Linux pixel readback requires an offscreen target.
The [hidden window test](window_tests.blood) checks X11 movement and a resize through the toolkit connection.
The shell checks the length of each [RandR reply](https://xcb.freedesktop.org/manual/structxcb__randr__get__monitors__reply__t.html) before reading monitor data.
It uses the toolkit display when RandR cannot supply monitors.

## Wayland

The [output query](wayland_socket.blood) opens a separate local socket. It verifies the peer user before sending a request.
It reads only the registry and `wl_output` events. It creates no surface and has a single 100 ms deadline.
The [decoder](wayland.blood) limits input to 256 KiB and 64 outputs. It rejects invalid sizes and incomplete replies.
The active toolkit display provides a fallback. The [tests](wayland_tests.blood) cover fragmented events, rotation, removal and a silent peer.
The standard window requests server decorations when `zxdg_decoration_manager_v1` is available.
The toolkit does not expose the final decoration choice or an activation token.

## Coverage

The tests reject invalid input before native calls where possible.
They do not force allocation failures, open real user files or change the foreground window.
Test focus, pointer grabs, compositor behaviour and modal dialogs on a physical desktop before release.
