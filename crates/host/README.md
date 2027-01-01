# Local voice host

## Adapter contract

Use one `Host` per service. Load both engines before reporting readiness. Hold the guard from `Host::start` until the game ends. A second start returns `Error::Busy`. Surface memory errors and interrupt the exchange without changing models or hosts.

1. Use the paired peer's X25519 public key and the approved `VoiceLink` (#50). Both endpoints must select the same route. Each assigns its own local ID to the host. Keep private keys in platform storage. The host calls `HostLink::initiate` with the local address of its socket, the target calls `TargetLink::accept` with the peer address that it sees, then each calls `finish` in that order. Forward the 66-byte Noise KK opening, the 80-byte answer and the 16-byte confirmation unchanged. The target passes the fingerprint of its game to `accept`, and the host reads it from `HostLink::game`. Never take keys or device IDs from the relay.
2. Before each input, give the core `TimeAdvanced` with monotonic milliseconds since boot. Also wake it at the 30-second pause deadline, even during silence or an active write. Send `HostReady(target_link.voice_link())` on confirmed presence. For signed games, pass all events to `Slot::handle`. After `SpeechCaptured`, close the microphone, confirm with `Slot::mic_closed` and process its actions. Give `Recording::new` the resulting `Slot::active_core()`, the microphone's original `ListenId`, a `Zeroizing<Vec<i16>>` of mono 16 kHz samples (up to 30 seconds) and the clipping flag. For `RequestHostTurn(request)` on a signed game, compute its data on the target with `slot.compute(&request.context).unwrap_or_default()`. A failed calculation leaves the turn playable. Pass the action, that text and the recording to `TargetLink::send`. Use an empty text for `RequestPauseCommand` and the standalone core. Reuse the recording only for the core's retry.
3. Call `HostLink::receive` and match `capture.action`. For a signed game, both peers verify the package. The host looks up `HostLink::game` among its own verified files and reports `Error::Game` when it has no such file. For `RequestHostTurn(request)`, pass the request, `Module::from_package(&package, request.context, &capture.computed)?` and `capture.input()` to `Game::turn`. `Module::quiz` is available for the standalone core. For `RequestPauseCommand`, pass the action and input to `Game::pause_command`. This request carries no quiz context. Only resume and stop can produce a proposal.
4. Pass the action and decision, including `Err(Error::OutOfMemory)`, to `HostLink::reply`. Send its fixed 80-byte frame to `TargetLink::result` and deliver the event to `Slot::handle` or the standalone `Core::handle`. For a dialogue, the host sends a word index, uncertainty or stop. The slot rejects any extra effects and uses the signed transition table. The target derives the source from the authenticated link. A malformed choice or an unrecognized pause command triggers the core's single retry. The core checks the listen ID and attempt of `HostOutOfMemory` before applying its link loss rules. No transcript or confidence field exists in the reply.
5. Report presence between turns on the same stream. The host sends `HostLink::presence` with `Ok` or the reason it cannot play. `TargetLink::result` returns `HostReady` or that error. A target that changes games closes the stream and opens another. Treat a missing presence as `PresenceExpired`.
6. To test the route, send `Recording::rehearsal`, a synthetic phrase with the microphone off. It loads both engines and returns through the same encrypted path. Discard the decision and close the stream afterwards so that the host releases its game.

`src/line.rs` holds the connection that the desktop app, the phone app and the robot share. `greet` and `accept` are the two ends of the handshake. `Service` holds the engines and finds each game through `Games`. `attend` calls a robot, keeps its line open and serves its turns until the `Attendance` is dropped. It calls again at once after a game. `host` serves one open stream and is the only host loop.

`sound::Ear` finds the start and the end of an answer in the samples of a microphone. `sound::voiced` turns the unsigned 8-bit, 8 kHz clip of a signed game into 16 kHz samples.

Feed every subsequent `StepOutput` to `Recording::handle`, or its actions to `Recording::follow`, before queuing work. Share the recording with the writer so the event loop can interrupt it. `StopSending` or a matching `ClearExchange` erases the samples and blocks further writes, including queued retries. Use a reliable stream with deadlines. The adapter must close the stream to unblock a pending system call. Discard the transport after a failed or interrupted write. Report transport loss separately with `LinkLost`, `target_link.voice_link()` and the observed cause.

The transcriber has no access to the expected answer. Whisper flags likely silence, text without letters or digits and low confidence across the pieces of a word. The confidence thresholds are provisional pending device measurements.

For clipped, uncertain or wordless quiz input, the judge can only request a repeat. The module must offer `AskRepeatUnclear` with `Speak { reply: ASK_REPEAT_UNCLEAR }` alone or followed by `SetAwaitingConfirmation(true)`. Otherwise the host returns `Error::InvalidInput`. Only the spoken repeat is sent for incomplete input. A clear candidate such as “château” on the cat question can start a confirmation.

