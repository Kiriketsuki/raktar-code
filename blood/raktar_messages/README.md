# Domain messages

`raktar_messages` owns domain values and their JSON text.
Callers supply identifiers and times. A timestamp counts signed milliseconds since the Unix epoch.
The package uses no workspace imports or host capabilities.

## Public codec

Each encoder takes a value and returns text. Each decoder takes text and returns an owned value.
Both report failures with `CodecError`.

| Value | Encoder | Decoder |
| --- | --- | --- |
| `Command` | `encode_command` | `decode_command` |
| `EventEnvelope` | `encode_event` | `decode_event` |
| `FollowUpAction` | `encode_action` | `decode_action` |
| `ReadModelRecord` | `encode_record` | `decode_record` |
| `ReadModelChange` | `encode_change` | `decode_change` |
| `CommandRecord` | `encode_command_record` | `decode_command_record` |

Use these functions at the storage boundary.
They check the required `schema_version`, the shape and the fields.
Each reader rejects a lone UTF-16 surrogate, even in an unknown field.
Readers ignore extra fields of known values.
Every enum without payload fields uses a JSON string, including entries in a list.
An object such as `{"pending":{}}` cannot replace the string `"pending"`.
Use `TextChoice` for these enums. Use `std.Name` to specify a name that differs from snake case.

## Versions

Readers accept versions 1 and 2.
New values use version 2. An event keeps its original version when a writer encodes it again.
Commands, records and changes use a `payload` object.
Events carry `event_type` and `payload`. Actions carry `kind` and `request`.

In version 1 an absent maker means `user`.
An absent sender, stop maker or stop reason stays absent.
A missing retirement flag or queue hold means false.
A missing delivery choice on a run means `automatic`.
A start request with no reason uses `initial`.

Every setting event has a type that starts with `settings.`.
The reset uses `settings.reset`.
Readers preserve the name and JSON object of an unknown event or action.
Use `event.is_setting()` and `event.payload.is_unknown()` to distinguish an unknown setting from another unknown event.

## Input and storage

`checked_command` applies the input rules before use.
Lengths count UTF-16 code units. The trim includes U+FEFF and excludes U+0085.
A first message keeps its spaces. A caller send trims its text before the length check.
A queue edit rejects blank text and defers the send limit until the run starts.
Records keep older text that exceeds a current input limit.

## Activity and approvals

A message row requires a message id, a role, text, a streaming flag and both timestamps.
Use `Some(false)` for a message that has stopped streaming.
A request row requires a run id, a request id and a `request_kind`.
Its state is waiting, completed, cancelled, failed or interrupted.
An approval decision is the text `approve` or `decline`.

## Stored settings

The codec trims the server display name before it applies the length limit.
An empty name selects the host default.

A bad provider id, driver name, display name, accent color or variable name rejects the record.
Use `ProviderConfig.driver_state()` to check the driver after a read.
`UnknownDriver` carries the driver name.
`Invalid` identifies a bad executable, argument list or nested driver configuration.
Only that provider becomes unavailable. The other settings stay readable.
The codec preserves the error across writes and leaves out the malformed value.

A configuration command can contain a new sensitive value.
Keep command text out of storage and logs.
Use `ProviderConfigInput.redacted()` for the event, projection and reply.
A sensitive entry contains only its name and two flags.
The stored command record holds the outcome and the optional reply.
