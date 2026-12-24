# Simulator targets: desktop window and browser

Research for [Can the simulator run the firmware code with a microphone on desktop and in the browser?][t6]. I read the sources on 24 December 2026.

A sentence with a link reports its source. **Conclusion** marks my reasoning. **Check** marks something that I measured in headless Chrome 159 with a fake microphone.

## Recommendation

**Conclusion.** Yes. The simulator can run the same firmware code with a real microphone, on the desktop and in the browser. The shared part is a portable core. The robot's binary does not run in the simulator.

1. **Keep input and output outside the core.** Events go in: press, microphone samples, server message, time. Actions come out: start or stop the microphone, play samples, send a message, draw the screen, set the lights, move the head. Each target adds a thin adapter.
2. **Use Rune for the desktop window and a plain web page for the browser.** Both use the same core.
3. **Give the core one audio format.** Use mono 16-bit samples, one fixed rate and one fixed frame length. Do not write one Rust interface for all microphones.
4. **Promise the web version only on the computer that runs the desktop app.** Serve it at `http://localhost`. This needs no certificate, account or service. Use a fixed port, so that the browser can remember the microphone permission.
5. **Use no chip emulator in V1.** Test the core natively, test the page in Chrome with a recorded voice, and test the hardware on a robot.

**For [the repository layout][t20].** Build the core for the three targets on each pull request. Keep the web page as a small app of its own, without Rune. The desktop app includes the built page.

**An option that removes work.** The desktop app could open the web page in the default browser. The simulator then needs one adapter, not two. This changes the scope of [the conversation prototype][t16], which asks for a desktop window, so the owner must decide.

## Evidence

### 1. The core in WebAssembly

- The Rust target `wasm32-unknown-unknown` has [full support for `core` and `alloc`][rustc]. File access returns errors, a new thread panics, and there is no C toolchain.
- Embassy, an async runtime for microcontrollers, also builds [its executor][embassy-exec] and [its timers][embassy-time] for the desktop and the browser.
- **Conclusion.** A `no_std` core that needs only `alloc` can compile for the three targets. States, messages and audio stay the same, because the code is the same. Three rules protect this: take the time as an input, start no thread, and link no C library.
- **Audio format.** Browsers must support audio contexts [from 3,000 Hz to 768,000 Hz][rates]. **Check:** Chrome delivered the microphone at 16,000 Hz in blocks of 128 samples, with the correct pitch. Firefox accepts a context rate that differs from the microphone rate [since version 148][ff148].
- **Opus.** If the protocol uses Opus, avoid the C library. [rusty-opus][rusty] encodes, decodes and supports the browser target. I found no `no_std` mode in it, so its fit for the robot is not proven.

This research did not compile the core. The prototype must prove this part.

### 2. Rune on the web today

I read Rune at commit `fe9b5cf` of 23 December 2026. Rune calls its web target [experimental][rune-web].

| | Chrome, Edge | Firefox | Safari |
|---|---|---|---|
| Oldest version, `jspi` off | 96 | 79 | 15 |
| Oldest version, `jspi` on | 137 | 153 | 27 |
| WebGPU by default | Windows (x86/x64), macOS, ChromeOS, most Android 12+, some Linux | Windows, Apple Silicon Macs | Version 26 and later |
| Rune's own browser test | Default | None found | Optional, with WebKit |

Sources: [Rune's baseline][rune-baseline], [WebAssembly features][wasm-features], [WebGPU status][gpu-status], [Firefox setting][ff-webgpu], [Rune's test script][rune-smoke].

