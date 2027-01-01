## Agent skills

- Before exploring code, check [domain terms and decisions](docs/agents/domain.md).
- For tickets, specs, and Wayfinder maps, follow the [GitHub Issues conventions](docs/agents/issue-tracker.md).
- When assigning triage roles, use the [GitHub labels](docs/agents/triage-labels.md).

## Rust workspace

The host workspace uses edition 2024 and resolver 3. `rust-toolchain.toml` selects `stable` with `rustfmt`, `clippy`, and `riscv32imac-unknown-none-elf`. CI also checks both `no_std` libraries and the native voice engines on Rust 1.85.0.

- `crates/core` (`mayoli-core`): `#![no_std]`, zero-allocation, zero-dependency shared game core. Owns official game state (`Core`), validates every host `EffectBatch` atomically before applying it once, and emits platform-agnostic `Action`s. Keep hardware drivers, clocks, RNG syscalls, UI crates, and AI models out of `crates/core`.
- `crates/modules` (`mayoli-modules`) verifies and activates signed games with `no_std` and `alloc`. The default `cli` feature also builds the offline author tool `mayoli-module`. Disable default features on embedded targets.
- `crates/host` (`mayoli-host`) runs a French voice turn locally. Share one `Host` across connections and hold its `Game` for the whole game. Bind each connection to the approved `VoiceLink`. Use `Module::from_package` with the verified game, the current request context and `Capture::computed` for `Game::turn`. Pass `Action::RequestPauseCommand` to `Game::pause_command` without any quiz context. Both microphones use `sound::Ear` to find the start and the end of an answer. Feed the result to `Slot::handle` for signed games or `Core::handle` for a standalone core. The computer and the phone share `line.rs` (handshake, `Service`, `attend`, the host loop) and `models.rs` (the pinned models and `Models::store`). Never write a second one in an app. See [the adapter contract and model setup](crates/host/README.md).
- `crates/setup` (`mayoli-setup`) holds the encrypted setup protocol between adult apps and a robot. `adult::Adult` runs in the apps, `robot::Robot` behind `Service` on the target. `RobotView::voice_contact` gives the robot that a device serves as voice host. `adult/voice.rs` keeps the engines of a phone. Read [its guide](crates/setup/README.md) before any change to pairing, access or file transfer.
- `apps/mobile` is the Expo app for iOS and Android. `apps/mobile/rust` (`mayoli-mobile`) is its UniFFI bridge and the only workspace crate that allows `unsafe`, for the generated bindings.
- `apps/k151` (`mayoli-k151`) is the robot. `body.rs` implements the setup `Board` on top of `body::Hardware` and turns gestures, sound and motion into core events. `robot.rs` holds the `VoiceLine` for a computer or a phone, `vault.rs` the files. `Bench` in `lib.rs` checks the board with a simulated host. Keep all of this portable and tested. `apps/k151/firmware` only adapts the ESP-IDF drivers in `board/` to `Hardware`. It has its own Cargo workspace, configuration and lockfiles. Keep Xtensa-only crates in `[workspace] exclude`.
- `apps/desktop` (`mayoli-desktop`) is the Rune mini-app that plays without a robot. It runs the same `Slot`, signed game and `Host` as the other targets. It also holds the adult settings for the computer and for a K151. See [its rules](#desktop-app) before changing it and [its French guide](apps/desktop/README.md) for use and packaging.

## Signed games

- Keep one adult sheet and one signed file per official game under `modules/<id>/`. Only [Les bébés animaux](modules/bebes-animaux/README.md) belongs there in V1. The two direct-import test files stay under `crates/modules/tests/echo/`. Never commit signing seeds.
- The [author guide](crates/modules/README.md) describes contracts 1 and 2. A `.mayoli` file starts with an Ed25519 signature over all following bytes, then `MAYOLI01`, a 32-byte author key, UTF-8 JSON, the WebAssembly program for contract 2 only, and one mono 8 kHz unsigned PCM clip per reply in manifest order. Each block starts with a little-endian u32 length. Git must preserve the exact bytes.
- **Wasm.** `crates/modules/src/compute.rs` is the only place that runs module code. It runs on the target, never on a phone, with no imports, at most 8 KiB of code, a fresh instance per call, one 64 KiB page, 1 KiB of text output and a duration cap in `Limits::fuel`. Zero fuel refuses contract 2 before compiling it. Call `Slot::compute` with the context of each `RequestHostTurn`, treat an error as empty text and send the result through `TargetLink::send`. The host drops a text that the judge has no room for and asks again without it. The output is prompt data and never a verdict. `FUEL` is the one value for the K151 and Rune, so games behave the same. Keep it at zero until key `w` of the firmware measures 5 ms per whole call on a real board with `calibrate`. Add any slower loop to `slowest.wat` and rebuild `slowest.wasm` from it.
- Keep `wasmi` at 0.41.3 until the Rust floor rises. Versions 0.42 to 0.46.0 have a [use-after-free](https://github.com/advisories/GHSA-g4v2-cjqp-rfmq) and later fixed versions need Rust 1.86. Version 0.41.3 panics on some malformed programs, mostly on 32-bit targets, for example on [data segments whose end overflows](https://github.com/wasmi-labs/wasmi/pull/1554). `loads_without_panic` reads every program first with a newer `wasmparser`. Keep both. After any change to them, also run the [32-bit check](#32-bit-check).
- **Recalls and incompatibilities.** `Registry` holds one cumulative list signed by Mayoli's own key: a 64-byte Ed25519 signature, `MAYOLIR1`, then JSON with `revision`, `recalls` and `incompatibilities`. It blocks exact files by `Package::fingerprint()`. Keep one registry per target and give a clone to every slot, including for bundled games. Apply the stored list first and launch nothing if it cannot be read. Load the active file at boot with `Slot::restore`. On a new list, `Registry::apply` returns the next registry and leaves the current one unchanged. Replace the stored bytes atomically, then pass the next registry to `Slot::enforce` on every slot, even if the write failed. When the write and every `enforce` succeed, keep the next registry and acknowledge its `revision()`. Otherwise keep the current one, create no slot and retry with the same bytes. Until then, accept no other list except a newer one that keeps every recall of the unfinished list. A recall stops the game at once. An incompatibility lets a started round finish, drops any offer to play and blocks only its `Target`. A withdrawn game never enters the list. A blocked file stays in place until an adult replaces or removes it.
- Relay the signed bytes unchanged over the local link. The list needs no adult consent because Mayoli signs it and it never lifts a recall. Until the target acknowledges a revision, send the list again at each connection and show its recalls as pending. A target that loses power after a failed write restarts with the old list. Read `Slot::block()` for the reason and the verified compatible version, and check that version's fingerprint before offering it. On a phone, build one `Registry` per target to warn before a transfer.
- Keep turn formatting in `mayoli_modules::instructions`. The verifier counts bytes with the same formatter that the host uses. Check every turn against `MAX_TURN_BYTES` before activation and keep prompt templates in LF format.
- Send access, time, visibility and host events through `Slot::handle` from startup, even before installation and during shutdown. Follow the core rules below. Report `Visible` before installing on desktop. Use `Package::playback` with `Gesture::Character` and reserve `quiz::DIALOGUE_REPLIES` for system messages. Both peers must select the same verified file. For dialogue, the judge chooses a word, uncertainty or stop. The target follows the signed transitions and rejects extra effects. Bind direct calls to `Slot::answer` to the authenticated source, listen ID and attempt. Keep raw audio and transcripts out of the core.
- When `handle` or `answer` returns `CloseMic`, complete or cancel any pending open for that listen ID and close the microphone. Only then call `Slot::mic_closed(listen_id)` and process the returned actions. Only use `Slot::active_core()` for `Recording::new` after that confirmation. Closing the same listen ID again must be safe. Process `StopSending`, `ClearExchange` and alerts immediately, even if closing fails. Use `stop` to abort the turn or retry a failed shutdown, including cleanup of a failed first launch.
- Use one `Shelf` on the desktop. On a robot, `crates/setup/src/robot.rs` keeps one `Slot` per game itself. A `Shelf` keeps one `Slot` per game ID across updates, moves the single `Core` state (time, access, visibility) to the slot that plays, and keeps author bindings after a removal. The host presence stays behind, because a host confirms one exact file. Inspect with `Shelf::prepare`. Recheck adult rights, target and exact file at execution, then pass a `Reauthenticated` controller to `install` or `remove`. `Shelf::choose` takes effect at the next wake. Voice access alone grants no configuration rights. Acknowledge each action only after it finishes. Keep the active files, author bindings and settings in target storage and write them only after the change succeeds. Supply measured limits in bytes. The simulated limits are not K151 measurements.

## Desktop app

- `target.rs` owns the `Shelf` and turns `Input` into actions without a clock, socket, sound card or window. `session.rs` supplies them on one thread through `Devices`. `line.rs` is the target end of the encrypted link and the door for another computer. The host end is in `mayoli_host::line`. `library.rs` stores the games, the shelf index, the recall list and the file in which `Adult` saves its robots. `robot.rs` implements `Platform` for `Adult`. `app.rs` draws the state and sends inputs. Keep every game rule in the core.
- Report an `Indicator` as completed only after Rune presents the frame that contains the sign (`Tx::after_presented`). A sign stays fixed and distinct without text, color or motion. Report speech as completed after the output latency.
- The integrated host uses the same encrypted link on the loopback interface with fresh keys per launch. Another host uses the LAN or direct Tailscale address that the adult chose. The app redials only that host and never fails over. If the stored settings are unreadable at startup, the app uses the integrated host with a warning and leaves the entry untouched until an adult saves.
- `Input::HostChosen(Dial)` replaces the host and grants its voice link. Send it only after `Outside::authenticate` succeeds. The panel (`app/panel.rs`, one file per tab in `app/panel/`) hides the game, which closes the microphone. When the window disappears, the panel closes and any pending approval expires.
- **Adult consent.** Opening the panel is one approval. Each change to an access, host, route or installed game asks again through `Mayoli::confirm_adult`. `Adult` asks through `Platform::authenticate`, which reaches the same function and is refused when the panel is closed. Save settings through `Mayoli::change`, which reads the stored value again first.
- `Settings` holds the X25519 identity, the approved peers and the robot to which this computer lends its voice. Windows caps one credential at 2,560 bytes and `the_longest_settings_fit_in_every_system_keychain` guards it, so put anything longer in `Library`. `Platform::identity` gives the secret to `Adult`, so it never reaches `robots.json`. Store settings only through `rune::credentials`. `Mayoli::with_store` runs these accesses in order, one at a time and off the window thread. Tests use `Credentials::memory()`. Run the app by hand with `RUNE_CREDENTIALS=memory` to leave the real keychain untouched. The games folder has no such switch.
- **Robot.** `adult::Adult` talks to the robot, as on the phone. `Companion` sends it each `Command`, shows its `State` and derives from that state the routes on which this computer lends its voice. It opens `Adult` in `Mayoli::with_store`, once the identity is known. `Adult` and `Library` share the games folder, so never send `Command::Discard`. Keep polling when the window is hidden, because the voice follows the state of the robot.
- **Host for the robot.** `mayoli_host::line::attend` calls the robot, so this computer needs no open port. It runs apart from the window and stays available when the window is minimized or the screen is locked. The robot closes the voice line at the end of each game, which frees the host. One `Service` shares the engines and refuses a second game with `Error::Busy`. It looks for a missing game again every two seconds, so an import soon serves a waiting robot.
- **Recall key.** `assets/recalls/key` and `assets/recalls/list` hold a development key and its signed empty list, because the production key does not exist yet. No one kept the seed. Before the first release, replace both files together with the production public key and a list it signed. Each release embeds the latest list and `Library::open` applies the stored one first.
- `engines::load` finds `mayoli-whisper` and `mayoli-luth` beside the app and the models in the folder named by `engines::MODELS`. `engines::prepare` fills that folder with the system's `curl` or from a folder, and checks each SHA-256 before the file takes its final name.
- **Text size.** `view` applies the system text scale with `cx.zoom`. After that, `cx.window_size()` and element rectangles are already divided by the scale. Text inside a row needs `.wrap().shrink()`.
- Rune needs Rust 1.99, so this crate stays outside the 1.85 checks. Pin `anomalyco/rune` to one `rev` with the `accessibility` feature. This revision needs no `[patch.crates-io]`. If a later one does, use the same `rev` there. Its `Color` fields hold linear light, so check contrast with `Color::contrast`.
- This repository is public. Keep the private brand's graphics and color values out of it. The current palette is neutral grey.

## Mobile app

- Keep keys, network, signatures, recalls and planned changes in Rust. The TypeScript code sends a `Command` and shows a `State`. Add a screen need to `crates/setup/src/adult`, run `pnpm bindings`, then use the generated type.
- The phone configures the robot and can host its voice. Never add a microphone permission, a background mode, a permanent service or a call to `Slot::compute`. `android.blockedPermissions` in `app.json` removes `RECORD_AUDIO` even if a dependency asks for it.
- A phone hosts as a paired device through `Command::SelectHost`, without `adult::join_as_host`. Voice data, transcripts and verdicts must never reach JavaScript, the state or a log.
- Report every change of visibility with `setVisible`, in order, on the serial queue of the native module. `setVisible(false)` returns once the engines have erased the turn, or after 20 seconds. iOS needs `beginBackgroundTask` until then, or it suspends the app with the turn in memory.
- The `voice` feature of `mayoli-mobile` links the engines. `scripts/worktree.mjs` turns it on with the CMake and bindgen settings of each platform. Workspace commands leave it off, so they need no CMake.
- `Catalog::notices` is empty until Mayoli signs its first recall list. Replace `NOTICES` in `apps/mobile/rust/src/lib.rs` with those bytes. The recall key is still the development key of the bundled game.
- `Platform::load` fails when the vault is locked. Never turn that failure into an empty vault, because the phone would lose its identity.
- Take colors and fonts from `src/theme.ts` and texts from `src/words.ts`. The grays are placeholders. Keep brand colors, drawings and icons out of the repository.
- Use the scripts in `package.json` only. `scripts/worktree.mjs` derives the Metro and robot ports from the worktree path, keeps caches and build products inside the worktree and stops Gradle when a build ends. The debug apps use `expo-dev-client` to reach that Metro port, because React Native fixes port 8081 in its iOS binaries. The script never starts a simulator. Create one per worktree, open it with `device_open` and delete it afterwards. Stop Metro and the simulated robot with `Ctrl+C`, never `taskkill`.
- `ios/` and `android/` in `apps/mobile` are generated. Change `app.json` or `modules/mayoli` instead.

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

### 32-bit check

The K151 is a 32-bit target. Some WebAssembly parser overflows only show there. Without the board, run the same tests on 32-bit Linux after `rustup target add i686-unknown-linux-musl`:

```bash
RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes" cargo test -p mayoli-modules --no-default-features --target i686-unknown-linux-musl
```

### Couture 2

`cargo test -p mayoli-host --test seam2` runs the model-free checks included in the workspace suite. For changes to the host, also run the native suite with the [pinned models](crates/host/README.md) and synthetic French voices. Use the same audio in both VAD modes. Report transcription, missing answers, verdict and effect errors separately.

```bash
sh crates/host/tests/seam2/fixtures.sh
cargo +1.85.0 check --locked -p mayoli-host --features native --all-targets
cargo clippy -p mayoli-host --all-targets --features native -- -D warnings
cargo test -p mayoli-host --features native --test seam2 -- --nocapture --test-threads=1
cargo +1.85.0 check --locked -p mayoli-host --features embedded --all-targets
cargo clippy -p mayoli-host --all-targets --features embedded -- -D warnings
cargo test -p mayoli-host --features embedded --test seam2 -- --nocapture --test-threads=1
```

The `embedded` engines run on phones, in the process of the app.

### Couture 3

`cargo test -p mayoli-setup` runs an adult device against a simulated robot over real sockets: pairing, home network, second device, voice host, separate routes, planned changes, transfers and recalls. `tests/seam3/voice.rs` also plays a whole game that the phone hosts through `VoiceLine`, with simulated engines.

`cargo test -p mayoli-desktop` is part of the workspace suite. It plays without a window, microphone, loudspeaker or model, and replays `support::REFERENCE_QUIZ` against the core to compare every state and action. `tests/seam3/robot.rs` drives the real screens against the simulated robot of `crates/setup/tests/support` and `mayoli_k151::robot::VoiceLine` over loopback TCP with the real encryption. `cargo test -p mayoli-k151` does the same for the robot: `tests/bench/house.rs` is a house with simulated hardware and a simulated clock, `journey.rs` and `protection.rs` play the criteria of #57 in it. The setup and K151 tests share `crates/setup/tests/support/phone.rs` as the adult device. On Linux, install `libasound2-dev` and `pkg-config`. For changes to the desktop app or the host, also play one turn with the real engines, after the Couture 2 fixtures.

```bash
cargo clippy -p mayoli-desktop --all-targets --features native -- -D warnings
cargo build -p mayoli-host --features native --bins
cargo test -p mayoli-desktop --features native --test seam3 native
```

For the mobile app, run these commands from `apps/mobile`. The [mobile guide](apps/mobile/README.md) covers the simulated robot and signed builds.

```bash
pnpm install --frozen-lockfile
pnpm bindings && git diff --exit-code src/native/generated
pnpm types
pnpm lint
pnpm test
pnpm ios
pnpm android --release
```

Only the Android release build runs R8. It needs the keep rules in `modules/mayoli/android/proguard-rules.pro`. After a change to `modules/mayoli`, `apps/mobile/rust` or a screen, also pair the built app with `pnpm robot` on both systems. After a change to the voice, prepare the models in the app and [play a whole game](apps/mobile/README.md#jouer-une-partie-sans-robot), then leave the app during a turn and check that its memory falls. Check the largest text size, reduced motion and the accessibility tree.

### StackChan K151

The host workspace checks run without Xtensa. For firmware changes also format from the repository root and build from the firmware directory so Cargo loads its local target configuration. Follow the [isolated toolchain setup](apps/k151/README.md#compiler-sans-robot) and check the size of `mayoli.bin` with its last commands. The image fills 97% of the slot, so keep the size options of `Cargo.toml` and keep the embedded quiz a `static`. Xtensa has no 64-bit atomics and CI does not build it, so use `AtomicU32` in every crate that the firmware uses.

```bash
cargo fmt --manifest-path apps/k151/firmware/Cargo.toml -- --check
cd apps/k151/firmware
cargo +esp build --release --locked
cargo +esp clippy --release --locked --all-targets -- -D warnings
```

Build offline from the robot. Before any physical write, verify the [official recovery path and the two factory servo zeros](apps/k151/RECOVERY.md) on the reserved device and obtain authorization. Never erase NVS or format assets on failure. Keep dumps and credentials outside the repository. Use synthetic sound only. Report build sizes separately from physical measurements. Run the stationary trial before enabling motors. Keep budgets provisional until measured on hardware.

- **Stacks and flash.** `std` threads take their stack from PSRAM, which the chip cannot read while it writes to flash. A flash or NVS access from such a stack reboots the robot. Send every file access through `Hardware::shelter`, whose stack is in internal RAM, and read NVS only on the main task.
- **Storage.** `storage.c` uses only the flash after the last partition. It formats this region once, when it is blank, and refuses any other content. Never make it repair, format or move data by itself, because it holds the access rights and the recalls.
- **Route.** `TargetLink::accept` checks a claim of the home network: the peer address must be local and equal to the address that the host reads on its own socket. Only loopback is exempt, for the emulators. Keep this check when the link changes.
- **Order.** `beat` is the only loop that reads gestures, clock, sound and motion. Keep `CloseMic`, then `mic_closed`, then the host turn. A microphone that does not close stays `Audio::Stuck` and is closed again at each beat.

Keep the simulated device, pairing and voice grant of the bench in `apps/k151/src/host.rs`. Never persist a simulated grant or derive presence from Wi-Fi scans. Let `mayoli-core` own pause and resume deadlines. Exercise interruptions with `cargo test -p mayoli-k151 --test bench` and the [USB scenarios](apps/k151/README.md#coupures-et-incidents-simulés).

## Rust conventions

- **Explicit state machines:** model every lifecycle mode and turn stage as a Rust `enum` whose variants hold only valid state data, updated via total `match` transitions (`Core::handle(&mut self, Event) -> StepOutput`). Keep clocks, I/O, audio, and network at adapter boundaries; `clippy.toml` forbids ambient `std::env::var`, `SystemTime::now`, and `Instant::now`.
- **Parse, don't validate:** convert untrusted host proposals and configuration once at the seam (`QuizConfig::new`, `validate_proposal`) into typed values before mutating state. Reject invalid effect batches atomically with zero partial mutations; ignore stale or duplicate `ListenId`, `RequestAttempt`, and `ActionId` events.
- **Adapter feedback invariant:** adapters report real `ActionCompleted` or `ActionFailed` for every `ActionId`. The core waits for speech and the pending mic-off indicator to complete before requesting the fixed listening indicator. The microphone opens only after that indicator succeeds.
- **Time and visibility.** Send `TimeAdvanced` with monotonic milliseconds since boot before each input and 30 seconds after entering pause, even during silence. `Ready` covers the local target. Send `HostReady` for each confirmed presence on the chosen authenticated link. Report a missed presence check with `LinkLost` and `PresenceExpired`. Only the game window drives `GameVisibility`. Desktop targets ignore wake gestures until the adapter reports `Visible` with the window visible and screen unlocked. Send this report before `Ready` on desktop. Closing the game clears host presence and preserves route grants. Confirm presence again with `HostReady` before the next game.
- **Access.** A new core has no grants. Adapters authenticate devices, verify one-time codes and mutual host confirmation, and supply local gestures and system reauthentication. Adapters allocate a stable local `DeviceId` per authenticated device and strictly increasing `CodeId` values for pairing and host invitations across the core's lifetime. Never pass a secret or trust an ID from a network payload. The core rejects reused code IDs, zero and `u32::MAX`. It accepts one pending code for two minutes and up to four configuration devices. Bind each voice grant to the selected host, route and `Access::revision()` shown at approval.
- **Voice.** Use `TargetLink::voice_link()` for authenticated host presence and link loss. Bind each capture to its `ListenId` with `Recording::new` after the core accepts `SpeechCaptured`. Forward each subsequent `StepOutput` to `Recording::handle` before queuing work so `StopSending` and `ClearExchange` interrupt sends and erase audio. Close a blocked stream from the adapter. `RequestPauseCommand` accepts only resume and stop. On `AlertAdult`, keep voice disabled until local verification of all corrections (`ProtectionRestored`) and fresh consent.
- **Safety & lints:** root `Cargo.toml` enforces `unsafe_code = "forbid"`, `unused_must_use = "deny"`, `let_underscore_must_use = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `dbg_macro = "deny"`, and `overflow-checks = true` in release. Keep `crates/core` strictly `#![forbid(unsafe_code)]`; confine any future OS/FFI `unsafe` to a dedicated platform crate.
- **Tests** use one integration-test binary per crate. Reuse `crates/core/tests/support` for simulated targets, pairing and grants, and `crates/modules/tests/support` for signed game sessions. Test observable behavior through the public interfaces.
- **Shared dependencies** belong in `[workspace.dependencies]` with `default-features = false` for portable builds. Reuse `ed25519-dalek`, `snow` (Noise KK for voice, IK for control, XXpsk0 with a one-time code), `x25519-dalek`, `sha2` and `zeroize`. Use `opt-level = 3` per crypto crate in development. The optional `native` and `embedded` features use `whisper-rs` for Whisper and Silero and `llama-cpp-2` for Luth, in separate desktop processes or in the process of a phone app. Keep engine bindings out of the core. Use `cpal`/`rubato` for microphone adapters.