Use a fresh `Cancel` per turn. On interruption, call `interrupt` from the supervising thread, close any blocked transport and discard pending replies. Never log inputs, outputs or engine diagnostics. Mutable inputs and owned exchange buffers are wiped on return, including errors.

## Voice line of the robot

The host calls the robot on TCP port 47151 (`PORT`), so the host needs no open port. It sends one byte for the route in clear with `announce`, then starts the Noise KK handshake as above. The robot reads the route with `announced` and refuses one that has no consent. The first encrypted message carries the address and port of the host. On the home network, the robot refuses a peer whose address is not local according to `route_of` or differs from that message, because a relay or a Tailscale gateway changed it. Only loopback is exempt, for the [Android emulator](../../apps/mobile/README.md#développer). Another VPN that routes private addresses unchanged passes as the home network. The robot cannot check a claim of Tailscale, which needs its own consent. Adults configure the robot with [`mayoli-setup`](../setup/README.md) on another port. `VoiceLine` in [`apps/k151`](../../apps/k151/README.md#liaison-avec-les-appareils-de-la-maison) is the end of the robot.

## Models

`src/models.rs` holds the names, addresses, sizes and SHA-256 values of the three files for all adapters. `Models::store` is the only way to add one. The adapter brings the bytes into a `.part` file, for example with a download that resumes. The file takes its final name after its SHA-256 matches.

## Phone engines

Phones cannot start helper processes. The `embedded` feature runs Whisper and Luth in the process of the app with `embedded::load`. Both keep their weights loaded, create a new state for each turn and free it after the turn. The native libraries free that state without overwriting it. Interrupt the `Cancel` given to `load` to stop a loading. The desktop binaries use the same code.

- Whisper and llama.cpp each bring their own version of ggml. `whisper.cmake` renames the symbols of the Whisper copy, so one binary can hold both. It keeps a weak `ggml_log_set` for `mayoli-whisper`, because `whisper-rs` calls that name and this binary has no llama.cpp. `.cargo/config.toml` gives this file to CMake. Run `cargo clean -p whisper-rs-sys` after a change to it.
- The engines run on the CPU with four threads. An ARM phone needs the `dotprod` and `fp16` instructions. Without them, `load` returns `Error::Engine`.
- Luth checks an interruption every 32 tokens. Whisper checks it at each step of its graphs, because `whisper.cmake` passes the abort callback to its backends. The result is discarded in both cases.

## Desktop engines and tests

Build with `cargo build -p mayoli-host --features native`. Pass trusted absolute paths to the bundled `mayoli-whisper` and `mayoli-luth` binaries and a read-only model directory to `Whisper::load` and `Luth::load`. Each process verifies the model size and SHA-256 before use. The processes use pipes, run one inference each and exit to discard native engine state. Later turns pay the model load cost again. Keep OS crash dumps and diagnostics disabled for these processes.

The default workspace tests require no models. Native builds need CMake, Clang with libclang and a C++ compiler. Use libclang 18–21. Our Rust 1.85-compatible Whisper dependency uses `bindgen` 0.71, which [misreads some C structures with Clang 22](https://github.com/rust-lang/rust-bindgen/blob/main/CHANGELOG.md#0721-2025-08-31). CI uses Ubuntu 24.04. On Linux with multiple versions installed, select a compatible one with `LIBCLANG_PATH`, for example `export LIBCLANG_PATH=/usr/lib/llvm-21/lib`.

Native tests need the following files in this worktree. Only setup needs network access.

```sh
mkdir -p target/models
curl -fL https://huggingface.co/kurakurai/Luth-2-2B-GGUF/resolve/40262cdf6c48fc1703c0f4f134ce78053f01777c/Luth-2-2B-Q4_K_M.gguf -o target/models/Luth-2-2B-Q4_K_M.gguf
curl -fL https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin -o target/models/ggml-small.bin
curl -fL https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin -o target/models/ggml-silero-v6.2.0.bin
```

Generate synthetic fixtures on macOS with the Jacques and Thomas voices and FFmpeg. The files after `negation` are for a whole game with the [simulated robot](../../apps/mobile/README.md#jouer-une-partie-sans-robot). Use only these fixtures in `target/voices`. Run the [Couture 2 commands](../../AGENTS.md#couture-2) from the workspace root. The audio test uses the same eight clips with and without Silero. Silero keeps the span from the first to the last speech segment, including pauses between words. The test compares recognized words to the reference, judges the verdict against what was heard, and checks the resulting effects through the shared simulated target. An award for the negated answer fails even if the recognizer dropped the negation.

Replace `native` with `embedded` to run the same suite with the phone engines.

The native suite runs the same French cases and confirmation turn against the standalone quiz and the verified quiz package. Keep the model instructions in LF format on all platforms. Changing the line endings changes the tokens Luth receives.

The pair test uses two rule files and a simulated target to judge a pair in one utterance. The signed game tests import the A and B files from `crates/modules/tests/echo/` and use one word per turn. They exercise the authenticated link with simulated engines and run the same packages through Luth with typed input in the native suite.
