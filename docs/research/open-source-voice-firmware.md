# What can Mayoli reuse from open-source voice firmware?

Research for [#7](https://github.com/creolabshq/mayoli/issues/7), for [#17](https://github.com/creolabshq/mayoli/issues/17) and [#19](https://github.com/creolabshq/mayoli/issues/19). Sources read on 2026-12-24.

A linked statement comes from that source. "I conclude" marks my own reasoning. I read code, documents and two released firmware images. I did not flash, build or measure anything.

## Answer

**Adopt a protocol, not a firmware.**

1. Base the messages between robot and server on a small part of xiaozhi's [WebSocket protocol, version 1][x-ws]. It is simple, documented and MIT-licensed. Firmware for StackChan K151 already speaks it.
2. Replace its trust model. xiaozhi sends a [bearer token][x-headers] and accepts [unencrypted `ws://`][n-ws]. Give each robot its own secret key, as ESPHome does.
3. **Yes, an existing firmware can test Mayoli's server on StackChan before our own firmware is ready.** A released xiaozhi image needs no build. It tests audio and messages, but not pairing, encryption or the press rule. See [the test routes](#test-the-server-before-our-own-firmware).

No firmware fits as a whole. In xiaozhi and ESPHome, a server message can open the microphone, which breaks a settled rule.

| Adopt as it is | Why |
|---|---|
| Messages: `hello`, [`listen`][x-listen] start and stop in `manual` mode, `stt`, `llm` (emotion), `tts`, `abort` | In `manual` mode, the robot decides when listening starts and stops. |
| Audio: Opus, mono, 60 ms frames, [16 kHz up][x-opus], [24 kHz down][x-rate] | The test firmwares use this format. Each side [states its frame length][x-hello], so Mayoli can change it later. |
| One WebSocket for messages and audio, opened by the robot | It needs no broker, and a browser simulator can open it (I conclude). In [M5Stack's test][m-measure] of one reply each, it sounded better than MQTT with UDP, but the buffers also changed. |
| Codec: [`libopus`][opus] | It is open and fits GPL-3.0. [`micro-opus`][opus-micro] packages it for this chip. Build it in fixed point for speed. One project reports [6.7 to 9.6 ms][g-encode] to encode 20 ms on a StackChan, at the lowest complexity. |
| Two app slots with [ESP-IDF rollback][idf] | xiaozhi, M5Stack and ESPHome use it. |
| No sound from before the press | The community project [forwards none][c-noroll]. xiaozhi uploads the last [two seconds][x-preroll] with its wake word. |

| Adapt | How |
|---|---|
| ESPHome's trust | Use its [Noise handshake][e-noise] with a 32-byte key per robot. Let the robot call the last computer that proved the key, as [an ESPHome option][e-dial] does. Accept a new key only during setup. |
| Improv Wi-Fi setup | Use its optional rule that [a press on the robot allows setup][improv], for about one minute. Encrypt the link, because Improv sends the password as plain bytes. Never send a stored password back. |
| Connection time | xiaozhi connects [when a conversation starts][x-open]. Mayoli must show "offline" before a press, so keep the connection open (I conclude). |
| Update check | Accept a new image only after it reaches the server, [as xiaozhi does][x-valid]. Also sign every image. |
| Message checks | Check the size, type and session of each message, as the [community parser][c-parser] does. |

| Avoid | Why |
|---|---|
| `listen` modes `auto` and `realtime`, and ESPHome's [`start_conversation`][e-remote] | They open the microphone without a press. |
| Tools that the server calls: [camera][x-camera], [restart, update from any address][x-tools] | xiaozhi calls its own filter ["a visibility filter, not authorization"][x-filter]. |
| Outside services as factory defaults | A new robot reports to them before the family chooses. |
| [Online service keys on the robot][c-mod] | Mayoli's key belongs on the computer. |
| Updates without a signature, or [forced to an older version][x-force] | A false server could install any image. |
| A reply as a web address, as in ESPHome | On a StackChan with weak Wi-Fi, one project waited [7.5 to 9 seconds][g-header] for the HTTP header alone. |
| Espressif's Opus and speech libraries | [Their licences](#licences) limit them to Espressif products. V1 needs neither (I conclude). |

For Rust, read two MIT projects: [`xiaozhi-core`][k-core], a protocol library, and [`xiaozhi-s3`][s-opus], a firmware with `libopus` for another ESP32-S3 board. Both are four months old, with one author, so do not depend on them (I conclude).

## Test the server before our own firmware

| Route | Point it at the computer | Start of a turn | Limits |
|---|---|---|---|
| **1. xiaozhi [v2.6.0][v-release], `m5stack-core-s3` image** | Flash by USB. Join the `Xiaozhi-XXXX` hotspot. Set ["Custom OTA URL"][v-portal] to `http://<computer>:<port>/xiaozhi/ota/`. Then set Wi-Fi. | [Short tap][v-tap] or "Hi, ESP" | The head does not move. K151 [contains a CoreS3][m-doc], but I found no test on K151. |
| 2. Same release, `m5stack-stackchan` image | Same | "Hi, ESP" only | Made for [K151][x-board]. |
| 3. Community stack-chan | Write a small MOD that gives its [xiaozhi client][c-client] a `ws://` address. | The MOD opens a session | It [listens again after each reply][c-again], until the MOD mutes or closes it. No MOD in the repository uses this client. |
| 4. M5Stack firmware | Rebuild with another [`OTA_URL`][m-ota]. | [Tap][m-tap] or wake word | M5Stack's phone app sets Wi-Fi. It [rejects][m-app] the public source's [placeholder token][m-token] (I conclude). |
| 5. M5Stack's [ESPHome build][y-project] | The server must imitate Home Assistant. | [Wake word][y-wake] | Different protocol. |
| 6. No robot: [`hvd`][h-readme] on a computer | Pass the same address. | [Command][h-cli] with a WAV file | The only route with a [true `manual` turn][h-manual]. Its authors report voice tests on macOS only. |

For routes 1 and 2, the server must:

- run before the robot starts, and answer its first `POST` with [a `websocket` object][v-reply] that contains a `ws://` address;
- send no `mqtt`, `activation` or newer `firmware` object. Without `mqtt` and `websocket`, the robot [tries MQTT][v-proto];
- detect the end of speech, because both images [use `auto` mode][v-auto];
- after the last audio frame, [close the connection][v-closed] and do not send `tts` stop, because that message [opens the microphone again][v-tts].

Both image files contain the address field and "Hi, ESP". Set the address before Wi-Fi, or the robot first reports to xiaozhi's service (I conclude).

A self-signed certificate will fail, because `wss://` accepts only [public authorities][n-tls] (I conclude). Only adults should use these images, on a test bench: the microphone [always waits for the wake word][v-idle]. Flashing replaces the factory firmware, and [M5Burner restores it][m-doc].

The community project already ran this protocol on a real K151, for [30 minutes against a test server on a PC][c-test], with 173 voice round trips and no crash. The server also saw a gap of up to 18 seconds between microphone packets, so the authors withheld their low-latency verdict.

## Evidence

| Project | Commit read | Runs on K151 |
|---|---|---|
| [xiaozhi-esp32](https://github.com/78/xiaozhi-esp32) | `9bb4273` (2026-12-24) and v2.6.0 (`4de00ae`) | Yes, since v2.6.0 |
| [M5Stack StackChan](https://github.com/m5stack/StackChan) | `0ba4c6b` (2026-12-23) | Yes, the factory family. It [embeds xiaozhi v2.5.2][m-embed]. |
| [Community stack-chan](https://github.com/stack-chan/stack-chan) | `c9479bd` (2026-12-23) | Yes, its [standard target][c-readme] |
| [Home Assistant Voice PE](https://github.com/esphome/home-assistant-voice-pe), built on [ESPHome](https://github.com/esphome/esphome) | `19412c9` (2026-12-20), `556151e` (2026-12-23) | No. It needs [other audio chips][p-chip] |

### First Wi-Fi, server and pairing

| | xiaozhi | M5Stack | Community | Voice PE and ESPHome |
|---|---|---|---|---|
| First Wi-Fi | [Open hotspot][w-open] with a web page | [Bluetooth][m-wifi], from its phone app | Bluetooth, from a [web page][c-setup], for [5 minutes][c-window] after someone opens Settings on the robot | [Improv][p-improv] by Bluetooth or USB. The centre button allows it |
| Wi-Fi password | HTTP without encryption | [No encryption required][m-gatt] | [No encryption required][c-ble] | Plain bytes in [Improv][improv] |
| Finds the server | One [stored address][v-url]. Its reply names the voice server | Same, with the address fixed in the build | No server. A MOD calls OpenAI | The robot announces itself [by mDNS][e-mdns]. Home Assistant connects to it |
| Pairing | [Code on the robot][x-otadoc], typed in the service's console | M5Stack account. [The production code is not public][m-134] | None for voice | Home Assistant [sets a key][p-key]. A new robot [accepts the first key][e-first] |
| Proof of identity | Server: public certificate, or none with `ws://`. Robot: token and MAC address | Same for voice | OpenAI's [certificate][c-cert] and an API key | Both sides prove the same key |

For #17, I conclude that a typed address fails when the laptop gets a new one. Let the robot find the computer by mDNS, then let the key prove it. Improv offers kits for [JavaScript and Android][improv-code], none for iOS.

### Transport, messages and audio

| | xiaozhi | M5Stack | Community | Voice PE and ESPHome |
|---|---|---|---|---|
| Transport | WebSocket, or MQTT with [encrypted UDP audio][x-udp]. The server chooses | Same | WebRTC or HTTPS to OpenAI, or its xiaozhi client | TCP with [Protobuf events][e-events] |
| Microphone | Opus, 16 kHz, 60 ms | Same | Same in its xiaozhi client | [Raw 16-bit audio][e-audio], 16 kHz, up to 32 ms |
| Reply | Opus, 24 kHz, 60 ms. The server may change it | Same | Same in its xiaozhi client | [Mono FLAC, 48 kHz][p-flac], from [a web address][e-url] |
| End of speech | Server in `auto`, robot in `manual` | Server | [Release of the button][c-mod] in the MOD, server in the xiaozhi client | Server |

A `manual` turn: the robot sends `listen` start, Opus frames and `listen` stop. The server sends `stt`, `llm`, `tts` start, `tts` sentence_start with Opus frames, and `tts` stop.

In ESPHome, the robot sends a start request, then raw audio. Home Assistant sends [events][e-events] for the end of speech, the text and the address of the reply. The community MOD makes [three requests to OpenAI][c-mod]: transcription, reply, speech.

### Interruption and echo

| | xiaozhi | M5Stack | Community | Voice PE and ESPHome |
|---|---|---|---|---|
| Interruption | Tap or wake word [stops the sound and sends `abort`][x-abort] | Same | [New press][c-press] | [Centre button][p-button] or a "stop" word |
| Echo | Microphone [closed during a reply][x-gate]. Echo cancellation on the robot [does not support StackChan][x-aec] | Same | WebRTC sends silence until [500 ms after playback][c-gate] | Separate audio chip. The microphone also [stays shut][e-reopen] |
| A server message can open the microphone | Yes, while connected: `tts` start, then [`tts` stop][x-stop] | Same | Yes in its xiaozhi client, [after each reply][c-replay] | [Yes, at any time][e-remote]. Only the [hardware switch][p-mute] prevents it |

For #19, I conclude that V1 needs no echo cancellation, because the microphone is off while the robot speaks. A press must stop the sound, wait until the speaker is silent, then open the microphone. M5Stack measured [90 ms to 1.3 s][m-measure] from `abort` to an empty audio queue over WebSocket. K151 can add echo cancellation later: its speaker signal [returns to a microphone input][y-ref].

### Updates and recovery

| | xiaozhi | M5Stack | Community | Voice PE and ESPHome |
|---|---|---|---|---|
| Update | The server names an address, and the robot [downloads][x-upgrade] | Same | USB only, [one app slot][c-factory] | [Local network][p-lan] or [firmware.esphome.io][p-update] |
| Check | ESP-IDF image check, [no signature][x-nosig] | Same | None found | [MD5][e-md5]. Signing [exists][e-signed] but is not used |
| Image is good after | [The server answers][x-valid] | [20 seconds][m-valid] | Not applicable | [1 minute][e-safe] |
| If not | [Rollback][x-rollback] | [Rollback][m-rollback] | Flash again by USB | [Rollback][e-rollback]. Safe mode after 10 failed starts |

### What leaves the home by default

- xiaozhi sends its [MAC address, Wi-Fi name, signal and local address][x-report] to [api.tenclass.net][x-default] at each start. Voice goes to the [server that this service names][v-reply].
- M5Stack's public source uses the [same address][m-ota], plus its own server over [HTTP without encryption][m-default].
- The community firmware has no voice service until a person adds a MOD and a key. I did not trace its other traffic.
- Voice PE sends voice to the family's Home Assistant. It checks firmware.esphome.io for updates.

### Licences

| Project | Licence | Files with another licence | May GPL-3.0 code reuse it? |
|---|---|---|---|
| xiaozhi | [MIT][x-licence] | [GIF decoder][x-gif]: public domain | Yes, its own code |
| M5Stack | [MIT][m-licence] in `firmware/`, `server/` and `remote/code/` | [Motion sensor driver][m-imu]: BSD-3-Clause. I found no licence for `app/` | Yes, except `app/` |
| Community | [Apache-2.0][c-licence] | [Web face preview][c-lgpl]: LGPL-3.0-or-later. [Face engine][c-bsl]: BSL-1.0. [Voice model][c-voice]: own terms. [Moddable runtime][c-runtime]: mainly LGPL-3.0-or-later | Yes, except the voice model |
| Voice PE and ESPHome | [GPLv3 for C++, MIT for the rest][p-licence] | [Hardware][p-hw]: CERN-OHL-P-2.0. [Sounds][p-sounds]: CC BY 4.0. [Audio chip firmware][xmos]: XMOS licence | Yes, except the audio chip firmware |

The FSF lists [MIT (Expat)][fsf-mit], [Apache-2.0][fsf-apache] and [BSD-3-Clause][fsf-bsd] as compatible with GPLv3.

xiaozhi and M5Stack also link [Espressif libraries][x-deps]. The [Opus library][esp-codec] may be used "EXCLUSIVELY with Espressif Systems products", but GPL-3.0 says: ["You may not impose any further restrictions"][gpl]. I conclude that the two conflict. [`libopus`][opus] is under BSD-3-Clause.

[The research for #8][n8] adds a rule: V1's firmware and phone apps must contain no GPL code from other people. So use ESPHome's design, not its C++ code.

## Open questions

1. Do `libopus`, Wi-Fi and encryption fit together in K151's internal memory? `xiaozhi-s3` needs [about 87 KB of stack][s-stack] to encode 60 ms. M5Stack saw free internal memory fall to [6,208 bytes][m-measure], and an encrypted reply then failed. I found no measurement of Noise on K151.
2. What caused the 18-second gap? The authors do not know.
3. Does the CoreS3 image work fully on K151?

[c-again]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/conversation/chat-audioio/xiaozhi-model.js#L295-L297
[c-ble]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/connectivity/ble/bleservices/uart.json
[c-bsl]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/ui/components/face/avatar-native/LICENSE-BSL-1.0
[c-cert]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/ai/README.md?plain=1#L1-L6
[c-client]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/conversation/chat.ts#L33-L81
[c-factory]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/scripts/lib/firmware-bundle.mjs#L319-L347
[c-gate]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/realtime-conversation/esp32/liveAudio.c#L313-L317
[c-lgpl]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/web/avatar-dsl/runtime/NOTICE.md
[c-licence]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/LICENSE
[c-mod]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/mods/examples/ai_conversation/README.md
[c-noroll]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/docs/architecture/voice-conversation-boundaries.md?plain=1#L35
[c-parser]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/conversation/chat-audioio/xiaozhi-contract.ts#L203-L210
[c-press]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/voice/cascaded.ts#L449-L486
[c-readme]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/README.md?plain=1#L71
[c-replay]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/conversation/chat-audioio/borrowed-io.js#L244-L255
[c-runtime]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/host/modules/realtime-conversation/LICENSES.md
[c-setup]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/docs/setup/setting-preferences-web.md
[c-test]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/docs/investigations/moddable-9.5-hardware-2026-09-06.md?plain=1#L57-L74
[c-voice]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/firmware/vendor/sanotts-jp/LICENSE-MODEL.md
[c-window]: https://github.com/stack-chan/stack-chan/blob/c9479bd187483c8f15106e44a63cc5a5074980eb/docs/operations/ble-preference-write-acceptance.md?plain=1#L3-L10
[e-audio]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/voice_assistant/voice_assistant.cpp#L32-L37
[e-dial]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/api/api_outgoing_connection.h#L39-L47
[e-events]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/api/api.proto#L2299-L2317
[e-first]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/api/__init__.py#L778-L787
[e-md5]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/http_request/ota/ota_http_request.cpp#L189-L198
[e-mdns]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/mdns/mdns_component.cpp#L255-L260
[e-noise]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/noise/noise_handshake.h#L13
[e-remote]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/voice_assistant/voice_assistant.cpp#L1434-L1457
[e-reopen]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/voice_assistant/voice_assistant.cpp#L711-L733
[e-rollback]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/esp32/__init__.py#L2684
[e-safe]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/safe_mode/__init__.py#L38-L46
[e-signed]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/esp32/__init__.py#L1880-L1889
[e-url]: https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/esphome/components/voice_assistant/voice_assistant.cpp#L1220-L1240
[esp-codec]: https://github.com/espressif/esp-adf-libs/blob/d98cd582f0b7dc2b8fb187f898ad98c8dcb5f958/esp_audio_codec/LICENSE
[fsf-apache]: https://www.gnu.org/licenses/license-list.html#apache2
[fsf-bsd]: https://www.gnu.org/licenses/license-list.html#ModifiedBSD
[fsf-mit]: https://www.gnu.org/licenses/license-list.html#Expat
[g-encode]: https://github.com/fishfinger44/stackchan-weak-wifi-audio/blob/e8c6fbe9cd42237402790871593dc4bdaf18031b/README.md?plain=1#L273-L277
[g-header]: https://github.com/fishfinger44/stackchan-weak-wifi-audio/blob/e8c6fbe9cd42237402790871593dc4bdaf18031b/README.md?plain=1#L72-L74
[gpl]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/LICENSE#L498-L500
[h-cli]: https://github.com/latentdot/huiling-virtual-device/blob/d4cd4986929ec514c059e488e9719aff8886ec8b/apps/cli/src/main.rs
[h-manual]: https://github.com/latentdot/huiling-virtual-device/blob/d4cd4986929ec514c059e488e9719aff8886ec8b/crates/device/src/session.rs#L265-L294
[h-readme]: https://github.com/latentdot/huiling-virtual-device/blob/d4cd4986929ec514c059e488e9719aff8886ec8b/README.md
[idf]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/system/ota.html#app-rollback
[improv]: https://www.improv-wifi.com/ble/
[improv-code]: https://www.improv-wifi.com/code/
[k-core]: https://github.com/1qingfeng-1/xiaozhi-core/blob/3b91495b15ab43e8d085b43ad1dd78f611a8a8c3/src/lib.rs#L12-L13
[m-134]: https://github.com/m5stack/StackChan/issues/134
[m-app]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/app/lib/view/popup/select_blue_device.dart#L350-L361
[m-default]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/Kconfig.projbuild#L3-L10
[m-doc]: https://docs.m5stack.com/en/StackChan
[m-embed]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/repos.json#L17-L22
[m-gatt]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/utils/bleprph/gatt_svr.c#L101-L107
[m-imu]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/drivers/bmi270/BMI270_SensorAPI/LICENSE
[m-licence]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/LICENSE
[m-measure]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/tests/ai-audio-device-observations.md
[m-ota]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/Kconfig.projbuild#L34-L38
[m-rollback]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/sdkconfig.defaults#L5
[m-tap]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan_display.cc#L256-L267
[m-token]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/utils/secret_logic/secret_logic.cpp#L11-L28
[m-valid]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal.cpp#L90-L116
[m-wifi]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_ble.cpp#L468-L469
[n-tls]: https://github.com/78/esp-ml307/blob/e05390b934c43eca1a4c5a6e7eacb2e99b91bd43/src/esp/esp_ssl.cc#L64-L67
[n-ws]: https://github.com/78/esp-ml307/blob/e05390b934c43eca1a4c5a6e7eacb2e99b91bd43/src/web_socket.cc#L143-L147
[n8]: https://github.com/creolabshq/mayoli/blob/348293a620ae2260609edcef4136c85daad8e1d2/docs/research/gpl-distribution.md
[opus]: https://github.com/xiph/opus/blob/22244de5a79bd1d6d623c32e72bf1954b56235be/COPYING
[opus-micro]: https://github.com/esphome-libs/micro-opus/blob/ee26f063f23cc29077fdd53733be926e93d6d105/README.md
[p-button]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L315-L371
[p-chip]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L1740-L1762
[p-flac]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L1695-L1698
[p-hw]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/hardware/LICENSE.txt#L1
[p-improv]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.factory.yaml#L42-L48
[p-key]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L108-L114
[p-lan]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L116-L118
[p-licence]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/LICENSE#L5-L10
[p-mute]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.yaml#L192-L217
[p-sounds]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/sounds/LICENSE.md
[p-update]: https://github.com/esphome/home-assistant-voice-pe/blob/19412c968f5ffa0ce3b868a68329096a4be28896/home-assistant-voice.factory.yaml#L21-L31
[s-opus]: https://github.com/1qingfeng-1/xiaozhi-s3/blob/8ac79e2c5ecb56f954325297eaeb6442a9b0e1bd/src/audio/opus.rs#L1-L8
[s-stack]: https://github.com/1qingfeng-1/xiaozhi-s3/blob/8ac79e2c5ecb56f954325297eaeb6442a9b0e1bd/AGENTS.md?plain=1#L117
[v-auto]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/application.cc#L1294-L1296
[v-closed]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/application.cc#L609-L616
[v-idle]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/application.cc#L1057-L1058
[v-portal]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/boards/common/wifi_board.cc#L55-L60
[v-proto]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/application.cc#L577-L584
[v-release]: https://github.com/78/xiaozhi-esp32/releases/tag/v2.6.0
[v-reply]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/ota.cc#L177-L216
[v-tap]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/boards/m5stack/core-s3/m5stack_core_s3.cc#L195-L223
[v-tts]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/application.cc#L658-L677
[v-url]: https://github.com/78/xiaozhi-esp32/blob/4de00aed740595a8713b01f8332b9b2cf30685bc/main/ota.cc#L59-L70
[w-open]: https://github.com/78/esp-wifi-connect/blob/77095063d77e7705f68e95005c43ed73582233ce/wifi_configuration_ap.cc#L131-L166
[x-abort]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/application.cc#L1494-L1501
[x-aec]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/Kconfig.projbuild#L1099-L1119
[x-board]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/boards/m5stack/stackchan/README.md
[x-camera]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/mcp_tools.cc#L296-L302
[x-default]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/Kconfig.projbuild#L3-L7
[x-deps]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/idf_component.yml#L29-L43
[x-filter]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/mcp-protocol.md?plain=1#L259-L260
[x-force]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/ota.cc#L308-L321
[x-gate]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/application.cc#L717-L722
[x-gif]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/display/lvgl_display/gif/LICENSE.txt
[x-headers]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/protocols/websocket_protocol.cc#L97-L106
[x-hello]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/protocols/websocket_protocol.cc#L187-L228
[x-licence]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/LICENSE#L1-L4
[x-listen]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/websocket.md?plain=1#L164-L179
[x-nosig]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/ota.md?plain=1#L305-L306
[x-open]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/websocket.md?plain=1#L16-L20
[x-opus]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/audio/audio_service.h#L40-L83
[x-otadoc]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/ota.md
[x-preroll]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/audio/README.md?plain=1#L36-L37
[x-rate]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/protocols/protocol.h#L84-L85
[x-report]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/boards/common/wifi_board.cc#L265-L280
[x-rollback]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/sdkconfig.defaults#L8
[x-stop]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/application.cc#L753-L759
[x-tools]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/mcp_tools.cc#L350-L382
[x-udp]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/mqtt-udp.md
[x-upgrade]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/ota.cc#L350-L476
[x-valid]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/main/application.cc#L553-L569
[x-ws]: https://github.com/78/xiaozhi-esp32/blob/9bb4273c60d682e5a2c4d636c5a03188e700a26f/docs/websocket.md
[xmos]: https://github.com/esphome/voice-kit-xmos-firmware/blob/7786012b66066e3ccfd9a5ae77c65468405544c3/LICENSE.rst
[y-project]: https://github.com/m5stack/esphome-yaml/blob/59dd9d44a012e101517ddcec773f24fb5ddec9cb/examples/voice-assistant/stackchan-voice-assistant.factory.yaml#L12-L15
[y-ref]: https://github.com/m5stack/esphome-yaml/blob/59dd9d44a012e101517ddcec773f24fb5ddec9cb/common/stackchan-voice-assistant-base.yaml#L987-L992
[y-wake]: https://github.com/m5stack/esphome-yaml/blob/59dd9d44a012e101517ddcec773f24fb5ddec9cb/common/stackchan-voice-assistant-base.yaml#L1176-L1209
