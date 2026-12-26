# 01 Environment runtime

## Purpose

The environment runtime starts one local server for one state home. It owns the state home lock, the environment identity, the readiness gate and the local launch path from the desktop shell. Clients read the environment card to learn the identity, platform and capabilities of the environment.

## Scope and out of scope

In scope for Slice 1:

- Server start, state home lock and stale owner handling.
- Environment identity persistence.
- Migrations gate for the state database.
- Environment profile and environment card.
- Local server launch from the desktop shell, startup secret, port scan and loopback bind.
- Readiness report and readiness wait during startup.
- Early crash restart and startup refusal handling.
- The end of the local server after the desktop app ended without a stop.

In scope for Slice 2:

- The bind host that the desktop shell sends for each exposure mode.
- The shell behavior on an exposure mode change, when no usable network address exists and when a network address changes.
- The close of each connection from the internet.
- The bind hosts that the server accepts and refuses.

Waiting for later specs and areas:

- Startup recovery window and its update and release actions wait for `08-desktop-shell-and-frame.md`.
- The connecting screen step progress and long-step note wait for `08-desktop-shell-and-frame.md`.
- The baseline marks the first pending step as long when it pre-reads a large database file before an upgrade. This platform speed-up waits for a later part of this area. Slice 1 leaves it out.
- Remote servers, SSH tunnels and WSL servers wait for `18-environments-and-access.md`.
- Updates and self-update wait for `08-desktop-shell-and-frame.md`.
- The exposure mode setting, who may change it and the shown network addresses wait for `18-environments-and-access.md`.
- Tunnels and network reachability wait for `18-environments-and-access.md`.
- Launcher and deep links wait for `08-desktop-shell-and-frame.md`.
- Command line and background service launching wait for `18-environments-and-access.md`.

Out of scope for this area:

- HTTP and socket routes, access sessions, scopes and connection passes belong to `02-wire-protocol.md`.
- Event log, projections, repeat-safe commands and migration contents belong to `03-durable-state.md`.
- Provider workers, the Agent Client Protocol session and turns belong to `05-provider-engine.md` and `06-provider-onboarding.md`.
- Settings screens and settings storage belong to `15-settings-and-preferences.md`.

## Actors

- Person. The user at the desktop app who starts the app and reads startup errors.
- Desktop app. The client that reads the environment card and profile after readiness and uses the loopback address of its local server.
- Desktop shell. The native layer that launches the local server, picks the port and supervises restarts.
- Server. One server process that owns one state home and serves the environment card.
- Client. Any program that reads the environment card over HTTP.
- Outside system. The operating system, its filesystem, its network interfaces and its process controls.

## Terms

Use the terms in `00-overview.md`. This spec also uses these terms.

- State home lock. The exclusive lock that one server holds on a state home for its lifetime.
- Local launch message. The one-way startup data that the desktop shell sends to its local server.
- Startup secret. The random secret that the desktop shell generates once per app run and sends in each local launch message.
- Startup token. The rotating value that the startup secret derives for a twelve-hour time window.
- Readiness report. The server signal that startup is complete and the environment card is ready.
- Owner runtime record. The record of the running server process id, port, version and start time.
- Crash backoff. The increasing delay before the desktop shell starts a server again after an early exit.
- Startup refusal. A deliberate server exit before readiness because startup cannot proceed.
- Capability record. A set of named flags and values that states what the server can do.
- Exposure mode. Loopback mode or Network mode of a local server.
- Loopback mode. Exposure mode where the server listens on the loopback address only.
- Network mode. Exposure mode where the server also listens for other machines.
- Usable network address. A non-internal IPv4 address outside 127.0.0.0/8, 169.254.0.0/16 and 198.18.0.0/15. A public address is no usable network address.
- Public address. An address of the class public of `14-interface-state-and-sync.md` B172.

## Behaviour

