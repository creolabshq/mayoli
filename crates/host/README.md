# Local voice host

## Adapter contract

Use one `Host` per service. Load both engines before reporting readiness. Hold the guard from `Host::start` until the game ends. A second start returns `Error::Busy`. Surface memory errors and interrupt the exchange without changing models or hosts.

1. Use the paired peer's X25519 public key and the approved `VoiceLink` (#50). Both endpoints must select the same route. Each assigns its own local ID to the host. Keep private keys in platform storage. The host calls `HostLink::initiate`, the target calls `TargetLink::accept`, then each calls `finish` in that order. Forward the 48-byte Noise KK opening, the 80-byte answer and the 16-byte confirmation unchanged. The target passes the fingerprint of its game to `accept`, and the host reads it from `HostLink::game`. Never take keys or device IDs from the relay.
2. Before each input, give the core `TimeAdvanced` with monotonic milliseconds since boot. Also wake it at the 30-second pause deadline, even during silence or an active write. Send `HostReady(target_link.voice_link())` on confirmed presence. For signed games, pass all events to `Slot::handle`. After `SpeechCaptured`, close the microphone, confirm with `Slot::mic_closed` and process its actions. Give `Recording::new` the resulting `Slot::active_core()`, the microphone's original `ListenId`, a `Zeroizing<Vec<i16>>` of mono 16 kHz samples (up to 30 seconds) and the clipping flag. For `RequestHostTurn(request)` on a signed game, compute its data on the target with `slot.compute(&request.context).unwrap_or_default()`. A failed calculation leaves the turn playable. Pass the action, that text and the recording to `TargetLink::send`. Use an empty text for `RequestPauseCommand` and the standalone core. Reuse the recording only for the core's retry.
3. Call `HostLink::receive` and match `capture.action`. For a signed game, both peers verify the package. The host looks up `HostLink::game` among its own verified files and reports `Error::Game` when it has no such file. For `RequestHostTurn(request)`, pass the request, `Module::from_package(&package, request.context, &capture.computed)?` and `capture.input()` to `Game::turn`. `Module::quiz` is available for the standalone core. For `RequestPauseCommand`, pass the action and input to `Game::pause_command`. This request carries no quiz context. Only resume and stop can produce a proposal.
4. Pass the action and decision, including `Err(Error::OutOfMemory)`, to `HostLink::reply`. Send its fixed 80-byte frame to `TargetLink::result` and deliver the event to `Slot::handle` or the standalone `Core::handle`. For a dialogue, the host sends a word index, uncertainty or stop. The slot rejects any extra effects and uses the signed transition table. The target derives the source from the authenticated link. A malformed choice or an unrecognized pause command triggers the core's single retry. The core checks the listen ID and attempt of `HostOutOfMemory` before applying its link loss rules. No transcript or confidence field exists in the reply.

5. Report presence between turns on the same stream. The host sends `HostLink::presence` with `Ok` or the reason it cannot play. `TargetLink::result` returns `HostReady` or that error. A target that changes games closes the stream and opens another. Treat a missing presence as `PresenceExpired`. `apps/desktop/src/line.rs` implements both ends.
6. To test the route, send `Recording::rehearsal`, a synthetic phrase with the microphone off. It loads both engines and returns through the same encrypted path. Discard the decision and close the stream afterwards so that the host releases its game.

Feed every subsequent `StepOutput` to `Recording::handle` before queuing work. Share the recording with the writer so the event loop can interrupt it. `StopSending` or a matching `ClearExchange` erases the samples and blocks further writes, including queued retries. Use a reliable stream with deadlines. The adapter must close the stream to unblock a pending system call. Discard the transport after a failed or interrupted write. Report transport loss separately with `LinkLost`, `target_link.voice_link()` and the observed cause.

The transcriber has no access to the expected answer. Whisper flags likely silence, text without letters or digits and low confidence across the pieces of a word. The confidence thresholds are provisional pending device measurements.

