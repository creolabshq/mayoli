# Local voice host

## Adapter contract

Use one `Host` per service. Load both engines before reporting readiness. Hold the guard from `Host::start` until the game ends. A second start returns `Error::Busy`. Surface memory errors and interrupt the exchange without changing models or hosts.

1. Use the paired peer's X25519 public key and the approved route from access control (#50). Keep private keys in platform storage. The host calls `HostLink::initiate`, the target calls `TargetLink::accept`, then each calls `finish` in that order. Forward the two 48-byte Noise KK messages and the 16-byte confirmation unchanged. Never take the peer key from the relay.
2. Use a reliable byte stream with deadlines. Forward `Action::RequestHostTurn` through `TargetLink::send` with mono 16 kHz signed 16-bit samples (up to 30 seconds) and the clipping flag. The target retains the capture in zeroizing storage only for the core's possible retry. Erase it on `Action::ClearExchange`. Close the stream and discard the link on transport failure.
3. Call `HostLink::receive` and construct `Module::quiz(capture.request.context)` or supply the active module's written rules, data and ordered choices (#51). Pass the request and `capture.input()` to `Game::turn`. Each choice binds a single letter to a core verdict and an effect batch. The transcriber has no access to the expected answer. Whisper flags likely silence and low confidence across the pieces of a word. The confidence thresholds are provisional pending device measurements.
4. Send the fixed 80-byte `HostLink::reply` to `TargetLink::result`. Deliver its event to the core for validation. A malformed choice uses the core's retry mechanism. Handle other errors locally and signal loss of service to the target. No transcript or confidence field exists in the reply.

For clipped, uncertain or blank input, the judge can only request a repeat. The module must offer `AskRepeatUnclear` with `Speak { reply: ASK_REPEAT_UNCLEAR }` alone or followed by `SetAwaitingConfirmation(true)`. Otherwise the host returns `Error::InvalidInput`. Only the spoken repeat is sent for incomplete input. A clear candidate such as “château” on the cat question can start a confirmation.

Use a fresh `Cancel` per turn. On interruption, call `interrupt` from the supervising thread, close any blocked transport and discard pending replies. Never log inputs, outputs or engine diagnostics. Mutable inputs and owned exchange buffers are wiped on return, including errors.

## Desktop engines and tests

For #54, build with `cargo build -p mayoli-host --features native`. Pass trusted absolute paths to the bundled `mayoli-whisper` and `mayoli-luth` binaries and a read-only model directory to `Whisper::load` and `Luth::load`. Each process verifies the model size and SHA-256 before use. The processes use pipes, run one inference each and exit to discard native engine state. Later turns pay the model load cost again. Keep OS crash dumps and diagnostics disabled for these processes. On mobile (#58), provide native `Transcriber` and `Judge` implementations with the same cleanup contract. Keep exchange data out of JavaScript.

The default workspace tests require no models. Native tests need CMake, Clang with libclang, a C++ compiler and the following files in this worktree. Only setup needs network access.

```sh
mkdir -p target/models
curl -fL https://huggingface.co/kurakurai/Luth-2-2B-GGUF/resolve/40262cdf6c48fc1703c0f4f134ce78053f01777c/Luth-2-2B-Q4_K_M.gguf -o target/models/Luth-2-2B-Q4_K_M.gguf
curl -fL https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin -o target/models/ggml-small.bin
curl -fL https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin -o target/models/ggml-silero-v6.2.0.bin
```

Generate synthetic fixtures on macOS with the Jacques and Thomas voices and FFmpeg. Use only these fixtures in `target/voices`. Run the [Couture 2 commands](../../AGENTS.md#couture-2) from the workspace root. The audio test uses the same eight clips with and without Silero. Silero keeps the span from the first to the last speech segment, including pauses between words. The test compares recognized words to the reference, judges the verdict against what was heard, and checks the resulting effects through the shared simulated target. An award for the negated answer fails even if the recognizer dropped the negation.

The pair game loads both rule files at runtime. Its test target validates each effect batch and keeps the first animal across retries. The quiz core on this branch has no pair-game phase. Integration with signed dialogue modules belongs to #51.