- B1. A server acquires the state home lock before it opens state or binds a listener.
- B2. A server holds the state home lock for its whole lifetime and releases it when the process exits.
- B3. If another live server holds the state home lock, the new server refuses to start and stops.
- B4. A startup refusal for an owned state home uses exit code 10 and leaves the owner running. Exit code 1 covers each other startup failure.
- B5. A stale lock or stale owner runtime record from a dead process does not block a new server.
- B6. Every environment has one stable environment identity in its state home.
- B7. The environment identity stays the same across restarts, port changes and host changes.
- B8. On first start the server creates the environment identity and keeps the first identity that wins a race.
- B9. The server binds its HTTP listener first, then checks and runs state database migrations before it accepts commands.
- B10. An unknown newer migration or a divergent migration history makes the server refuse to start with exit code 11.
- B11. Known pending migrations run during startup before the server reports ready.
- B12. During early startup, HTTP requests receive status 503 with a retry-after value of one second.
- B13. The environment profile is a live record of identity, display name, platform, versions and capabilities. A connected client gets it live on the environment profile stream of `02-wire-protocol.md`.
- B14. The server builds the environment profile on each read from current storage and current settings.
- B15. The environment card returns the current environment profile over a public HTTP GET with no access session.
- B16. The desktop shell chooses a free loopback port when no port is configured.
- B17. The desktop shell scans upward one port at a time from port 28173 to the maximum port number.
- B18. A server launched by the desktop shell binds loopback by default and accepts the configured port.
- B19. The desktop shell starts the server as a child process and sends the local launch message over a private stream.
- B20. The local launch message carries the home path, bind host, port, startup secret and startup token.
- B21. The desktop shell generates one random startup secret per app run, reuses it for each local server launch and keeps it only in memory.
- B22. The server accepts a desktop startup token only when it matches the startup secret and the current or adjacent twelve-hour window. The way in which the secret gives the token is a build choice.
- B23. The server keeps the startup secret out of logs, the environment card and error messages.
- B24. The server sends the readiness report after the server holds the lock, migrations finish and the listener accepts commands.
- B25. The desktop shell treats the local server as ready only after it receives the readiness report.
- B26. The desktop shell waits up to three minutes for the readiness report.
- B27. The server sends migration reports on the private control stream that carries the readiness report. The server sends a start report when pending migrations begin. It sends one progress report for each migration step and one finish report. Each step report carries the step number, the step count and a long-step flag. The server keeps a fixed list of long migration steps. The list holds the steps that scan or rewrite every stored item, event or message. On a first start with a new database the server sends the start report and the finish report, with no step report between them. A repeat report carries no visible change. While reports arrive, the desktop shell keeps waiting past the readiness limit.
- B28. An early server exit before readiness starts a new server after a crash backoff delay. Before each new start the desktop shell makes the scan of B16 and B17 again. So the server gets the same port when this port is free, and the next free one when another program took it. This scan is a rule of Raktar Code, not baseline behaviour. The baseline keeps the port of the start before it.
- B29. Crash backoff starts at half a second, doubles each failed start and caps at ten seconds.
- B30. A successful readiness report resets the crash backoff delay to its starting value.
- B31. After three failed starts without readiness, the desktop shell reports a startup failure to the user.
- B32. A startup refusal for an owned state home or an incompatible database stops automatic restarts.
- B33. On quit the desktop shell asks the local server to stop and waits for it.
- B34. If the local server does not exit within five seconds, the desktop shell kills it. `05-provider-engine.md` B214 says how the server keeps this limit itself.
- B35. In Slice 1 the desktop shell always sends a loopback bind host in the local launch message. The server accepts only a loopback bind host: an IPv4 loopback address, the IPv6 loopback address or the name localhost. The server binds the name localhost as the IPv4 loopback address 127.0.0.1. This loopback-only restriction is a Slice 1 rule and not baseline behaviour. Area 18 later allows a network bind host. B36 to B37 replace this rule in Slice 2.

