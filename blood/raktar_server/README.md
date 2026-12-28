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

## Report network addresses

Loopback mode reports an empty list.
For Network mode, supply a filtered list through `AddressLookup`.
The server reads it at subscription and once after the snapshot.
The executable reports an empty list until the shell and server share the system interface reader.
That work follows in Slice 2.

## Run the tests

1. Build the server as above.
2. Run `blood build raktar_fake_agent.main -o <peer>`.
3. Set `RAKTAR_ONBOARDING_PEER` to the absolute path of the peer.
4. Run `blood test raktar_server`.

The tests use temporary state homes and loopback connections.
