# Environment server

The desktop app starts one server for each state home.
The server locks the home and opens the database once.
The writer saves the private provider session ID so a thread can resume after a restart.
The server keeps the last provider result visible while it checks the agent again.
It answers HTTP requests with status 503 until the writer finishes recovery.
The app can send commands after the readiness report.

## Run the server

1. In `blood/`, run `blood build raktar_server.main -o <path>`.
2. Set `RAKTAR_SERVER_BIN` to the absolute path of the executable.
3. Start the desktop app. It sends the launch record through the control pipe.

Use `raktar_server.run` with a control channel to run the server in a process that you supply.
The server has five seconds to close the listener, workers and database.

## Run file and Git reads

After it checks access, the server sends one read plan to a copy of its executable through a private pipe.
The copy uses the same file checks, allowed roots and Git timeouts. The preview deadline is ten seconds.
Git runs in the same process group or Windows job as the copy.
Stop ends the group and waits for the copy to exit before the connection closes.

When you embed the server, handle `raktar_server.READ_WORKER` as the first argument before starting the server.
Call `raktar_server.read_worker()` with `ServerHost` and return its exit code.
The standard server executable handles this argument itself.

## Report network addresses

Loopback mode skips discovery and reports an empty list.
In Network mode, the server reads the [system interfaces](../raktar_interfaces/interfaces.blood) when a client subscribes to the environment.
The snapshot lists private IPv4 addresses in system order. The first occurrence of each address determines its class.
The server reads the interfaces once more after the snapshot. It sends the full list again only if the result changes.
If a read fails, the server logs a warning and reports an empty list for that read.

The executable provides `raktar_interfaces.Live` and `AddressLookup.Live`.
Use the same pair with `ServerHost` when you call `raktar_server.run` in your own process.

## Run the tests

1. Build the server as above.
2. Run `blood build raktar_fake_agent.main -o <peer>`.
3. Set `RAKTAR_ONBOARDING_PEER` to the absolute path of the peer.
4. Run `blood test raktar_server`.

The tests use temporary state homes and loopback connections.