### Slice 2: Exposure modes and bind hosts

- B36. In Slice 2 the desktop shell sends the bind host 127.0.0.1 in Loopback mode. In Network mode it sends the bind host 0.0.0.0.
- B37. In Slice 2 the server accepts the loopback bind hosts of B35 and the IPv4 wildcard bind host 0.0.0.0. It refuses every other bind host.
- B38. A server bound to 0.0.0.0 listens on every IPv4 interface.
- B39. In Network mode the desktop app uses the loopback address 127.0.0.1 and the server port for its own connection. The desktop shell tells the app this address and this port. It also tells the app when the server is ready and when the server process ends. The way between the two is a build choice.
- B40. When a launch starts with the saved mode Network mode and no usable address exists, the desktop shell sends the loopback bind host 127.0.0.1. The saved mode stays Network mode.
- B41. A tailnet IPv4 address is a usable network address. In Network mode the desktop shell sends the bind host 0.0.0.0 when that is the only usable address.
- B42. A new network address while the server runs does not start the server again. After a launch that used the loopback fallback, the next launch uses 0.0.0.0. This applies when Network mode is the saved mode and a usable address exists.
- B43. A change of exposure mode saves the new mode. The relaunch of B44 picks its port by B16 and B17, so the port of the server can change. This is baseline behaviour.
- B44. A change of exposure mode relaunches the desktop app. The relaunch stops the server and starts it again.
- B45. Selecting the saved exposure mode while the server runs in that mode changes nothing and starts no server again.
- B46. The port scan of B16 and B17 is the same in both modes. The readiness rules of B24 to B27 and the early crash restart of B28 to B32 are the same too.
- B47. After a launch that used the loopback fallback, selecting Network mode with a usable network address relaunches the desktop app as in B44. The saved mode does not change.

### Slice 1 clarification: Start folder of the local server

- B48. The desktop shell of the packaged app starts the local server in the home folder of the person. This folder is the start folder in the startup report of `07-projects-workspaces.md`. A development build of the app can use another folder.
- B49. When the person set no display name, the server takes the name of its machine. On macOS this is the computer name of the system. On Linux it is the pretty host name of the system. The server reads it from `/etc/machine-info`, or else it asks `hostnamectl`. An answer that takes longer than five seconds counts as no name, on macOS too. In each other case the server takes the host name. In the Windows Subsystem for Linux it adds a mark to the host name, with the name of the distribution when there is one. A pretty host name gets no mark. Without a host name, the server takes the name of its start folder, and at last a fixed name. This is baseline behaviour. The fixed name and the words of the mark are a build choice. In the baseline an environment variable can set this name, and this slice leaves it out.

### Slice 1 clarification: End of the desktop app without a stop

- B50. The desktop app can end without a stop, for example after a crash. The local server that it started then ends too, so it does not keep the state home. This is baseline behaviour. The server closes in order, and its agent processes end with it. After 5 seconds the server ends by force. On Windows, the orderly close is a rule of Raktar Code. The way in which the server notices the end of the app is a build choice. A server that a person starts by hand goes on.

### Slice 1 clarification: No console window on Windows

- B51. On Windows, the packaged app starts with no console window. It opens none for its local server. The server opens none for an agent and none for another program that it starts, such as Git. A program that an agent starts shows none either, unless it opens a window on its own. This is baseline behaviour.

### Slice 2: Connections from the internet

