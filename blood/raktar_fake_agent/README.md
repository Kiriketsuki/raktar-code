# Fake ACP agent

Use this peer to test onboarding, turns and tool injection over standard streams.
It has no workspace dependencies. Keep it out of release packages.

Run these commands from `blood/` with Blood 0.0.23.

```sh
blood test raktar_fake_agent
blood build raktar_fake_agent.main -o ./fake-agent
./fake-agent
```

On Windows, use `fake-agent.exe` for the output file.
Send one JSON-RPC 2.0 object per line. For example, send these lines to the default peer.

```jsonl
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}
{"jsonrpc":"2.0","id":"new","method":"session/new","params":{"cwd":"/work","mcpServers":[]}}
{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"s","prompt":[{"type":"text","text":"Hi"}]}}
```

The peer returns the handshake, session `s`, a message chunk with `Hello`, and the prompt result `end_turn`.
It keeps string, integer and null IDs distinct. A notification has no ID.
The input limit is 16 MiB per line, excluding LF or CRLF.
EOF ends the input loop. The peer drops an incomplete input line.
It finishes scheduled output with the time left in each delay.

## Choose a script or preset

| Argument | Variable | Purpose |
| --- | --- | --- |
| `--scenario NAME` | `RAKTAR_FAKE_AGENT_SCENARIO` | Choose a preset. The default is `basic`. |
| `--script PATH` | `RAKTAR_FAKE_AGENT_SCRIPT` | Load a UTF-8 JSON file. |
| `--log PATH` | `RAKTAR_FAKE_AGENT_LOG` | Append each valid input frame as one JSON line. |
| `--case NAME` | | Choose one named case from a form 1 file. |
| `--outside PATH` | | Set the outside folder for path marks. |

An explicit scenario or script overrides both input variables. Choose only one on the command line.
With variables alone, the script takes precedence. The log argument overrides the log variable.

**Use synthetic test data only.** The optional log includes prompts, approval replies and complete `mcpServers` entries.
Keep real credentials out of the test. Without a log path the peer writes no log.
Set `"logStartup": true` in a script for an initial object with `cwd` and `env`.
Use `"logEnv": ["RAKTAR_FAKE_AGENT_TEST_COLOR"]` to include a test variable.
Only names with the prefix `RAKTAR_FAKE_AGENT_TEST_` and a nonempty suffix of ASCII letters, digits or underscores qualify.
Absent variables yield null.

## Presets

| Name | Effect |
| --- | --- |
| `basic` | Advertise load, resume, fork, close, delete, HTTP and ACP. Offer grouped model choices and modes. |
| `minimal`, `resume-only` | Advertise no capabilities or resume without load. |
| `legacy`, `no-models` | Offer separate model and mode lists or only a session ID. |
| `v2`, `malformed-initialize` | Return an `info` object or an invalid handshake. |
| `slow-initialize`, `silent-initialize` | Wait 91 seconds or omit the reply. |
| `auth-required` | Advertise a sign-in method and refuse the new session with code `-32000`. |
| `pre-reply`, `replay` | Send mode and option updates before setup replies or replay history during load. |
| `delayed-models` | Offer one choice at first. Send two choices one second after the new session reply. |
| `refuse-mcp`, `reactivation-error` | Refuse new, load and resume for injection or refuse only load and resume for missing history. |
| `model-error` | Refuse `session/set_config_option`. |
| `mode-error` | Refuse the `mode` option through `session/set_config_option` and refuse `session/set_mode`. Accept model changes. |
| `stream`, `malformed-update` | Stream thought, Markdown and resource chunks or put a bad update between good chunks. |
| `tools`, `mcp`, `plan` | Report tool activity, one `raktar-code.show_thread` call or ordered plan steps. |
| `approval` | Ask once and report the chosen outcome. |
| `pending-approval`, `wrong-session` | Finish before the answer or ask for another session. |
| `empty-options`, `partial-options` | Offer no options or only `allow_always`. |
| `wait`, `ignore-cancel` | Wait for `session/cancel` or stay silent through it. |
| `cancelled`, `max_tokens`, `max_turn_requests`, `refusal` | Return that stop reason without a cancel request. |
| `prompt-error` | Return a JSON-RPC error with data. |
| `early-exit`, `mid-exit` | Write stderr and exit with 3 or write an update and a partial line and exit with 7. |
| `final-reply`, `slow-exit` | Exit after the prompt reply at once or six seconds later. |
| `slow-close`, `silent-close` | Wait 11 seconds or omit the close reply. |
| `stderr-flood`, `oversized` | Write 1 MiB to stderr or an update one byte over 16 MiB to stdout. |

