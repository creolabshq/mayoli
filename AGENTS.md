## Agent skills

- Before exploring code, check [domain terms and decisions](docs/agents/domain.md).
- For tickets, specs, and Wayfinder maps, follow the [GitHub Issues conventions](docs/agents/issue-tracker.md).
- When assigning triage roles, use the [GitHub labels](docs/agents/triage-labels.md).

## Rust workspace

The host workspace uses edition 2024 and resolver 3. `rust-toolchain.toml` selects `stable` with `rustfmt`, `clippy`, and `riscv32imac-unknown-none-elf`. CI also checks the core on Rust 1.85.0.

- `crates/core` (`mayoli-core`): `#![no_std]`, zero-allocation, zero-dependency shared game core. Owns official game state (`Core`), validates every host `EffectBatch` atomically before applying it once, and emits platform-agnostic `Action`s. Keep hardware drivers, clocks, RNG syscalls, UI crates, and AI models out of `crates/core`.
- `apps/k151` (`mayoli-k151`) exercises the shared core with a simulated host. Keep its board interface, fixed signs, calibration checks, measurements and tests portable. Keep Xtensa-only crates in `[workspace] exclude`. `apps/k151/firmware` has its own Cargo workspace, configuration and lockfiles. It owns the ESP-IDF FFI and the drivers in `board/`.
- Future additions follow `#48` with `crates/host` (local French voice transcription + local AI + memory zeroization), `apps/desktop` (Rune desktop app & robotless mini-app sharing `mayoli-core`), and `modules/` (signed game folders).

## Verification commands

Run all checks after your last edit (in parallel worktrees, Cargo isolates `target/` per worktree by default; set `CARGO_TARGET_DIR` only if overriding):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p mayoli-core --no-default-features --target riscv32imac-unknown-none-elf
cargo clippy -p mayoli-core --no-default-features --target riscv32imac-unknown-none-elf -- -D warnings
cargo test --workspace
```

Aliases in `.cargo/config.toml`: `cargo lint`, `cargo check-nostd`, `cargo lint-nostd`.

## StackChan K151

The five checks above run without Xtensa. For firmware changes also format from the repository root and build from the firmware directory so Cargo loads its local target configuration. Follow the [isolated toolchain setup](apps/k151/README.md).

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
- **Voice.** Bind incoming proposals to their authenticated source and outgoing capture and requests to their exact destination. `RequestPauseCommand` accepts only resume and stop. Immediately cancel queued sends on `StopSending` and erase interrupted exchanges on `ClearExchange`. On `AlertAdult`, keep voice disabled until local verification of all corrections (`ProtectionRestored`) and fresh consent.
- **Safety & lints:** root `Cargo.toml` enforces `unsafe_code = "forbid"`, `unused_must_use = "deny"`, `let_underscore_must_use = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `dbg_macro = "deny"`, and `overflow-checks = true` in release. Keep `crates/core` strictly `#![forbid(unsafe_code)]`; confine any future OS/FFI `unsafe` to a dedicated platform crate.
- **Tests:** keep one integration-test binary per crate (`crates/core/tests/seam1/main.rs` with submodules) and test observable behavior through the public seam (`Core::new`, `Core::handle`, `Core::snapshot`) with deterministic inputs and simulated adapters/hosts.
- **Shared dependencies (upcoming crates `#51`–`#55`):** pin shared crates once in `[workspace.dependencies]` with `default-features = false` wherever `no_std`/portable targets build them. Prefer proven crates aligned with the Rune ecosystem: `ed25519-dalek`, `x25519-dalek`, `chacha20poly1305`, `sha2`, `subtle`, `zeroize` (set `opt-level = 3` in package-specific tables such as `[profile.dev.package.ed25519-dalek]` for each crypto crate), `anomalyco/transcribe.cpp` + `cpal`/`rubato` for local audio/STT, and `anomalyco/rune` pinned to a single matching `rev` across dependencies and `[patch.crates-io]` with the `accessibility` feature enabled.
