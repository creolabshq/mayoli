# Robot setup protocol

`mayoli-setup` lets an adult configure a robot over the local network. The mobile app and the [Rune app](../../apps/desktop/README.md) use the adult side. The K151 firmware needs the robot side for #57.

| Part | Use |
| --- | --- |
| `adult::Adult` | Robots, signed game library, planned changes and recall relay for one adult device |
| `robot::Robot` | Access, games and settings on the robot |
| `Service` | TCP service in front of a `Robot` |
| `examples/robot.rs` | Simulated robot for the apps |

The voice link stays in [`mayoli-host`](../host/README.md). This protocol never carries sound or transcripts. `VoiceLine` in [`apps/k151`](../../apps/k151/README.md#liaison-avec-les-appareils-de-la-maison) puts a `Robot` on that link.

## Transport

The robot listens on TCP port 47152 (`PORT`). Each frame starts with a big-endian u16 length and holds at most 16 KiB of plaintext.

- **Joining.** A gesture on the robot opens a window of two minutes and three attempts. [SPAKE2](https://www.rfc-editor.org/rfc/rfc9382.html) turns the six-digit code into a key, so someone on the network cannot test codes offline. That key protects a [Noise](https://noiseprotocol.org/noise.html) `XXpsk0` handshake in which both sides learn their long-term X25519 key. The first device gets access at once. The next ones wait for the approval of a device that already has access.
- **Voice host.** An adult invites a host from the app. The code appears in the app, not on the robot. The host proves it with `adult::join_as_host`, waits for the approval and gets no configuration right.
- **Sessions.** Known devices use Noise `IK`. The robot checks the access again for every request.
- **Files.** The robot accepts or refuses the size, the space and a recalled file before the bytes travel. It verifies the package, its author and its version before it stops a game or touches the installed one.

## Adult side

Create one `Adult` per app with a `Platform`. `Platform::load` must return an error when the vault is locked, never an empty value, because an empty vault creates a new identity. If the app already holds its key elsewhere, return it from `identity`. The saved bytes then contain no secret. `authenticate` runs the system prompt and blocks the worker. Commands that change access, voice, or games call it first.

Send each `Command` and show each `State`. Call `set_visible(false)` when the app leaves the screen. It closes every link and stops the polling. Dropping an `Adult` ends its work in the background. `close` waits for the end, for example before you open the same vault again.

A removal or an installation becomes a `Change`. It stays visible until the robot has applied it. The app checks the rights, the robot key, the installed file and the recalls again at each attempt. `Command::Apply` with `stop` interrupts the current game. An older adult decision never interrupts a game by itself.

The robot applies an access, voice or settings decision first and stores it next, so a withdrawal closes the microphone even if the flash fails. The app then shows an error, and the same command is safe to send again. The robot repeats a failed write at its next event. The app also sends a withdrawal again by itself, because a restart before that write brings the old access back.

`Catalog::notices` holds the recall list signed by Mayoli. The app sends the same bytes until `Status::notices` reaches their revision.

`Command::Rehearse` tests the voice without the microphone. It needs a linked host and no game in progress. Read the result in `Status::trial`, and in `Status::host_trouble` the reason why the host cannot serve. `Command::RestoreProtection` brings the voice back after an incident and asks for the adult's consent.

## Robot side

Implement `Board` for the screen, the Wi-Fi, the flash and the game actions. `Robot` owns the only `Core` that decides on access and copies its decisions to each game `Slot`.

- `store` must replace a file atomically. `promote` moves the staged game to its place after its first launch succeeded. `erase_game` succeeds if the file is already gone. If one of them fails, the robot keeps the installed game and the app offers a new attempt.
- Give every stored game to `Robot::open`. It skips a file that no longer opens, and the adult can install the game again.
- `perform` runs the closing orders of a stopped game at once. For `CloseMic`, also cancel an `OpenMic` that is still in progress. If a closing order fails after a failed first launch, the robot repeats it at its next event and accepts no other installation or removal before it succeeds.
- Send the host, link, gesture and action events to `Robot::event`. Drain `next_action` after each event and after each network request.
- Close the microphone, then call `mic_closed`. No game starts while a microphone has not confirmed that it is closed.
- A game that reports an incident cuts the voice for all games. Only `ProtectionRestored` and a new consent bring it back.
- If a microphone does not close, the robot repeats the stop at each event.
- If the flash refuses a recall list or a recalled game does not stop, the robot confirms nothing. Until the same bytes succeed, it refuses other games and any list that lifts one of those recalls.
- For each voice connection, call `voice_call(route)`. It gives the approved host and the game in progress, or the next one. Close the line when that answer changes. Report a host that cannot serve with `host_failed` and the end of a test with `rehearsed`.
- Call `pairing_gesture`, `withdraw_voice` and `reset` only for a gesture on the robot.
- Advertise `hostname(&key)` with mDNS. The apps try it when the last address stops answering.

## Tests

`cargo test -p mayoli-setup` runs Couture 3 against a simulated robot over real sockets. Its library tests also write the TypeScript types to `apps/mobile/src/native/generated`. Commit them with the Rust change.
