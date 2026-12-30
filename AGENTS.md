## Agent skills

- Before exploring code, check [domain terms and decisions](docs/agents/domain.md).
- For tickets, specs, and Wayfinder maps, follow the [GitHub Issues conventions](docs/agents/issue-tracker.md).
- When assigning triage roles, use the [GitHub labels](docs/agents/triage-labels.md).

## Rust workspace

The host workspace uses edition 2024 and resolver 3. `rust-toolchain.toml` selects `stable` with `rustfmt`, `clippy`, and `riscv32imac-unknown-none-elf`. CI also checks both `no_std` libraries and the native voice engines on Rust 1.85.0.

- `crates/core` (`mayoli-core`): `#![no_std]`, zero-allocation, zero-dependency shared game core. Owns official game state (`Core`), validates every host `EffectBatch` atomically before applying it once, and emits platform-agnostic `Action`s. Keep hardware drivers, clocks, RNG syscalls, UI crates, and AI models out of `crates/core`.
- `crates/modules` (`mayoli-modules`) verifies and activates signed games with `no_std` and `alloc`. The default `cli` feature also builds the offline author tool `mayoli-module`. Disable default features on embedded targets.
- `crates/host` (`mayoli-host`) runs a French voice turn locally. Share one `Host` across connections and hold its `Game` for the whole game. Bind each connection to the approved `VoiceLink`. Use `Module::from_package` with the verified game and the current request context for `Game::turn`. Pass `Action::RequestPauseCommand` to `Game::pause_command` without any quiz context. Feed the result to `Slot::handle` for signed games or `Core::handle` for a standalone core. See [the adapter contract and model setup](crates/host/README.md) for new adapters such as #58.
- `apps/k151` (`mayoli-k151`) exercises the shared core with a simulated host. Keep its board interface, fixed signs, calibration checks, measurements and tests portable. Keep Xtensa-only crates in `[workspace] exclude`. `apps/k151/firmware` has its own Cargo workspace, configuration and lockfiles. It owns the ESP-IDF FFI and the drivers in `board/`.
- `apps/desktop` (`mayoli-desktop`) is the Rune mini-app that plays without a robot. It runs the same `Slot`, signed game and `Host` as the other targets. See [its rules](#desktop-app) before changing it for #55 and [its French guide](apps/desktop/README.md) for use and packaging.

## Signed games

- Keep one adult sheet and one signed file per official game under `modules/<id>/`. Only [Les bébés animaux](modules/bebes-animaux/README.md) belongs there in V1. The two direct-import test files stay under `crates/modules/tests/echo/`. Never commit signing seeds.
- The [author guide](crates/modules/README.md) describes contract 1. A `.mayoli` file starts with an Ed25519 signature over all following bytes, then `MAYOLI01`, a 32-byte author key, UTF-8 JSON and one mono 8 kHz unsigned PCM clip per reply in manifest order. Each JSON or PCM block starts with a little-endian u32 length. Git must preserve the exact bytes.
- For #52 use `Package::fingerprint()` (SHA-256 of the whole file) for recalls. Check policy on install and launch, including bundled files. Contract 1 accepts no executable code. Keep Wasm isolated from drivers and the host verdict.
- Keep turn formatting in `mayoli_modules::instructions`. The verifier counts bytes with the same formatter that the host uses. Check every turn against `MAX_TURN_BYTES` before activation and keep prompt templates in LF format.
- Send access, time, visibility and host events through `Slot::handle` from startup, even before installation and during shutdown. Follow the core rules below. Report `Visible` before installing on desktop. Use `Package::playback` with `Gesture::Character` and reserve `quiz::DIALOGUE_REPLIES` for system messages. Both peers must select the same verified file. For dialogue, the judge chooses a word, uncertainty or stop. The target follows the signed transitions and rejects extra effects. Bind direct calls to `Slot::answer` to the authenticated source, listen ID and attempt. Keep raw audio and transcripts out of the core.
- When `handle` or `answer` returns `CloseMic`, complete or cancel any pending open for that listen ID and close the microphone. Only then call `Slot::mic_closed(listen_id)` and process the returned actions. Only use `Slot::active_core()` for `Recording::new` after that confirmation. Closing the same listen ID again must be safe. Process `StopSending`, `ClearExchange` and alerts immediately, even if closing fails. Use `stop` to abort the turn or retry a failed shutdown, including cleanup of a failed first launch.
- For #55 keep one `Slot` per game ID across updates. Inspect with `Package::verify` and `Slot::prepare`. Recheck adult rights, target and exact file at execution. Stage separately, then pass a `Reauthenticated` controller to `install` or `remove` after consent. Voice access alone grants no configuration rights. Acknowledge each action only after it finishes. Keep the active file and author binding in target storage. Commit the persistent selection only after successful activation. Supply measured limits in bytes. The simulated limits are not K151 measurements.

## Desktop app

- `target.rs` owns the `Slot` and turns `Input` into actions without a clock, socket, sound card or window. `session.rs` supplies them on one thread through `Devices`. `line.rs` carries the encrypted link on both ends. `app.rs` draws the state and sends inputs. Keep every game rule in the core.
- Report an `Indicator` as completed only after Rune presents the frame that contains the sign (`Tx::after_presented`). A sign stays fixed and distinct without text, color or motion. Report speech as completed after the output latency.
- The integrated host uses the same encrypted link on the loopback interface with fresh keys per launch. Another host uses the LAN or direct Tailscale address that the adult chose. The app redials only that host and never fails over.
- `Input::HostChosen(Dial)` replaces the host and grants its voice link. Send it only after `Outside::authenticate` succeeds. #55 adds its adult screens to `app/panel.rs`. The panel hides the game, which closes the microphone, and closes when the window disappears.
- `Settings` holds the X25519 identity and the approved peers. Store it only through `rune::credentials`. Tests use `Credentials::memory()`. Run the app by hand with `RUNE_CREDENTIALS=memory` to leave the real keychain untouched.
- `engines::load` finds `mayoli-whisper` and `mayoli-luth` beside the app and the models in the folder named by `engines::MODELS`. #55 must download the models there.
- Rune needs Rust 1.99, so this crate stays outside the 1.85 checks. Pin `anomalyco/rune` to one `rev` with the `accessibility` feature. This revision needs no `[patch.crates-io]`. If a later one does, use the same `rev` there. Its `Color` fields hold linear light, so check contrast with `Color::contrast`.
- This repository is public. Keep the private brand's graphics and color values out of it. The current palette is neutral grey.

## Verification commands

Run all checks after your last edit (in parallel worktrees, Cargo isolates `target/` per worktree by default; set `CARGO_TARGET_DIR` only if overriding):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check-nostd
cargo lint-nostd
cargo test --workspace
cargo test -p mayoli-modules --no-default-features
cargo run -p mayoli-modules -- verify modules/bebes-animaux/quiz.mayoli
cargo +1.85.0 check-nostd --locked
cargo +1.85.0 test --locked --workspace --exclude mayoli-desktop
```

The `check-nostd` and `lint-nostd` aliases check both libraries without default features on `riscv32imac-unknown-none-elf`. To print both executable hashes, run `cargo test -p mayoli-modules --test seam1 same_binaries -- --nocapture`.

### Couture 2

`cargo test -p mayoli-host --test seam2` runs the model-free checks included in the workspace suite. For changes to the host, also run the native suite with the [pinned models](crates/host/README.md) and synthetic French voices. Use the same audio in both VAD modes. Report transcription, missing answers, verdict and effect errors separately.

```bash
sh crates/host/tests/seam2/fixtures.sh
cargo +1.85.0 check --locked -p mayoli-host --features native --all-targets
cargo clippy -p mayoli-host --all-targets --features native -- -D warnings
cargo test -p mayoli-host --features native --test seam2 -- --nocapture --test-threads=1
```

### Couture 3

`cargo test -p mayoli-desktop` is part of the workspace suite. It plays without a window, microphone, loudspeaker or model, and replays `support::REFERENCE_QUIZ` against the core to compare every state and action. On Linux, install `libasound2-dev` and `pkg-config`. For changes to the desktop app or the host, also play one turn with the real engines, after the Couture 2 fixtures.

```bash
cargo clippy -p mayoli-desktop --all-targets --features native -- -D warnings
cargo build -p mayoli-host --features native --bins
cargo test -p mayoli-desktop --features native --test seam3 native
```

### StackChan K151

The host workspace checks run without Xtensa. For firmware changes also format from the repository root and build from the firmware directory so Cargo loads its local target configuration. Follow the [isolated toolchain setup](apps/k151/README.md).

```bash
cargo fmt --manifest-path apps/k151/firmware/Cargo.toml -- --check
cd apps/k151/firmware
cargo +esp build --release --locked
cargo +esp clippy --release --locked --all-targets -- -D warnings
```

Build offline from the robot. Before any physical write, verify the [official recovery path and the two factory servo zeros](apps/k151/RECOVERY.md) on the reserved device and obtain authorization. Never erase NVS or format assets on failure. Keep dumps and credentials outside the repository. Use synthetic sound only. Report build sizes separately from physical measurements. Run the stationary trial before enabling motors. Keep budgets provisional until measured on hardware.

Keep the simulated device, pairing and voice grant in `apps/k151/src/host.rs`. Never persist a simulated grant or derive presence from Wi-Fi scans. Let `mayoli-core` own pause and resume deadlines. Exercise interruptions with `cargo test -p mayoli-k151 --test bench` and the [USB scenarios](apps/k151/README.md#coupures-et-incidents-simulés).

## Rust conventions

- **Explicit state machines:** model every lifecycle mode and turn stage as a Rust `enum` whose variants hold only valid state data, updated via total `match` transitions (`Core::handle(&mut self, Event) -> StepOutput`). Keep clocks, I/O, audio, and network at adapter boundaries; `clippy.toml` forbids ambient `std::env::var`, `SystemTime::now`, and `Instant::now`.
- **Parse, don't validate:** convert untrusted host proposals and configuration once at the seam (`QuizConfig::new`, `validate_proposal`) into typed values before mutating state. Reject invalid effect batches atomically with zero partial mutations; ignore stale or duplicate `ListenId`, `RequestAttempt`, and `ActionId` events.
- **Adapter feedback invariant:** adapters report real `ActionCompleted` or `ActionFailed` for every `ActionId`. The core waits for speech and the pending mic-off indicator to complete before requesting the fixed listening indicator. The microphone opens only after that indicator succeeds.
- **Time and visibility.** Send `TimeAdvanced` with monotonic milliseconds since boot before each input and 30 seconds after entering pause, even during silence. `Ready` covers the local target. Send `HostReady` for each confirmed presence on the chosen authenticated link. Report a missed presence check with `LinkLost` and `PresenceExpired`. Only the game window drives `GameVisibility`. Desktop targets ignore wake gestures until the adapter reports `Visible` with the window visible and screen unlocked. Send this report before `Ready` on desktop. Closing the game clears host presence and preserves route grants. Confirm presence again with `HostReady` before the next game.
- **Access.** A new core has no grants. Adapters authenticate devices, verify one-time codes and mutual host confirmation, and supply local gestures and system reauthentication. Adapters allocate a stable local `DeviceId` per authenticated device and strictly increasing `CodeId` values for pairing and host invitations across the core's lifetime. Never pass a secret or trust an ID from a network payload. The core rejects reused code IDs, zero and `u32::MAX`. It accepts one pending code for two minutes and up to four configuration devices. Bind each voice grant to the selected host, route and `Access::revision()` shown at approval.
- **Voice.** Use `TargetLink::voice_link()` for authenticated host presence and link loss. Bind each capture to its `ListenId` with `Recording::new` after the core accepts `SpeechCaptured`. Forward each subsequent `StepOutput` to `Recording::handle` before queuing work so `StopSending` and `ClearExchange` interrupt sends and erase audio. Close a blocked stream from the adapter. `RequestPauseCommand` accepts only resume and stop. On `AlertAdult`, keep voice disabled until local verification of all corrections (`ProtectionRestored`) and fresh consent.
- **Safety & lints:** root `Cargo.toml` enforces `unsafe_code = "forbid"`, `unused_must_use = "deny"`, `let_underscore_must_use = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `dbg_macro = "deny"`, and `overflow-checks = true` in release. Keep `crates/core` strictly `#![forbid(unsafe_code)]`; confine any future OS/FFI `unsafe` to a dedicated platform crate.
- **Tests** use one integration-test binary per crate. Reuse `crates/core/tests/support` for simulated targets, pairing and grants, and `crates/modules/tests/support` for signed game sessions. Test observable behavior through the public interfaces.
- **Shared dependencies** belong in `[workspace.dependencies]` with `default-features = false` for portable builds. Reuse `ed25519-dalek`, `snow` (Noise KK), `x25519-dalek`, `sha2` and `zeroize`. Use `opt-level = 3` per crypto crate in development. The optional `native` feature uses `whisper-rs` for Whisper and Silero and `llama-cpp-2` for Luth in separate desktop processes. Keep engine bindings out of the core. Use `cpal`/`rubato` for microphone adapters.
