## Agent skills

- Before exploring code, check [domain terms and decisions](docs/agents/domain.md).
- For tickets, specs, and Wayfinder maps, follow the [GitHub Issues conventions](docs/agents/issue-tracker.md).
- When assigning triage roles, use the [GitHub labels](docs/agents/triage-labels.md).

## Rust workspace

Single Rust workspace (`edition = "2024"`, `resolver = "3"`, `rust-toolchain.toml` selects `stable` with `rustfmt`, `clippy`, and `riscv32imac-unknown-none-elf`; CI also checks MSRV `1.85.0`):

- `crates/core` (`mayoli-core`): `#![no_std]`, zero-allocation, zero-dependency shared game core. Owns official game state (`Core`), validates every host `EffectBatch` atomically before applying it once, and emits platform-agnostic `Action`s. Keep hardware drivers, clocks, RNG syscalls, UI crates, and AI models out of `crates/core`.
- `crates/modules` (`mayoli-modules`) verifies and activates signed games with `no_std` and `alloc`. The default `cli` feature also builds the offline author tool `mayoli-module`. Disable default features on embedded targets.
- Future workspace additions follow #48. `crates/host` handles local voice, AI and memory zeroization. `apps/desktop` (Rune) and `apps/k151` (ESP-IDF 6.1) share both Rust libraries. Exclude Xtensa-only crates from the workspace so host checks need no Xtensa toolchain.

## Signed games

- Keep one adult sheet and one signed file per official game under `modules/<id>/`. Only [Les bébés animaux](modules/bebes-animaux/README.md) belongs there in V1. The two direct-import test files stay under `crates/modules/tests/echo/`. Never commit signing seeds.
- The [author guide](crates/modules/README.md) describes contract 1. A `.mayoli` file starts with an Ed25519 signature over all following bytes, then `MAYOLI01`, a 32-byte author key, UTF-8 JSON and one mono 8 kHz unsigned PCM clip per reply in manifest order. Each JSON or PCM block starts with a little-endian u32 length. Git must preserve the exact bytes.
- For #52 use `Package::fingerprint()` (SHA-256 of the whole file) for recalls. Check policy on install and launch, including bundled files. Contract 1 accepts no executable code. Keep Wasm isolated from drivers and the host verdict.
- For #54 use `Slot::handle` and `Package::playback` with `Gesture::Character`. The host receives the signed rules and data plus the current turn. It alone judges words. For dialogues it returns a word index, uncertainty or stop via `Slot::answer`. Keep raw audio and transcripts out of the core.
- When `handle` or `answer` returns `CloseMic`, complete or cancel any pending open for that listen ID and close the microphone. Only then call `Slot::mic_closed(listen_id)` and process the returned actions. Closing the same listen ID again must be safe. A pending close blocks further turns. Use `stop` to abort the turn or retry a failed shutdown, including cleanup of a failed first launch.
- For #55 use one `Slot` per game ID. Inspect with `Package::verify` and `Slot::prepare`. Recheck adult rights, target and exact file at execution. Stage separately, then call `install` or `remove` after consent. Acknowledge each action only after it finishes. Keep the active file and author binding in target storage. Commit the persistent selection only after successful activation. Supply measured limits in bytes. The simulated limits are not K151 measurements.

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
```

The `check-nostd` and `lint-nostd` aliases check both libraries without default features on `riscv32imac-unknown-none-elf`. To print both executable hashes, run `cargo test -p mayoli-modules --test seam1 same_binaries -- --nocapture`.

## Rust conventions

- **Explicit state machines:** model every lifecycle mode and turn stage as a Rust `enum` whose variants hold only valid state data, updated via total `match` transitions (`Core::handle(&mut self, Event) -> StepOutput`). Keep clocks, I/O, audio, and network at adapter boundaries; `clippy.toml` forbids ambient `std::env::var`, `SystemTime::now`, and `Instant::now`.
- **Parse, don't validate:** convert untrusted host proposals and configuration once at the seam (`QuizConfig::new`, `validate_proposal`) into typed values before mutating state. Reject invalid effect batches atomically with zero partial mutations; ignore stale or duplicate `ListenId`, `RequestAttempt`, and `ActionId` events.
- **Adapter feedback invariant:** adapters report real `ActionCompleted` or `ActionFailed` for every `ActionId`. The microphone opens only after speech playback and the fixed listening indicator both complete.
- **Safety & lints:** root `Cargo.toml` enforces `unsafe_code = "forbid"`, `unused_must_use = "deny"`, `let_underscore_must_use = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `dbg_macro = "deny"`, and `overflow-checks = true` in release. Keep `crates/core` strictly `#![forbid(unsafe_code)]`; confine any future OS/FFI `unsafe` to a dedicated platform crate.
- **Tests:** keep one integration-test binary per crate (`crates/core/tests/seam1/main.rs` with submodules) and test observable behavior through the public seam (`Core::new`, `Core::handle`, `Core::snapshot`) with deterministic inputs and simulated adapters/hosts.
- **Shared dependencies** belong in `[workspace.dependencies]` with `default-features = false` wherever portable targets build them. Reuse `ed25519-dalek`, `sha2` and `zeroize`. Prefer `x25519-dalek`, `chacha20poly1305` and `subtle` for future crypto needs. Set `opt-level = 3` in package-specific dev profiles for crypto crates. Prefer `anomalyco/transcribe.cpp` + `cpal`/`rubato` for local audio/STT and `anomalyco/rune` pinned to one matching `rev` across dependencies and `[patch.crates-io]` with the `accessibility` feature enabled.
