# Robot setup protocol

`mayoli-setup` lets an adult configure a robot over the local network. The mobile app uses the adult side now. Rune can reuse it for #55. The K151 firmware needs the robot side for #57.

| Part | Use |
| --- | --- |
| `adult::Adult` | Robots, signed game library, planned changes and recall relay for one adult device |
| `robot::Robot` | Access, games and settings on the robot |
| `Service` | TCP service in front of a `Robot` |
| `examples/robot.rs` | Simulated robot for the apps |

The voice link stays in [`mayoli-host`](../host/README.md). A phone that hosts the voice opens it on the same port, but the setup sessions never carry sound or transcripts.

## Transport

The robot listens on TCP port 47152 (`PORT`). Each frame starts with a big-endian u16 length and holds at most 16 KiB of plaintext.

- **Joining.** A gesture on the robot opens a window of two minutes and three attempts. [SPAKE2](https://www.rfc-editor.org/rfc/rfc9382.html) turns the six-digit code into a key, so someone on the network cannot test codes offline. That key protects a [Noise](https://noiseprotocol.org/noise.html) `XXpsk0` handshake in which both sides learn their long-term X25519 key. The first device gets access at once. The next ones wait for the approval of a device that already has access.
- **Voice host.** An adult invites a host from the app. The code appears in the app, not on the robot. The host proves it with `adult::join_as_host`, waits for the approval and gets no configuration right.
- **Sessions.** Known devices use Noise `IK`. The robot checks the access again for every request.
- **Voice.** After one `Purpose::Voice` frame, the connection carries the `mayoli-host` handshake and its 80-byte frames. The robot accepts only its chosen host, on a route that the adult allowed. The host names the route after the address of its own interface. A robot behind a [subnet router](https://tailscale.com/docs/features/subnet-routers) sees the same interface for both routes and cannot tell them apart. Loopback counts as the home network.
- **Files.** The robot accepts or refuses the size, the space and a recalled file before the bytes travel. It verifies the package, its author and its version before it stops a game or touches the installed one.

## Adult side

Create one `Adult` per app with a `Platform`. `Platform::load` must return an error when the vault is locked, never an empty value, because an empty vault creates a new identity. `authenticate` runs the system prompt and blocks the worker. Commands that change access, voice, or games call it first.

Send each `Command` and show each `State`. Call `set_visible(false)` when the app leaves the screen. It closes every link and stops the polling. Dropping an `Adult` ends its work in the background. `close` waits for the end, for example before you open the same vault again.

A removal or an installation becomes a `Change`. It stays visible until the robot has applied it. The app checks the rights, the robot key, the installed file and the recalls again at each attempt. `Command::Apply` with `stop` interrupts the current game. An older adult decision never interrupts a game by itself.

The robot applies an access, voice or settings decision first and stores it next, so a withdrawal closes the microphone even if the flash fails. The app then shows an error, and the same command is safe to send again. The robot repeats a failed write at its next event. The app also sends a withdrawal again by itself, because a restart before that write brings the old access back.

`Catalog::notices` holds the recall list signed by Mayoli. The app sends the same bytes until `Status::notices` reaches their revision.

### Phone as voice host

A paired phone becomes the host with `Command::SelectHost` and its own ID. `join_as_host` is only for a device without configuration rights.

- `Command::PrepareVoice` downloads the files of `Catalog::models` through `Platform::download`, which appends to the given file from its current length. `Command::ImportVoice` takes over copies of files and deletes them at the end. Both keep a file only after its SHA-256 matches. Both fail at once with `Trouble::Processor` if `Platform::runs_engines` is false. The preparation stops when no robot uses this phone any more.
- `Adult` loads the engines when the files are ready, the app is visible, and a robot that chose this phone has an allowed route and a game. It opens one voice connection per robot. They share one `Host`, so a second game gets `Trouble::Busy`.
- `set_visible(false)` cuts the connections at once and then waits up to 20 seconds, until the engines have erased the turn or stopped their loading. Call it off the main thread and keep the process awake until it returns.
- Pass the `Cancel` of `Platform::engines` to `embedded::load`. A departure or a lack of memory interrupts the loading.
- Call `run_out_of_memory` for a system warning. It frees both engines until `Command::RetryVoice`, even if the app leaves the screen in between. A turn that runs out of memory does the same. The setup sessions stay open.
- `Command::Rehearse` uses its own session, so the other settings stay available. `RobotView::rehearsal` stays `Passed` only while the robot keeps the game of the test and no consent is withdrawn. A test that another host answers goes on after `set_visible(false)`, for at most 60 seconds.
- `Platform::free_memory` returns the bytes that this process may still take. The engines need 1.5 GB to load. They stop below 100 MB. Both values are provisional until real phones are measured.
- Keep the screen on while `State::awake` is true.

## Robot side

Implement `Board` for the screen, the Wi-Fi, the flash and the game actions. `Robot` owns the only `Core` that decides on access and copies its decisions to each game `Slot`.

- `store` must replace a file atomically. `promote` moves the staged game to its place after its first launch succeeded. `erase_game` succeeds if the file is already gone. If one of them fails, the robot keeps the installed game and the app offers a new attempt.
- Give every stored game to `Robot::open`. It skips a file that no longer opens, and the adult can install the game again.
- `perform` runs the closing orders of a stopped game at once. For `CloseMic`, also cancel an `OpenMic` that is still in progress. If a closing order fails after a failed first launch, the robot repeats it at its next event and accepts no other installation or removal before it succeeds.
- Send the host, link, gesture and action events to `Robot::event`. `HostReady` concerns only the game in progress or the next one, so confirm the host again after a change of game. Drain `next_action` after each event and after each network request.
- Close the microphone, then call `mic_closed`. No game starts while a microphone has not confirmed that it is closed.
- A game that reports an incident cuts the voice for all games. Only `ProtectionRestored` and a new consent bring it back.
- After `SpeechCaptured`, pass each `RequestHostTurn` or `RequestPauseCommand` to `Robot::ask`, with the samples the first time and `None` for a retry. The robot sends the turn, watches the 60-second limit and gives the answer to its game. It also erases the recording when the core asks for it. `Request::Rehearse` runs the same path with a synthetic clip of the game and a closed microphone, and never touches a game. A wake gesture ends it.
- Call `pairing_gesture`, `withdraw_voice` and `reset` only for a gesture on the robot.
- Advertise `hostname(&key)` with mDNS. The apps try it when the last address stops answering.

## Tests

`cargo test -p mayoli-setup` runs Couture 3 against a simulated robot over real sockets. The voice tests replace both engines with stubs. To hear the real ones, follow the [mobile guide](../../apps/mobile/README.md#jouer-une-partie-sans-robot). Its library tests also write the TypeScript types to `apps/mobile/src/native/generated`. Commit them with the Rust change.