- **Fallback.** Without WebGPU, a full-window page draws on the CPU. A page that gives Rune its own canvas [has no CPU fallback][rune-cpu]. **Check:** without WebGPU, [Rune's component gallery][gallery] drew correctly on the CPU.
- **Microphone.** Live capture in the browser [arrived on 18 December 2026][rune-mic].
- **Playback.** Rune has [no low-level audio output on the web][rune-scope]. It plays [complete clips][rune-audio-feature] only.
- **Safari.** Rune says that its tests [do not replace a test on a real iPhone or of Safari's WebGPU][rune-verify].
- **Features to switch off.** Rune says to disable [`hot`, `native-file-dialog` and, for older browsers, `jspi`][rune-off]. It gives [a feature list for all browsers][rune-list]. Add `web-audio` for the microphone, and leave out `web-video` to save size.
- **Real example.** darkline builds one app for desktop and web. It [turns off Rune's default features][dl-cargo] and names [Chrome, Edge, Firefox and Safari 15 or newer][dl-boot].

**Check: download size.** Compressed means Brotli, or gzip for the last row.

| Page | WebAssembly, compressed | Raw |
|---|---|---|
| [Rune home page][rune-home] | 5.5 MB | 12.5 MB |
| [Rune component gallery][gallery] | 10.7 MB | 25.7 MB |
| [darkline][dl-app] | 8.2 MB, plus 4.5 MB of data | 26.9 MB |
| [Rust audio example without Rune][wb-example] | 0.02 MB | 0.05 MB |

### 3. Microphone and playback

| Target | Microphone | Playback | How samples move |
|---|---|---|---|
| Robot | I2S, in [esp-hal][hal-i2s] or [ESP-IDF][idf-i2s] | I2S | The code waits for a buffer of bytes |
| Desktop | Rune [`AudioInputStream`][rune-in] | Rune [`AudioOutput`][rune-out] | Ring buffer, push or callback |
| Browser | `getUserMedia` and an audio worklet | Audio worklet | The browser asks for 128 samples at a time |

- Rune's [`open_async`][rune-in] covers the microphone on the desktop and in the browser, but not on the robot.
- [cpal][cpal] has no microcontroller backend. Its browser microphone is [not in a release yet][cpal-change].
- **Conclusion.** I found no crate that covers the three targets, and Mayoli does not need one. The frame of samples is the shared interface.
- **Microphone off outside a press.** The page can stop the track after each press. A browser should also [release the microphone within 3 seconds][track] when a track is only disabled.
- **Check:** a throwaway page captured and played 16,000 Hz audio with two small worklets, 8 lines in total.

### 4. A second computer or a phone

Browsers trust [`localhost`, but not a home address][secctx]. Without that trust, a page has no [microphone][gum], no [audio worklet][worklet] and no [WebGPU][webgpu]. Safari's source has [the same `localhost` rule][wk-origin]. **Check:** a page at `http://192.168.x.x`, mapped to my test server, had none of the three. The same page on `localhost` had all of them.

| Way | Opens on | Cost |
|---|---|---|
| Install the desktop app there | Second computer | One install. A native app has no such rule, and connects to the server as a robot does. |
| [SSH tunnel][ssh] to `localhost` | Second computer | An SSH server on the main computer, and a command each time |
| [USB port forwarding][portfwd] | Android | A cable and developer settings |
| [Chrome's test flag][flag] | Chrome | A setting on each device that weakens its security |
| Own certificate authority | All | Manual trust on each device, for example [an iPhone][apple] or [Chrome on Android][cr-user]. A stolen key can [intercept secure traffic][mkcert]. |
| Own domain, with a [DNS challenge][dns01] | All | A domain and renewals. For families, Creolabs would operate a service. |
| [Tailscale Serve][ts] | All | An account, an app on each device, and [public computer names][ts-https] |

- A public certificate authority [must not certify a home address][br].
- A public HTTPS page is not a way around the rule. Chrome asks the user before such a page reaches the home network, [also for WebSockets since version 147][cr-ws]. Firefox asks [since version 153][ff153]. Safari's source has this permission [off by default][wk-lna] and [blocks the insecure request][wk-mixed].
- A page on `localhost` that connects to `localhost` [triggers no such question][google-lna].
- **Conclusion.** Start with `localhost`. For a second computer, install the desktop app. For Android, use the cable. An iPhone has no cheap way. A home address can still show the simulator without voice.
- **Security.** Other websites can try to open a WebSocket to `localhost`. The server should [check the `Origin` header][rfc6455].

### 5. QEMU and Wokwi

| Part of the ESP32-S3 | [Espressif QEMU][qemu] | [Wokwi][wokwi] |
|---|---|---|
| Processor, flash, PSRAM | Yes | Yes |
| Network | Virtual Ethernet, no Wi-Fi | Virtual Wi-Fi |
| I2S audio | No | No |
| I2C and SPI for other chips | No | Yes |
| Screen | Virtual panel that the robot does not have | [CoreS3 screen and touch][wokwi-board] |
| Runs | Locally | [In Wokwi's cloud][wokwi-ci], 50 free minutes in 30 days |

- The QEMU table dates from September 2025. The [current ESP32-S3 source][qemu-src] still has no I2S, I2C, general SPI or Wi-Fi. Espressif [gives no support][qemu-support] for QEMU.
- Wokwi's CoreS3 has no power chip and no audio chips. [The real CoreS3 has them][m5].
- Wokwi limits the processor to [about 8 MHz][wokwi-cpu] by default, so it does not show real timing.
- **What they add.** Both can show that the binary starts and does not crash. Wokwi can also [take a picture of the screen][wokwi-shot].
- **What they cannot cover.** Neither can hear or speak, so neither can hold a conversation. Wi-Fi quality, sound, power and the motors need a robot.

### 6. Rune or a plain page

| | Rune in the browser | Plain page |
|---|---|---|
| Screen, lights and head | Same view code as the desktop | One canvas, 12 elements, one transform |
| Microphone | Built in, six days old | One small worklet |
| Playback | Missing, so it needs a worklet too | One small worklet |
| Browsers | Experimental, Safari not verified | Standard features |
| Build | Rune's script needs [Python and a fixed `wasm-bindgen`][rune-tools]; Rune pins [Rust 1.99.1][rune-toolchain] | Rust and `wasm-bindgen` |
| Size | 12 MB or more in the examples above, raw | Core and page; not measured |

**Conclusion.** A plain page is simpler. The core already draws the 320×240 picture, so the page has little to draw. Playback needs a worklet in both cases. The cost is a second small view for the lights and the head. Download time matters little, because the page comes from the same computer, but the files make the desktop app larger.

Chrome can [play a WAV file as the microphone][cr-wav]. **Check:** this worked. An automatic test can therefore send a recorded sentence through the page, the core and the server.

## Open questions

- Does one core build and run on the three targets, and how large is its WebAssembly file?
- Do Safari and Firefox capture at 16,000 Hz with a real microphone? I tested only Chrome.
- How long does a real microphone need to start after each press? Do Safari and Firefox ask for permission again?
- Which audio format does [the protocol][t19] use? If it is Opus, which encoder fits the robot?
- Does the owner want a desktop window, or is the web page enough?
- Must a phone open the simulator with voice? If yes, who installs and protects the certificate?

[t6]: https://github.com/creolabshq/mayoli/issues/6
[t16]: https://github.com/creolabshq/mayoli/issues/16
[t19]: https://github.com/creolabshq/mayoli/issues/19
[t20]: https://github.com/creolabshq/mayoli/issues/20
[rustc]: https://doc.rust-lang.org/nightly/rustc/platform-support/wasm32-unknown-unknown.html
[embassy-exec]: https://github.com/embassy-rs/embassy/blob/9e857a9745bcda93b6d3e639654a2226296dbe48/embassy-executor/Cargo.toml#L95-L96
[embassy-time]: https://github.com/embassy-rs/embassy/blob/9e857a9745bcda93b6d3e639654a2226296dbe48/embassy-time/Cargo.toml#L59-L62
[rates]: https://webaudio.github.io/web-audio-api/#sample-rates
[ff148]: https://bugzilla.mozilla.org/show_bug.cgi?id=1674892
[rusty]: https://github.com/Remade-With-Rust/rusty-opus/blob/2ce1c126274635c1e7553b56fe1329f69a673cd8/README.md?plain=1#L125
[rune-web]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L3-L10
[rune-baseline]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L140-L154
[rune-cpu]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L364-L386
[rune-mic]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/changelog/unreleased/2026-12-18-wasm-audioworklet-input.md
[rune-scope]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L979
[rune-audio-feature]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/crates/rune/Cargo.toml#L261-L266
[rune-verify]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L1013-L1014
[rune-off]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L290-L294
[rune-list]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L888-L896
[rune-smoke]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/scripts/web-smoke.mjs#L180-L195
[rune-in]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/crates/rune-media-av/src/audio/input/mod.rs#L284-L336
[rune-out]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/crates/rune-media-av/src/audio/mod.rs#L191-L213
[rune-toolchain]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/rust-toolchain.toml#L2
[rune-tools]: https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/WEB.md?plain=1#L14-L18
[rune-home]: https://dev.anoma.ly/rune/
[gallery]: https://dev.anoma.ly/rune/components/
[wasm-features]: https://github.com/WebAssembly/website/blob/3d28b947a9886a6f2b03ac85aa5d927bad516acb/features.json
[gpu-status]: https://github.com/gpuweb/gpuweb/wiki/Implementation-Status
[ff-webgpu]: https://github.com/mozilla-firefox/firefox/blob/dda4d5c3661e65d2cf7f4fe65c3fc8b7b7c202df/modules/libpref/init/StaticPrefList.yaml#L6396-L6403
[dl-cargo]: https://github.com/anomalyco/darkline/blob/cfb2ce39fa9278f567c508d6320617edb2903108/apps/desktop/Cargo.toml#L84
[dl-boot]: https://github.com/anomalyco/darkline/blob/cfb2ce39fa9278f567c508d6320617edb2903108/apps/desktop/assets/web/boot.js#L349
[dl-app]: https://anoma.ly/darkline/app/
[wb-example]: https://wasm-bindgen.github.io/wasm-bindgen/exbuild/wasm-audio-worklet/
[hal-i2s]: https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-hal/src/i2s/master/mod.rs#L1844-L1850
[idf-i2s]: https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/api-reference/peripherals/i2s.html
[cpal]: https://github.com/RustAudio/cpal/blob/371bcadeaae13d0f8f05a78da10f324c745fa83c/README.md?plain=1#L17-L30
[cpal-change]: https://github.com/RustAudio/cpal/blob/371bcadeaae13d0f8f05a78da10f324c745fa83c/CHANGELOG.md?plain=1#L8-L21
[track]: https://www.w3.org/TR/mediacapture-streams/#life-cycle
[secctx]: https://w3c.github.io/webappsec-secure-contexts/#is-origin-trustworthy
[gum]: https://www.w3.org/TR/mediacapture-streams/#navigator-interface-extensions
[worklet]: https://webaudio.github.io/web-audio-api/#dom-baseaudiocontext-audioworklet
[webgpu]: https://gpuweb.github.io/gpuweb/#navigator-gpu
[wk-origin]: https://github.com/WebKit/WebKit/blob/37b635de5958b620297f0ed5daedf3782082918a/Source/WebCore/page/SecurityOrigin.cpp#L89-L105
[wk-lna]: https://github.com/WebKit/WebKit/blob/37b635de5958b620297f0ed5daedf3782082918a/Source/WTF/Scripts/Preferences/UnifiedWebPreferences.yaml#L4146-L4154
[wk-mixed]: https://github.com/WebKit/WebKit/blob/37b635de5958b620297f0ed5daedf3782082918a/Source/WebCore/loader/MixedContentChecker.cpp#L156-L179
[ssh]: https://man.openbsd.org/ssh.1#L
[portfwd]: https://developer.chrome.com/docs/devtools/remote-debugging/local-server#usb-port-forwarding
[flag]: https://www.chromium.org/Home/chromium-security/deprecating-powerful-features-on-insecure-origins/#testing-powerful-features
[apple]: https://support.apple.com/en-us/102390
[cr-user]: https://github.com/chromium/chromium/blob/ff162ca2a07fa3b749c6d9195593f381d9976d9e/chrome/android/java/res_base/xml/network_security_config.xml#L16
[mkcert]: https://github.com/FiloSottile/mkcert/blob/1c1dc4ed27ed5936046b6398d39cab4d657a2d8e/README.md?plain=1#L32
[dns01]: https://letsencrypt.org/docs/challenge-types/#dns-01-challenge
[ts]: https://tailscale.com/kb/1312/serve
[ts-https]: https://tailscale.com/kb/1153/enabling-https
[br]: https://github.com/cabforum/servercert/blob/516bc788f226cd5fdd93db03c5970d9131fb13bb/docs/BR.md?plain=1#L1331
[cr-ws]: https://chromestatus.com/feature/5197681148428288
[ff153]: https://www.firefox.com/en-US/firefox/153.0/releasenotes/
[google-lna]: https://github.com/GoogleChrome/modern-web-guidance/blob/341268561baaff256927c931ec8215dbd30e3cee/skills/modern-web-guidance/guides/security/local-network-access.md?plain=1#L9
[rfc6455]: https://www.rfc-editor.org/rfc/rfc6455#section-10.2
[qemu]: https://github.com/espressif/esp-toolchain-docs/blob/cdee381dce7b88b5207ec48c72984ca31d495dd3/qemu/README.md?plain=1#L9-L45
[qemu-support]: https://github.com/espressif/esp-toolchain-docs/blob/cdee381dce7b88b5207ec48c72984ca31d495dd3/qemu/README.md?plain=1#L51
[qemu-src]: https://github.com/espressif/qemu/blob/093b0c343e5457f16ead57d89cf2a75361cf3acf/hw/xtensa/esp32s3.c#L640-L775
[wokwi]: https://github.com/wokwi/wokwi-docs/blob/79f6bb8d254913881c92d4f91d6162158fbd64af/docs/guides/esp32.md?plain=1#L106-L138
[wokwi-cpu]: https://github.com/wokwi/wokwi-docs/blob/79f6bb8d254913881c92d4f91d6162158fbd64af/docs/guides/esp32.md?plain=1#L218-L226
[wokwi-ci]: https://github.com/wokwi/wokwi-docs/blob/79f6bb8d254913881c92d4f91d6162158fbd64af/docs/wokwi-ci/getting-started.md?plain=1#L23-L42
[wokwi-shot]: https://github.com/wokwi/wokwi-docs/blob/79f6bb8d254913881c92d4f91d6162158fbd64af/docs/wokwi-ci/cli-usage.md?plain=1#L53
[wokwi-board]: https://github.com/wokwi/wokwi-boards/blob/55451e916fe6d4255389bad6f660c267e9d09c88/boards/m5stack-core-s3/board.json
[m5]: https://docs.m5stack.com/en/core/CoreS3
[cr-wav]: https://github.com/chromium/chromium/blob/ff162ca2a07fa3b749c6d9195593f381d9976d9e/media/base/media_switches.cc#L228-L236
