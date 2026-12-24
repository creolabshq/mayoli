# Which Rust foundation should drive StackChan?

Research for [issue #2](https://github.com/creolabshq/mayoli/issues/2). Sources read on 2026-12-24. Nothing was tested on hardware.

Sentences with a link report what the source states. **Conclusion** marks my own judgement. **Unknown** marks what no primary source answers.

## Recommendation

Use ESP-IDF v6.1.1 through `esp-idf-svc` and `esp-idf-hal` for V1. Keep the firmware core in its own `no_std + alloc` crate, so that only the StackChan adapter depends on this choice.

1. **The hard parts already run on this robot with ESP-IDF.** The C++ firmware [my-botstack][bot] combines two-way audio, Opus, TLS, the screen, the base and updates with a way back.
2. **ESP-IDF works from Rust on this chip.** inkDash runs [the recommended versions][ink-idf] on [another ESP32-S3 device][ink], with a screen and [updates over Wi-Fi][ink-ota]. EchoKit, a voice device, combines [`esp-idf-svc`][echo-svc], [two-way audio][echo-duplex] and [Opus][echo-opus]. mfsk-core uses [the same crate][mfsk-svc] on a CoreS3, [StackChan's main controller][sc-cores3].
3. **It has parts that `esp-hal` lacks:** encrypted storage for credentials, WPA3, signature checks for updates, and a rollback bootloader from the normal build.
4. **Its weak point has a way out.** The Rust wrappers are community work without hardware tests. Below them is C code that Espressif supports, and Rust can call it directly.

**The best argument against this choice:** I found four Rust firmwares for StackChan, and all four use `esp-hal`. None of them uses TLS. I found none on ESP-IDF, so Mayoli would be the first. My confidence is therefore medium. If the ESP-IDF crates fail on the bench, change to `esp-hal`.

`esp-hal` is cleaner for later: Espressif pays its developers, and contributors install less. Review the choice when `esp-radio` 1.0, stable I2S and WPA3 are released, if the robot still does not need ESP-SR.

These choices make V1 simpler (**conclusion**):

- **Stop playback, then record.** The microphone is off outside a press ([map](https://github.com/creolabshq/mayoli/issues/1)), so a press can stop the reply first. V1 then needs no echo cancellation.
- **Start without Opus.** Uncompressed speech needs 256 kbit/s (16 kHz, 16 bits). stackchan-kai [sends it this way][kai-pcm].
- **Reduce noise on the family computer**, if speech recognition needs it.
- **Use Bluetooth LE only during setup**, to keep memory free.
- **Flash a rollback bootloader the first time**, over USB.

## Firmware that already drives StackChan

| Firmware | Foundation | Covers | Leaves out |
|---|---|---|---|
| M5Stack (C++) | [ESP-IDF 6.1][sc-idf] | The whole robot | |
| [my-botstack][bot] (C++) | [ESP-IDF 5.5.4][bot-idf] | Two-way audio, echo cancellation, Opus, TLS, screen, base, signed updates | [Wi-Fi setup][bot-wifi] |
| [stackchan-kai][kai] (Rust) | [`esp-hal` 1.0][kai-hal] | Screen, touch, base, audio, Bluetooth LE setup, signed updates | [TLS][kai-tls], Opus |
| [stackchan-rs][rs] (Rust) | [`esp-hal` 1.1][rs-hal] | Screen, touch, base, playback, Wi-Fi setup | TLS, recording, updates |
| [stackchan-api][api-hal] (Rust) | `esp-hal` 1.2 | Screen, base, audio | [TLS][api-tls], [updates][api-ota] |
| [my-stackchan][mys] (Rust) | `esp-hal` 1.1 | Screen, fed over USB | Wi-Fi, audio |

**Conclusion:** the community projects are small, with one main author each. Check their figures on the bench.

## Comparison

| Need | `esp-hal` | ESP-IDF from Rust |
|---|---|---|
| Audio in and out | Works, API unstable, faults on this robot | Works |
| Screen, touch, base | Works | Works |
| Wi-Fi, TLS, Bluetooth LE | Release candidate, no WPA3 | Complete |
| Opus | Rust crate | Same crate, or C libraries |
| Echo and noise | [Third-party wrapper][ember] for ESP-SR, version 0.1.0 | [Official ESP-SR component][sr-idf] |
| Memory | Tight | Tight, more settings to tune |
| Credentials | No encrypted store found | Built in |
| Update with a way back | Bootloader needs a separate ESP-IDF build | One build option |
| Signed updates without Secure Boot | Own code needed | Built in, signing is a separate step |

## Evidence

### Audio in and out

- ESP-IDF supports [full duplex][idf-duplex] on one I2S port. The Rust wrapper offers it as [`new_std_bidir`][bidir-std] and [`new_tdm_bidir`][bidir-tdm]. On StackChan, [M5Stack][sc-duplex] and [my-botstack][bot-audio] use it from C++.
- `esp-hal` supports it on the S3 through [`with_signal_loopback(true)`][hal-duplex]. stackchan-api [uses this on StackChan][api-audio].
- The `esp-hal` I2S API is [unstable][hal-table] and [changed in 1.2.0][hal-i2s-break]. On the S3, recording could [stop without an error][hal-hang]. Version 1.3.0 is the first with [the fix][hal-hang-fix] (I compared the released code).
- Rust projects report recording faults on this robot. The author of stackchan-kai sees [an error about every 2 seconds][kai-late] on their unit. `esp-hal` 1.2.0 [removed this type of error][hal-late]. With 1.2, stackchan-api [repairs the first sample of most 20 ms frames][api-audio].

### Screen, touch panel and base

- The base uses serial servos on [a UART at 1 Mbaud][sc-servo]. The screen uses [SPI][sc-screen] and the touch panel uses [I2C][sc-touch].
- In `esp-hal`, [these three drivers are stable][hal-table], but [SPI with DMA is not][hal-spidma].
- **Conclusion:** this need does not decide. Both options implement the blocking `embedded-hal` traits ([`esp-hal`][hal-traits], [`esp-idf-hal`][idfhal-traits]), so drivers can serve both.

### Wi-Fi, secure connection and Bluetooth LE

- ESP-IDF supports [WPA3-Personal][idf-wpa3]. `esp-radio` [does not][hal-wpa3]. A maintainer says that most networks [also accept WPA2][hal-wpa2].
- With Bluetooth LE on, ESP-IDF rates Wi-Fi as [stable for a connected station, but unstable for an access point with clients][idf-coex]. **Conclusion:** do not combine these two during setup.
- `esp-radio` supports [Wi-Fi, Bluetooth LE and both together][hal-radio] on the S3. stackchan-kai [never runs both][kai-coex], because Wi-Fi then lacks internal memory and does not start.
- One TLS connection takes [about 42 KB of heap in ESP-IDF, or 22 KB with dynamic buffers][idf-tls]. For `esp-hal`, `mbedtls-rs` takes [about 32 KB for its buffers][mbed-tls] by default.

### Opus

- [`opus-rs`][opus-rs] 0.1.42 encodes and decodes in pure Rust. Its authors check it on WebAssembly. Without `std`, its state takes about 250 KB for encoding and 175 KB for decoding.
- Espressif's closed codec library has [figures for an S3 at 48 kHz stereo][adf-opus]: 24.9% CPU and 29 KB to encode, 5.9% CPU and 27 KB to decode.
- **Unknown:** the speed of `opus-rs` on an S3.
- **Conclusion:** if V1 needs Opus, try `opus-rs` first, because the simulators can use the same code. With ESP-IDF, the C libraries are a fallback.

### Echo and noise

- **Conclusion:** in practice, both jobs need Espressif's closed [ESP-SR libraries][sr-lib] when they run on the robot. V1 can avoid both jobs.
- I found S3 figures for no open library. The Rust echo cancellers [`aec3`][aec3] and [`sonora-aec3`][sonora] do not support `no_std`.
- With one microphone and octal PSRAM, ESP-SR's echo canceller takes [12 KB of internal RAM, 106 KB of PSRAM and 20% of one core][sr-aec]. StackChan's firmware [does not select octal mode][sc-psram], so it runs in the default [quad mode][idf-quad]. **Conclusion:** expect higher figures on this robot.
- On StackChan, my-botstack measured [20 to 37 dB less echo][bot-echo] with ESP-SR, and a person can interrupt it by voice. The echo work [fills one core][bot-afe]. During a conversation, the other core is only [1 to 5% idle][bot-cpu].
- The ESP-SR licence covers [Espressif products only][sr-licence], a point for [issue #8](https://github.com/creolabshq/mayoli/issues/8).

### Memory

- **Conclusion:** V1 fits with ESP-IDF, if the large buffers are in PSRAM. **Unknown:** how much memory stays free with `esp-hal`, Wi-Fi and TLS.
- On StackChan, my-botstack keeps [about 80 KB of internal RAM free][bot-ram] at rest, with Wi-Fi, TLS, echo cancellation and the face. From Rust, inkDash measured [a low of about 40 KB][ink-ram] with Wi-Fi and its screen.
- TLS fails when internal RAM runs out: at [6 KB in M5Stack's test][sc-ram], and at [603 bytes in my-botstack][bot-ram].
- A full screen image takes 150 KB (320 × 240 pixels, 2 bytes each). The vendor draws [20 rows at a time][sc-rows].
- In `esp-radio`, [Wi-Fi buffers need internal RAM, and Bluetooth LE panics][hal-ram] when an allocation fails.
- **A trap in both options:** on the S3, atomic operations in PSRAM [are not atomic][atomics]. Rust's `Arc`, locks and channels depend on them. `portable-atomic` has [a fix, not yet released][atomics-fix]. A contributor [doubts that `std` on ESP-IDF can get one][atomics-std].
- **Conclusion:** choose the ESP-IDF mode where [`malloc()` stays in internal RAM][idf-caps], and put only plain buffers in PSRAM.

### Credentials and keys

- ESP-IDF can encrypt its key-value store [without flash encryption][idf-nvs]. It keeps the key in the chip's eFuses. The Rust wrapper [opens the default store with the same call][svc-nvs].
- An eFuse bit [cannot be reset][idf-efuse], so this step is permanent.
- With `esp-hal`, [`esp-nvs`][esp-nvs] reads and writes the same format, but I found no encryption in its source. `esp-hal` 1.3.0 added [flash encryption][hal-flash], which is unstable.

### Update with a way back

- Both options use the ESP-IDF bootloader. With rollback enabled, it [returns to the old version][idf-rollback] if the new one resets before it confirms itself. The option is [off by default][idf-rollback-off]. An update [cannot replace the bootloader][idf-boot-ota].
- M5Stack's firmware [enables rollback][sc-rollback], and my-botstack relies on [the bootloader already on the robot][bot-boot].
- With ESP-IDF, this is one line in `sdkconfig.defaults`. `cargo espflash` [flashes the project's own bootloader][flash-boot], but plain `espflash` [needs `--bootloader`][svc-ota].
- With `esp-hal`, someone must [install ESP-IDF and build that bootloader][book-boot], as its [documentation][hal-ota] says. stackchan-kai does the rollback in its own code, which [misses a hang][kai-rollback].
- An update must write to flash while Wi-Fi runs. With `esp-hal` 1.1, such a write [crashed stackchan-rs][rs-flash].
- The vendor fits [two app slots of 5 MB and 4 MB of assets][sc-parts] in the 16 MB of flash.

### Signed updates without hardware Secure Boot

- **ESP-IDF has this check.** The [public key in the running app][idf-signed] verifies the new app, so the first app must be signed too. The check runs inside [the update calls][idf-signed-calls] that [`esp-idf-svc` uses][svc-ota-end].
- my-botstack [uses it on StackChan][bot-signed] from C++. evo-esp32 [uses it from Rust][evo-signed] on an ESP32-C5. In Rust, signing is a separate step with Espressif's `espsecure`: the ESP-IDF build does not produce the Rust app, and `espflash` [cannot sign it][flash-sign].
- **`esp-hal` does not have this check.** I found none in [its update code][hal-boot], and the third-party `esp-hal-ota` [checks only a CRC32][hal-ota-crc]. The firmware must add its own: stackchan-kai [verifies an Ed25519 signature][kai-signed].
- ESP-IDF's check [does not stop someone who can write to the flash][idf-signed]. So an owner can [install any firmware over USB][evo-signed].

### Versions, stability and maintainers

| | `esp-hal` | ESP-IDF from Rust |
|---|---|---|
| Versions | `esp-hal` [1.3.0][v-hal], `esp-radio` [1.0.0-rc.0][v-radio] (stable: [0.18.0][v-radio-stable]), `esp-rtos` [0.5.0][v-rtos] | ESP-IDF [v6.1.1][v-idf], `esp-idf-svc` [0.54.2][v-svc], `esp-idf-hal` [0.48.0][v-idfhal], `esp-idf-sys` [0.39.0][v-sys] |
| Promise | [The stable part stays consistent. The `unstable` part may break][hal-unstable]. Not stable: [I2S, Wi-Fi, Bluetooth, flash and PSRAM][hal-table] | ESP-IDF: [30 months of fixes per release][idf-support]. Wrappers: all below 1.0, no promise found |
| Tests | On real chips, [including S3 radio tests][hal-hil] | [Compiled for the S3 with v6.1 and v5.5.5][svc-ci], [no hardware tests][community] |
| Open problems on the S3 | Bluetooth LE [sometimes fails to reconnect][hal-ble]. ESP-SR [needs its own core][hal-voice], because `esp-rtos` [does not save vector registers][hal-vector] | Bluetooth LE [loses packets until a reset][idf-ble], after internal memory ran out |
| Maintainers | [Paid by Espressif][community] | [Community][community]. One contributor has 1,840 commits, the next has 64 ([list][contributors]) |

The wrappers default to [ESP-IDF v5.5.5][sys-default]. ESP-IDF recommends a release for new projects only in its [first 12 months][idf-support]. [v5.5][idf-55] is from July 2025 and [v6.1][idf-61] is from August 2026. **Conclusion:** start with v6.1.1, as inkDash does, and keep v5.5.5 as the fallback.

### Portable core

- On `wasm32-unknown-unknown`, the standard library compiles, but [files return errors and starting a thread panics][rust-wasm]. The core must avoid both.
- The Embassy async executor also runs on [desktop and WebAssembly][embassy]. `esp-idf-svc` supports [its timers][svc-embassy].
- stackchan-kai runs one core on the robot and in [a desktop simulator][kai-sim]. About 31,000 lines are in crates without an ESP dependency, and 15,000 in the firmware crate (my count, tests included).
- **Conclusion:** both options allow the same portable part: conversation states, server protocol, face drawing, audio buffers and Opus. `esp-hal` enforces `no_std`. With ESP-IDF, a CI build of the core for WebAssembly must enforce it.

### Toolchain for contributors

| | `esp-hal` | ESP-IDF from Rust |
|---|---|---|
| Rust for the S3 | [Espressif's fork][book-xtensa], through `espup` | [The same][tmpl-espup] |
| Also needed | `espflash`, and ESP-IDF only to build the rollback bootloader | [Git, Python 3, CMake, Ninja][tmpl-os], [`ldproxy` and `espflash`][tmpl-tools]. The build fetches ESP-IDF |

**Conclusion:** contributors who only change the core need neither column. Stock Rust and a simulator are enough.

### ESP32-S31

The ESP-IDF crates need [v6.1 or later][sys-s31] for this chip. The ticket said 6.1.1. **Conclusion:** the two options are not equal for V1, so the S31 does not decide.

## Open questions

Only a real StackChan can answer these. They fit [issue #13](https://github.com/creolabshq/mayoli/issues/13).

1. Do the ESP-IDF crates drive StackChan's audio with v6.1.1? inkDash shows only a screen, Wi-Fi and updates.
2. How much internal RAM stays free from Rust with Wi-Fi, TLS, audio and the screen active?
3. Does encrypted storage work through the wrapper? Test this last, because the eFuse key is permanent.
4. Does `opus-rs` run in real time with its state in PSRAM? This matters only if V1 uses Opus.
5. Does `esp-hal` 1.3.0 record without faults? This matters only if the answer to question 1 is no.

[sc-cores3]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/README.md?plain=1#L13
[sc-duplex]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/patches/xiaozhi-esp32.patch#L821-L849
[sc-idf]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/README.md?plain=1#L10-L12
[sc-parts]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/partitions.csv#L6-L8
[sc-psram]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/sdkconfig.defaults#L29-L33
[sc-ram]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/tests/ai-audio-device-observations.md?plain=1#L61-L76
[sc-rollback]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/sdkconfig.defaults#L5
[sc-rows]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan_display.cc#L134
[sc-screen]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L567-L593
[sc-servo]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L335
[sc-touch]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L251-L265
[bot]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/README.md?plain=1#L17-L41
[bot-afe]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/docs/firmware.md?plain=1#L337-L338
[bot-audio]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/docs/audio.md?plain=1#L9-L16
[bot-boot]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/firmware/sdkconfig.defaults#L11-L13
[bot-cpu]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/docs/firmware.md?plain=1#L218-L220
[bot-echo]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/docs/audio.md?plain=1#L32-L40
[bot-idf]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/README.md?plain=1#L61
[bot-ram]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/docs/firmware.md?plain=1#L323-L327
[bot-signed]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/firmware/sdkconfig.defaults#L15-L23
[bot-wifi]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/README.md?plain=1#L79-L80
[kai]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/README.md?plain=1#L59-L124
[kai-coex]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/src/main.rs#L1596-L1601
[kai-hal]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/Cargo.toml#L89
[kai-late]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/AGENTS.md?plain=1#L118-L124
[kai-pcm]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/docs/sidecar.md?plain=1#L69-L78
[kai-rollback]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/src/ota.rs#L44-L56
[kai-signed]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-net/src/ota.rs#L1-L41
[kai-sim]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/docs/architecture.md?plain=1#L154-L162
[kai-tls]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/README.md?plain=1#L139
[rs]: https://github.com/ciniml/stackchan-rs/blob/fd5c590df68ce2d28a93aa68dd1a4fcd9313d513/README.md?plain=1#L10-L30
[rs-flash]: https://github.com/ciniml/stackchan-rs/blob/fd5c590df68ce2d28a93aa68dd1a4fcd9313d513/RECORD.md?plain=1#L67
[rs-hal]: https://github.com/ciniml/stackchan-rs/blob/fd5c590df68ce2d28a93aa68dd1a4fcd9313d513/boards/m5stack/Cargo.toml#L48
[api-audio]: https://github.com/codehz/stackchan-api/blob/be920a29a9dc7a6362dc335e14e891eac30307b5/firmware/stackchan/src/audio/mod.rs#L3-L10
[api-hal]: https://github.com/codehz/stackchan-api/blob/be920a29a9dc7a6362dc335e14e891eac30307b5/firmware/stackchan/Cargo.toml#L12
[api-ota]: https://github.com/codehz/stackchan-api/blob/be920a29a9dc7a6362dc335e14e891eac30307b5/docs/DESIGN.md?plain=1#L38
[api-tls]: https://github.com/codehz/stackchan-api/blob/be920a29a9dc7a6362dc335e14e891eac30307b5/AGENTS.md?plain=1#L29
[mys]: https://github.com/sabas0ba/my-stackchan/blob/f46ea910f361faf9f494f38faa7d1d2073633141/README.md?plain=1#L3-L11
[mfsk-svc]: https://github.com/jl1nie/mfsk-core/blob/7a8cb023e7e13c7cda66d7886f213b2eddbadbea/embedded-poc/m5stack-cores3-app/Cargo.toml#L320
[echo-duplex]: https://github.com/second-state/echokit_box/blob/4484efca885c2ffd01ffb1acdbb5817421583bd8/src/audio.rs#L629
[echo-opus]: https://github.com/second-state/echokit_box/blob/4484efca885c2ffd01ffb1acdbb5817421583bd8/Cargo.toml#L94-L107
[echo-svc]: https://github.com/second-state/echokit_box/blob/4484efca885c2ffd01ffb1acdbb5817421583bd8/Cargo.toml#L47
[idf-55]: https://github.com/espressif/esp-idf/releases/tag/v5.5
[idf-61]: https://github.com/espressif/esp-idf/releases/tag/v6.1
[idf-ble]: https://github.com/espressif/esp-idf/issues/19461
[idf-boot-ota]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-guides/bootloader.rst?plain=1#L22
[idf-caps]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-guides/external-ram.rst?plain=1#L90-L96
[idf-coex]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-guides/coexist.rst?plain=1#L19-L34
[idf-duplex]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-reference/peripherals/i2s.rst?plain=1#L990
[idf-efuse]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-reference/system/efuse.rst?plain=1#L28
[idf-nvs]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-reference/storage/nvs_encryption.rst?plain=1#L113-L129
[idf-quad]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/components/esp_psram/esp32s3/Kconfig.spiram#L12-L14
[idf-rollback]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-reference/system/ota.rst?plain=1#L41-L49
[idf-rollback-off]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/components/bootloader/Kconfig.app_rollback#L3-L13
[idf-signed]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/security/secure-boot-v2.rst?plain=1#L900-L909
[idf-signed-calls]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/components/bootloader/Kconfig.projbuild#L629-L641
[idf-support]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/SUPPORT_POLICY.md?plain=1#L8-L25
[idf-tls]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-reference/protocols/mbedtls.rst?plain=1#L380-L403
[idf-wpa3]: https://github.com/espressif/esp-idf/blob/051e4c4eb20346e043cdd47bc388fde75ff8af63/docs/en/api-guides/wifi-security.rst?plain=1#L114-L144
[bidir-std]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-hal/src/i2s/std.rs#L813
[bidir-tdm]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-hal/src/i2s/tdm.rs#L1073
[idfhal-traits]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-hal/README.md?plain=1#L11
[svc-ci]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/.github/workflows/ci.yml#L68-L78
[svc-embassy]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-svc/Cargo.toml#L24
[svc-nvs]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-svc/src/nvs.rs#L89
[svc-ota]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-svc/src/ota.rs#L35-L58
[svc-ota-end]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-svc/src/ota.rs#L391-L395
[sys-default]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-sys/BUILD-OPTIONS.md?plain=1#L238-L248
[sys-s31]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-sys/CHANGELOG.md?plain=1#L27
[community]: https://github.com/esp-rs/esp-idf/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/README.md?plain=1#L25-L33
[contributors]: https://github.com/esp-rs/esp-idf/graphs/contributors
[hal-ble]: https://github.com/esp-rs/esp-hal/issues/5877
[hal-boot]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-bootloader-esp-idf/src/ota_updater.rs
[hal-duplex]: https://github.com/esp-rs/esp-hal/issues/2939#issuecomment-4305136552
[hal-flash]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/CHANGELOG.md?plain=1#L102
[hal-hang]: https://github.com/esp-rs/esp-hal/issues/6324
[hal-hang-fix]: https://github.com/esp-rs/esp-hal/pull/6353
[hal-hil]: https://github.com/esp-rs/esp-hal/issues/6788
[hal-i2s-break]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/CHANGELOG.md?plain=1#L570-L572
[hal-late]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/CHANGELOG.md?plain=1#L659
[hal-ota]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-bootloader-esp-idf/src/ota.rs#L23-L30
[hal-ota-crc]: https://docs.rs/crate/esp-hal-ota/0.7.2/source/README.md
[hal-radio]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-radio/README.md?plain=1#L11-L27
[hal-ram]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-radio/src/lib.rs#L150-L176
[hal-spidma]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/src/spi/master/dma.rs#L73-L74
[hal-table]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/README.md?plain=1#L81-L205
[hal-traits]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/README.md?plain=1#L11
[hal-unstable]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/README.md?plain=1#L214-L216
[hal-vector]: https://github.com/esp-rs/esp-hal/issues/7146
[hal-voice]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/examples/voice_assistant/src/speech.rs#L1-L6
[hal-wpa2]: https://github.com/esp-rs/esp-hal/issues/1600#issuecomment-4124540832
[hal-wpa3]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-radio/src/wifi/mod.rs#L10-L11
[atomics]: https://github.com/esp-rs/esp-hal/issues/2027#issuecomment-2343233054
[atomics-fix]: https://github.com/taiki-e/portable-atomic/blob/45ba8a5f33110a5a3b52d9a26f63e4a34e155e68/CHANGELOG.md?plain=1#L11-L17
[atomics-std]: https://github.com/esp-rs/esp-hal/issues/2027#issuecomment-5844296495
[esp-nvs]: https://docs.rs/crate/esp-nvs/0.6.3/source/
[mbed-tls]: https://github.com/esp-rs/mbedtls-rs/blob/81f3f64c9053825018b3452f12aedbd987be3eb2/mbedtls-rs-sys/README.md?plain=1#L43
[flash-boot]: https://github.com/esp-rs/espflash/blob/542b54c248cc1c9d96b3accb7503fa53eb033c00/cargo-espflash/README.md?plain=1#L112
[flash-sign]: https://github.com/esp-rs/espflash/issues/191
[book-boot]: https://github.com/esp-rs/book/blob/d3e6ce5bd17d52fe742c24a1f878041d18d22880/src/application-development/bootloader.md?plain=1#L40-L52
[book-xtensa]: https://github.com/esp-rs/book/blob/d3e6ce5bd17d52fe742c24a1f878041d18d22880/src/getting-started/toolchain.md?plain=1#L63
[tmpl-espup]: https://github.com/esp-rs/esp-idf-template/blob/59d22a319a307130fa9a034360b4adea1fa80024/README.md?plain=1#L210-L213
[tmpl-os]: https://github.com/esp-rs/esp-idf-template/blob/59d22a319a307130fa9a034360b4adea1fa80024/README.md?plain=1#L171-L181
[tmpl-tools]: https://github.com/esp-rs/esp-idf-template/blob/59d22a319a307130fa9a034360b4adea1fa80024/README.md?plain=1#L187-L195
[sr-aec]: https://github.com/espressif/esp-sr/blob/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/docs/en/acoustic_echo_cancellation/README.rst?plain=1#L569-L657
[sr-idf]: https://github.com/espressif/esp-sr/blob/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/idf_component.yml#L5
[sr-lib]: https://github.com/espressif/esp-sr/tree/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/lib/esp32s3
[sr-licence]: https://github.com/espressif/esp-sr/blob/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/LICENSE#L5
[ember]: https://docs.rs/crate/ember_esp_sr/0.1.0/source/README.md
[aec3]: https://docs.rs/crate/aec3/0.5.0/source/src/lib.rs
[sonora]: https://docs.rs/crate/sonora-aec3/0.3.0/source/src/lib.rs
[adf-opus]: https://github.com/espressif/esp-adf-libs/blob/a5c20cf1a98c9a4c2cc2f8791a81b2dcb0578117/esp_audio_codec/README.md?plain=1#L280-L320
[opus-rs]: https://docs.rs/crate/opus-rs/0.1.42/source/README.md
[embassy]: https://docs.rs/crate/embassy-executor/0.10.0/features
[rust-wasm]: https://github.com/rust-lang/rust/blob/50a4f6a3287151e1c7a46f95eb1df9a56e7bc4fe/src/doc/rustc/src/platform-support/wasm32-unknown-unknown.md?plain=1#L13-L16
[evo-signed]: https://github.com/foonerd/evo-esp32/blob/33441382eeb4fdb076f6c67ce45d0541bc410e00/firmware/waveshare-esp32-c5-touch-lcd-28/sdkconfig.defaults#L34-L46
[ink]: https://github.com/danstiner/inkdash/blob/abc5776fcc3e84c12b028ec0bbd9e6cd8e70dd32/README.md?plain=1#L7-L8
[ink-idf]: https://github.com/danstiner/inkdash/blob/abc5776fcc3e84c12b028ec0bbd9e6cd8e70dd32/firmware/Cargo.toml#L71-L72
[ink-ota]: https://github.com/danstiner/inkdash/blob/abc5776fcc3e84c12b028ec0bbd9e6cd8e70dd32/README.md?plain=1#L66-L68
[ink-ram]: https://github.com/danstiner/inkdash/blob/abc5776fcc3e84c12b028ec0bbd9e6cd8e70dd32/firmware/sdkconfig.defaults#L47-L54
[v-hal]: https://docs.rs/crate/esp-hal/1.3.0
[v-idf]: https://github.com/espressif/esp-idf/releases/tag/v6.1.1
[v-idfhal]: https://docs.rs/crate/esp-idf-hal/0.48.0
[v-radio]: https://docs.rs/crate/esp-radio/1.0.0-rc.0
[v-radio-stable]: https://docs.rs/crate/esp-radio/0.18.0
[v-rtos]: https://docs.rs/crate/esp-rtos/0.5.0
[v-svc]: https://docs.rs/crate/esp-idf-svc/0.54.2
[v-sys]: https://docs.rs/crate/esp-idf-sys/0.39.0