- B52. The server closes each connection from the internet. It looks at both ends of each new connection. One end is its own address, and the other end is the address of the client. When one of them is a public address, the server closes the connection before it reads a request. The client gets no answer. Both ends count, because a router can forward a port to a private address of the machine. So a forwarded port does not work. This holds in both exposure modes and for each route, also for the environment card. The log gets a warning with both addresses for the first closed connection. After it, the log gets at most one such line in a minute. This line also gives the number of connections that closed without a line since the line before. This is a rule of Raktar Code, not baseline behaviour. The baseline has this rule only for a server that runs without the desktop app and serves private networks only. The server of its desktop app serves such a connection.
- B53. An address is public here when `14-interface-state-and-sync.md` B172 gives it the class public. So a connection over the home network, a tailnet or a VPN works as before. A connection over `169.254.0.0/16` stays open too, for example over a cable between two machines. A machine with a public address only has no usable network address. Another machine can then connect to it in two ways. One is a private network, such as a tailnet. The other is a tunnel that the person makes to this machine. B54 gives the limits of this rule. In Slice 2 the server listens on IPv4 only. This is a rule of Raktar Code, not baseline behaviour. The rule of the baseline has the same IPv4 ranges, but it closes a connection over `169.254.0.0/16` too. In the desktop app of the baseline, a public address counts as a usable network address.
- B54. The server sees only the two addresses of a connection, so it cannot know each client from the internet. A router can put its own private address in the place of the address of the client. A proxy or a tunnel on the same machine connects with an address of this machine. A proxy or a tunnel on another machine of a private network connects with the private address of that machine. The server keeps these connections open. An internet provider can give its customers addresses in `100.64.0.0/10`, and the server takes such a client for one of a private network. A client that comes in one of these ways still needs an access session, as each other client does. A private network can also use public addresses inside. The server then closes its connections. The rule of the baseline has these limits too.

## States and transitions

The server has these states.

- Stopped. No server process holds the state home lock.
- Starting. A server holds the lock, loads the identity and checks or runs migrations.
- Ready. The server has sent the readiness report and serves the environment card.
- Stopping. The server has a stop request and closes work.
- Failed. Startup refused before readiness and the process exits.

The desktop shell supervision has these states.

- Idle. The desktop shell wants no local server launch.
- Launching. The child server starts and the shell waits for the readiness report.
- Running. The shell received the readiness report.
- Restart Waiting. The child exited and the shell waits for crash backoff.
- Refused. Startup refused and automatic restarts stop.

Allowed transitions:

- Stopped to Starting when the desktop shell launches a server.
- Starting to Ready when startup completes and the server sends the readiness report.
- Starting to Failed when a startup refusal occurs before readiness. The shell moves to Refused.
- Starting to Stopped when the process crashes before readiness. The shell moves to Restart Waiting.
- Restart Waiting to Starting when the crash backoff delay ends.
- Ready to Stopping when the desktop shell or an OS signal asks the server to stop.
- Stopping to Stopped when shutdown work finishes and the process exits.
- Ready to Stopped when the process exits. The shell moves to Restart Waiting or Idle.
- Refused to Idle when the desktop app quits.

## Data

### State home

The state home is the folder for one environment. It holds the environment identity, the state database, settings, the owner runtime record and logs. Its permissions are owner-only. Its path must stay stable for an environment to keep the same identity.

### Environment identity

- Value. Stable string identifier. Required. Visible to clients in the environment card and profile.

### Environment profile

- Environment identity. Stable string identifier. Required. Visible to clients.
- Display name. String. Required. Visible to clients. See B41 to B45 and E9 in `15-settings-and-preferences.md`.
- Platform. Record of OS, architecture and optional machine kind. Required. Visible to clients.
- Server version. String. Required. Visible to clients.
- Protocol version. Integer. Required. Visible to clients.
- Migration head. Integer. Optional. Visible to clients. The number of the newest migration in the state database. Absent when the server cannot read the database.
- Always-on hint. Boolean. Optional. Visible to clients. Absent until measured.
- Capability record. Map of stable capability names to boolean or structured values. Required. Visible to clients. Clients ignore unknown names.

### Environment card

The environment card returns the current environment profile as an HTTP record. Clients cannot change it. Clients can read it without an access session. Clients ignore unknown fields.

### Local launch message