## Script format

Save this example as `turns.json`. Run `./fake-agent --script turns.json --log requests.jsonl`.
The first prompt waits for permission. The second prompt returns an error.

```json
{
  "logStartup": true,
  "calls": {
    "session/new": {
      "result": {"sessionId": "s"},
      "after": [{"delayMs": 100, "update": {"sessionUpdate": "current_mode_update", "currentModeId": "plan"}}]
    }
  },
  "turns": [
    {
      "messages": [
        {"thought": "Check the file."},
        {
          "method": "session/request_permission",
          "params": {
            "sessionId": "{session}",
            "toolCall": {"toolCallId": "change", "kind": "edit", "title": "Edit", "rawInput": {"path": "a.txt"}},
            "options": [{"optionId": "yes", "kind": "allow_once", "name": "Allow once"}]
          },
          "on": {
            "option:yes": [{"text": "Allowed."}],
            "cancelled": [{"text": "Cancelled."}],
            "error": [{"text": "Invalid request."}]
          }
        }
      ],
      "stopReason": "end_turn"
    },
    {"error": {"code": -32003, "message": "Turn failed", "data": {"detail": "test"}}}
  ]
}
```

The first permission request uses ID `permission-1`. To select the option, send this line.

```json
{"jsonrpc":"2.0","id":"permission-1","result":{"outcome":{"outcome":"selected","optionId":"yes"}}}
```

### Calls

- `startup` lists steps that run before the first input frame.
- `calls` maps a method to one call or a nonempty list of calls. Each method advances separately and repeats its last call.
- Use `session/set_config_option:mode` to target the option with `configId` equal to `mode`.
  Replace `mode` with any option ID. Each option entry advances separately and takes precedence over `session/set_config_option`.
- `turns` is the list for `session/prompt`. Use either `turns` or a prompt entry in `calls`.
- A call runs `messages` before its reply and `after` afterwards. Both fields take step lists.
- Set `result` to the complete ACP result, including any desired capabilities, models, modes or config options.
  For example, `calls.initialize.result` replaces the default handshake.
- Set `error` to an object with integer `code`, string `message` and optional `data`.
  The peer preserves all digits of the code. Fractions, exponents and quoted numbers fail validation.
  Set `silent` to true to omit a reply. Use one reply form per call.
- A prompt accepts `stopReason`. It defaults to `end_turn`. The other values match the four stop presets.
  A `session/cancel` notification must carry a string `params.sessionId` that matches the active session.
  It interrupts a delay or a pending request and discards the remaining steps of that turn.
  Set `ignoreCancel` to true on that turn to ignore the notification.

### Steps

Use one action per step. Add `delayMs` before any action or use a delay alone.
A delay can last up to seven days. Set `times` from 1 to 1,000,000 to repeat a step with its delay.

| Field | Action |
| --- | --- |
| `text` or `thought` | Send one plain text block in a message or thought chunk. |
| `update` | Send the value as `params.update` with the current session ID. Any JSON shape works. |
| `method`, `params` | Send raw parameters. Use an explicit `id` to send a request. Permission requests get an ID automatically. |
| `waitForCancel` | Set to true to hold a turn until cancellation. Use it only in prompt `messages` or their `on` branches. |
| `stderr` | Write the given text without an extra line end. |
| `lineBytes` | Pad a text update to the given size before LF. Use 160 bytes to 32 MiB and allow space for the session ID. |
| `exit` | Exit with a code from 0 to 255. Add `partial` for a final string with no line end. |

A request waits for its matching reply unless `wait` is false.
Use `on` for follow-up steps keyed by `selected`, `cancelled` or `error`.
An `option:ID` branch takes precedence over `selected`. Unrelated replies leave the request open.

### Approval cases

From `blood/`, select a case directly from the [approval table](../../docs/specs/cases/approval-cases.json).

```sh
./fake-agent --script ../docs/specs/cases/approval-cases.json --case "read kind in request under ask-first"
```

A single case object also works as a script.
In message values, the peer expands `{session}`, `{n}`, `{project}`, `{outside}` and both `-no-drive` path forms.
The counter starts at one. The project uses the session folder, with the process folder as its initial value.
The default outside path is the sibling named `outside` beside the process folder.
The client test prepares files and links, applies the mode, and checks cards and decisions.
See the [case rules](../../docs/specs/cases/README.md) for those checks.
