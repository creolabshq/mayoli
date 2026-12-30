# Robot setup protocol

`mayoli-setup` lets an adult configure a robot over the local network. The mobile app uses the adult side now. Rune can reuse it for #55. The K151 firmware needs the robot side for #57.

| Part | Use |
| --- | --- |
| `adult::Adult` | Robots, signed game library, planned changes and recall relay for one adult device |
| `robot::Robot` | Access, games and settings on the robot |
| `Service` | TCP service in front of a `Robot` |
| `examples/robot.rs` | Simulated robot for the apps |

The voice link stays in [`mayoli-host`](../host/README.md). This protocol never carries sound or transcripts.

## Transport

The robot listens on TCP port 47152 (`PORT`). Each frame starts with a big-endian u16 length and holds at most 16 KiB of plaintext.

- **Joining.** A gesture on the robot opens a window of two minutes and three attempts. [SPAKE2](https://www.rfc-editor.org/rfc/rfc9382.html) turns the six-digit code into a key, so someone on the network cannot test codes offline. That key protects a [Noise](https://noiseprotocol.org/noise.html) `XXpsk0` handshake in which both sides learn their long-term X25519 key. The first device gets access at once. The next ones wait for the approval of a device that already has access.
- **Voice host.** An adult invites a host from the app. The code appears in the app, not on the robot. The host proves it with `adult::join_as_host`, waits for the approval and gets no configuration right.
- **Sessions.** Known devices use Noise `IK`. The robot checks the access again for every request.
- **Files.** The robot accepts or refuses the size, version and space before the bytes travel. It verifies the package again before it touches the installed game.

## Adult side

Create one `Adult` per app with a `Platform`. `Platform::load` must return an error when the vault is locked, never an empty value, because an empty vault creates a new identity. `authenticate` runs the system prompt and blocks the worker. Commands that change access, voice, or games call it first.

Send each `Command` and show each `State`. Call `set_visible(false)` when the app leaves the screen. It closes every link and stops the polling.

A removal or an installation becomes a `Change`. It stays visible until the robot has applied it. The app checks the rights, the robot key, the installed file and the recalls again at each attempt. `Command::Apply` with `stop` interrupts the current game. An older adult decision never interrupts a game by itself.

`Catalog::notices` holds the recall list signed by Mayoli. The app sends the same bytes until `Status::notices` reaches their revision.

## Robot side

Implement `Board` for the screen, the Wi-Fi, the flash and the game actions. `Robot` owns the only `Core` that decides on access and copies its decisions to each game `Slot`.

- `store` must replace a file atomically. `promote` moves the staged game to its place after its first launch succeeded.
- Send the host, link, gesture and action events to `Robot::event`. Drain `next_action` after each event and after each network request.
- Close the microphone, then call `mic_closed`.
- Call `pairing_gesture`, `withdraw_voice` and `reset` only for a gesture on the robot.
- Advertise `hostname(&key)` with mDNS. The apps try it when the last address stops answering.

## Tests

`cargo test -p mayoli-setup` runs Couture 3 against a simulated robot over real sockets. Its library tests also write the TypeScript types to `apps/mobile/src/native/generated`. Commit them with the Rust change.