- Home path. String. Required. Not visible to clients. The server derives its state home from this path.
- Bind host. String. Required. Not visible to clients.
- Port. Integer. Required. Not visible to clients.
- Startup secret. Random string. Required. Secret. Not visible to clients.
- Startup token. Derived string. Required. Secret. Not visible to clients.

The desktop shell names these fields. The server reads the message once at startup and never writes the secrets to disk or logs.

### Owner runtime record

- Process id. Integer. Required. Visible in an owned-home error message.
- Port. Integer. Required. Visible in an owned-home error message.
- Server version. String. Optional. Visible in an owned-home error message.
- Start time. Timestamp. Required. Not visible to clients.
- Service manager flag. Boolean. Optional. True when a service manager starts the server. Visible in an owned-home error message.

The server writes this record after it binds its listener and removes it on clean exit. A reader uses it only while a live server holds the state home lock.

### Readiness report

- Protocol version. Integer. Required. Visible to the desktop shell.
- State. String. Required. Always reports ready. Visible to the desktop shell.

## Messages and protocols

- Local launch message. Sender is the desktop shell and receiver is the local server. The content is the local launch record. The message is one-way over a private inherited stream. The server has no reply. Field names belong to Raktar Code.
- Readiness report. Sender is the server and receiver is the desktop shell. The content is the readiness record. The report is one line over a private inherited control stream. The server sends it once after startup. Field names belong to Raktar Code.
- Migration report. Sender is the server and receiver is the desktop shell. The content is one migration report record. The report is one line on the private control stream that carries the readiness report. A start report opens pending migrations. One step report covers each migration step, and a finish report closes the run. Each step report carries the step number, the step count and a long-step flag. Field names belong to Raktar Code. The transport is a build choice. The report content and order are the behaviour.
- Environment card request. Sender is a client and receiver is the server. The request is an HTTP GET on the public metadata resource. The reply is status 200 with the environment card, or status 503 with a retry-after value during early startup. The exact path, headers and encoding belong to `02-wire-protocol.md`. Field names belong to Raktar Code.
- Stop request. Sender is the desktop shell and receiver is the server. The shell sends one stop request message on the private launch stream. The server closes work and exits with no reply. An operating system termination signal has the same effect. A closed launch stream is not a stop request.
- Each message on these private streams is one line with one JSON object. A field names its kind, such as the three kinds of a migration report. This form is a build choice.
- The Agent Client Protocol is the provider protocol for Slice 1. Area 05 and area 06 own it. This area does not speak it.

## Errors and edge cases