For clipped, uncertain or wordless quiz input, the judge can only request a repeat. The module must offer `AskRepeatUnclear` with `Speak { reply: ASK_REPEAT_UNCLEAR }` alone or followed by `SetAwaitingConfirmation(true)`. Otherwise the host returns `Error::InvalidInput`. Only the spoken repeat is sent for incomplete input. A clear candidate such as “château” on the cat question can start a confirmation.

Use a fresh `Cancel` per turn. On interruption, call `interrupt` from the supervising thread, close any blocked transport and discard pending replies. Never log inputs, outputs or engine diagnostics. Mutable inputs and owned exchange buffers are wiped on return, including errors.

## Control channel to the robot

`link/control.rs` carries every adult request to a robot. Devices always call the robot, on TCP port 47151. The first byte is a `Purpose`, in clear.

| Purpose | Handshake | Then |
| --- | --- | --- |
| `Voice(route)` | Noise KK, started by the host as above | The [adapter contract](#adapter-contract) |
| `Control` | Noise IK with the robot's known identity | One `Request`, an optional file and one `Reply` at a time |
| `Pairing`, `Invitation` | Noise XXpsk3 with the one-time `Code` | One `Reply`, then the stream closes |

A `Code` has 12 characters without I, L, O or U, about 60 bits. A wrong code fails the handshake and leaves the pending code usable until it expires. The robot accepts files only from an approved device. Each `Reply` holds the outcome and, for an approved device, the full `Status`. The robot identifies the caller by its authenticated key and ignores any identity in the payload for access rights.

## Desktop engines and tests

Build with `cargo build -p mayoli-host --features native`. Pass trusted absolute paths to the bundled `mayoli-whisper` and `mayoli-luth` binaries and a read-only model directory to `Whisper::load` and `Luth::load`. Each process verifies the model size and SHA-256 before use. `src/models.rs` holds the names, addresses, sizes and hashes for the engines and for the desktop app. The processes use pipes, run one inference each and exit to discard native engine state. Later turns pay the model load cost again. Keep OS crash dumps and diagnostics disabled for these processes. On mobile (#58), provide native `Transcriber` and `Judge` implementations with the same cleanup contract. Keep exchange data out of JavaScript.

The default workspace tests require no models. Native builds need CMake, Clang with libclang and a C++ compiler. Use libclang 18–21. Our Rust 1.85-compatible Whisper dependency uses `bindgen` 0.71, which [misreads some C structures with Clang 22](https://github.com/rust-lang/rust-bindgen/blob/main/CHANGELOG.md#0721-2025-08-31). CI uses Ubuntu 24.04. On Linux with multiple versions installed, select a compatible one with `LIBCLANG_PATH`, for example `export LIBCLANG_PATH=/usr/lib/llvm-21/lib`.

Native tests need the following files in this worktree. Only setup needs network access.

```sh
mkdir -p target/models
curl -fL https://huggingface.co/kurakurai/Luth-2-2B-GGUF/resolve/40262cdf6c48fc1703c0f4f134ce78053f01777c/Luth-2-2B-Q4_K_M.gguf -o target/models/Luth-2-2B-Q4_K_M.gguf
curl -fL https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin -o target/models/ggml-small.bin
curl -fL https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin -o target/models/ggml-silero-v6.2.0.bin
```

Generate synthetic fixtures on macOS with the Jacques and Thomas voices and FFmpeg. Use only these fixtures in `target/voices`. Run the [Couture 2 commands](../../AGENTS.md#couture-2) from the workspace root. The audio test uses the same eight clips with and without Silero. Silero keeps the span from the first to the last speech segment, including pauses between words. The test compares recognized words to the reference, judges the verdict against what was heard, and checks the resulting effects through the shared simulated target. An award for the negated answer fails even if the recognizer dropped the negation.

The native suite runs the same French cases and confirmation turn against the standalone quiz and the verified quiz package. Keep the model instructions in LF format on all platforms. Changing the line endings changes the tokens Luth receives.

The pair test uses two rule files and a simulated target to judge a pair in one utterance. The signed game tests import the A and B files from `crates/modules/tests/echo/` and use one word per turn. They exercise the authenticated link with simulated engines and run the same packages through Luth with typed input in the native suite.