- E1. A second server starts on a state home that a live server owns. The new server exits with exit code 10. The desktop shell reads the owner runtime record of the state home, shows an error that names the owner, and quits. When this record names no live process, the error names no owner and says that another server uses the state home. The owner stays up.
- E2. The owner runtime record points to a dead process or the lock is stale. The new server ignores the stale record, starts normally and replaces the record.
- E3. The state home has no readable environment identity after first start creation. Startup fails with a clear identity error. The desktop shell reports a startup failure.
- E4. A delayed first-start writer tries to replace an environment identity that already exists. The existing identity wins and stays in place.
- E5. The state database records a newer migration than the build knows or skips a known migration. The server exits with exit code 11. The desktop shell shows an error and stops automatic restarts.
- E6. Migrations take longer than three minutes. The desktop shell keeps waiting while migration progress is visible.
- E7. The server stays alive but sends no readiness report within three minutes and reports no migration progress. The desktop shell reports a startup failure and keeps waiting.
- E8. The server exits before readiness. The desktop shell waits the crash backoff delay and starts it again. After three failed starts the shell reports a startup failure and keeps retrying.
- E9. No local port is free from port 28173 to the maximum port number. The desktop shell shows a port error and quits.
- E10. A malformed local launch message or a read failure makes the server exit before readiness. The desktop shell treats it as an early exit and applies crash backoff.
- E11. A client presents a startup token that does not match the startup secret or its time window. The server refuses the local desktop credential and grants no local access session.
- E12. The desktop app quits while the server runs. The desktop asks the server to stop. If it does not exit in five seconds, the desktop kills it.
- E13. A user or process deletes or replaces the state home lock while a server runs. The server logs an error and warns that another server may share the state home.
- E14. A missing or closed local launch stream makes the server start with defaults. The server sends no readiness report. The desktop shell times out after three minutes and keeps waiting. The default home path is a build choice, and Q2 gives the default port.
- E15. A local launch message sends a bind host other than an IPv4 loopback address, the IPv6 loopback address or the name localhost. The server refuses to start with exit code 1. The desktop shell treats the exit as an early exit, as in E10. E16 replaces this rule in Slice 2.
- E16. In Slice 2 a local launch message sends a bind host other than the loopback hosts of B35 or 0.0.0.0. The server refuses to start with exit code 1. The desktop shell treats the exit as an early exit, as in E10. This remaining restriction is a rule of Raktar Code, not baseline behaviour.
- E17. The person selects Network mode while no usable network address exists. The shell returns an error that names the port. The saved mode stays as before and the running server stays.
- E18. The restarted server does not become ready in the new mode. The startup failure rules of B28 to B32 and E7 apply.
- E19. The desktop app ends without a stop while its local server starts or runs. The server ends under B50. A start of the app in this time waits under `08-desktop-shell-and-frame.md` B58.
- E20. A client from the internet connects to the server, for example over a forwarded port. The server closes the connection with no answer under B52. The app of the client shows the message of `18-environments-and-access.md` B96.

## Acceptance criteria

- A1. Start two servers on one state home in a test. Check B1, B2, B3, B4 and E1.
- A2. Start a server after a hard kill of the previous owner. Check B5 and E2.
- A3. Restart one state home with a different port and host. Check B6, B7 and B8.
- A4. Start two first-time initializers at once. Check B8 and E4.
- A5. Remove the identity file and block writes to the state home. Check E3.
- A6. Open a state database with a newer or gapped migration history. Check B9, B10 and E5.
- A7. Start with pending migrations and send HTTP requests before readiness. Check B11 and B12.
- A8. Slow a migration past three minutes. Check B27 and E6.
- A9. Read the environment card without an access session. Check B13, B14 and B15.
- A10. Change the display name setting and read the environment card again. Check B14.
- A11. Occupy the default port and launch the desktop shell. Check B16, B17 and B18.
- A12. Inspect the launch path and server output for a local launch. Check B19, B20, B21 and B23.
- A13. Present tokens from the current window and from a wrong secret. Check B22 and E11.
- A14. Record the readiness signal and a readiness timeout. Check B24, B25, B26 and E7.
- A15. Kill the child server before readiness three times. Check B28, B29, B30, B31 and E8.
- A16. Launch against an owned state home and against an incompatible database. Check B32, E1 and E5.
- A17. Quit the desktop app while the server runs and while it ignores stop. Check B33, B34 and E12.
- A18. Send a malformed local launch message and launch with a missing stream. Check E10 and E14.
- A19. Delete the state home lock while the server runs. Check E13.
- A20. (B35, E15) Send a local launch message with a loopback bind host. Check each accepted loopback form and the localhost binding to 127.0.0.1. Send a network bind host and check exit code 1. Check that the desktop shell treats it as an early exit.
- A21. (B27) Run pending migrations with progress reports. Check each report field. Check a first start with a new database sends the start and finish reports and no step report.
- A22. (B36, B37, B38, B39, E16) Launch in Loopback mode and Network mode. Check the bind hosts sent, the IPv4 listener, the desktop app connection and both accepted hosts. Check that the app knows the address and the port. Check that it knows when the server is ready. End the server process. Check that the app knows this end. Send another host and check exit code 1.
- A23. (B40, B41) Launch with Network mode saved and no usable address, then with a tailnet address only. Check the loopback bind host with Network mode saved, then 0.0.0.0.
- A24. (B42) Add a network address in Network mode. Check no restart. Add a usable address after a loopback fallback launch. Check no restart and 0.0.0.0 on the next launch.
- A25. (B43, B44, B45, B47, E17) Change the exposure mode while the server runs. Check the saved mode, the relaunch and the server start. Take the old port with another program before the relaunch. Check that the server starts with the next free port. Select the same mode and check no change. Select Network mode without a usable address and check the error and the saved mode. Add a usable address after a loopback fallback launch, select Network mode again and check the relaunch.
- A26. (B46) Run the port scan, readiness check and early crash restart in both modes. Check the same results.
- A27. (E18) Make the restarted server fail to become ready after a mode change. Check the startup failure rules.
- A28. (B48) Start the packaged desktop app while another folder is the current folder. Check that the startup report names the home folder of the person as the start folder.
- A29. (B49, E1) Start a server with no display name. Check that the environment card holds the name of the machine. Set a display name. Check that the card holds this name. Start the desktop app while another server owns the state home. Check that its error names the process and the port of the owner. Take the owner runtime record away while this server still runs. Start the desktop app again. Check that its error names no owner. In the Windows Subsystem for Linux, start the server with a pretty host name. Check that the card holds this name with no mark. Take the pretty host name away and start the server again. Check that the card holds the host name with the mark.
- A30. (B16, B17, B28, B29) Use a test build that waits between the scan of the desktop shell and the start of the server. Let another program take the port in this time. Check that the next start of the server uses the next free port. Check that the app connects to it. Quit the app and do the same again, but free the port before the next start. Check that this start uses the same port.
- A31. (B50, E19) End the process of the desktop app by force while the server starts. Check that the server ends too. Do the same after the server is ready and while an agent works. Check after 6 seconds that the server and the agent process are gone. Start the app again. Check that it opens with no error. Start a server by hand and end the program that started it. Check that the server goes on.
- A32. (B51) Start the packaged app on Windows from a shortcut. Let an agent run a command, and open the diff of a changed file. Look at the screen the whole time. Check that no console window opens, not even for a moment.
- A33. (B52, B53, B54, E20) Use a test build that sets both addresses of a connection. Connect from `192.168.7.4`, from `100.64.0.9` and from `169.254.3.3` to a private address of the server. Check that each client gets the environment card. Connect from `198.51.100.20` to a private address of the server, as over a forwarded port. Check that the connection closes with no answer. Connect from `192.168.7.4` to the address `198.51.100.21` of the server. Check that the connection closes with no answer. Wait one minute. Connect 50 times from `198.51.100.20` in ten seconds. Check that the log gets one line with both addresses. Wait one minute and connect once more. Check that the log gets one line with both addresses and the number 49. Save Network mode, and leave the machine with a public address only. Start the app. Check that the server listens on a loopback address only.

## Open questions

- Q1. Which numeric exit codes identify an owned state home and an incompatible database? Owner lane: build. Blocking requirements: B4, B10, E1 and E5. Current default: 10 for an owned state home, 11 for an incompatible database and 1 for each other startup failure. Status: answered.
- Q2. Which default port number starts the desktop port scan? Owner lane: build. Blocking requirements: B17 and E9. Current default: 28173, then the next free port upward. Status: answered.
- Q3. Should the environment profile expose any environment settings beyond the display name in Slice 1? Owner lane: spec, area 15. Blocking requirements: B13 and B14. Current default: no other settings appear in the profile. Status: answered. Answer: the environment profile gets no other settings. The server settings travel as their own part of the environment profile stream under `02-wire-protocol.md` B152.
- Q4. Does Slice 1 include the always-on hint in the environment card? Owner lane: spec, area 01. Blocking requirements: B13 and B15. Current default: omit the optional hint in Slice 1. Status: answered. Answer: no. The environment card of Slice 1 has no such hint.
