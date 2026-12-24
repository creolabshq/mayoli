# Local speech engines for French

Research for [ticket 5][t5], checked on 24 December 2026. This research ran no engine. Every figure comes from the linked source.

- **Word errors** (WER): wrong, missing and added words per 100 words.
- **Real time**: at 3×, one second of computing covers three seconds of sound.

## Answer

The engines are fast enough, and good enough for adult French. For children, nobody has published an answer.

- On the processor of a 2020 laptop, the best small recognizer needs 0.5 s for 11 s of speech.
- Small recognizers make about 5 word errors when adults read aloud.
- Voices that stream start after about 0.1 s.
- No source measures these engines on French children aged 9 to 12. The nearest figure is 33 word errors with Whisper, and I could not verify it.

### Pairs to try in [ticket 14][t14]

| Pair | Recognition | Synthesis | Download | Why | Main risk |
|---|---|---|---|---|---|
| **A. First choice** | Cohere Transcribe 2.0 Nano in transcribe.cpp | Kyutai Pocket TTS, model `french`, voice `estelle` | 750 MB | Fastest of the accurate recognizers. The voice streams, and its recording is CC0. Both have a route to phones. | Pocket TTS has little speed to spare and can garble very short replies. |
| **B. One library** | Parakeet TDT 0.6B v3 in sherpa-onnx | Piper `siwis-medium` in sherpa-onnx | 550 MB | One Rust crate does both jobs on Windows, macOS, Linux, iOS and Android. | No French measurement of Piper. The packaged voice has a licence problem. |
| **C. Text during speech** | TinyASR | Pokka Mini | 195 MB | Both are pure Rust. TinyASR writes while the child speaks. | About twice the recognition errors. Both projects are under two months old. |

My conclusions:

- Start with pair A, and recognize when the child stops speaking. At 0.5 s, text during speech saves little and costs accuracy.
- If Nano fails with children, try Parakeet Ultra. It runs in the same library.
- The pairs cover three recognizers and three voices. Ticket 14 can recombine them.
- Pair A would add about 0.7 s to a turn. This sum mixes two machines, so ticket 14 must confirm it.

## Recognition

| Model | Test 1 | Test 2 | 11 s of speech | File | Text during speech | Model licence |
|---|---|---|---|---|---|---|
| [Cohere 2.0 Nano][tc-nano] | 4.9 | 4.7 / 8.2 | 0.53 s | 528 MB | No | [Apache-2.0][card-nano] |
| [Parakeet Ultra][tc-ultra] | 4.7 | – | 0.73 s | 740 MB | No | [CC BY 4.0][card-ultra] |
| [Parakeet v3][tc-v3] | 5.3 | 5.4 / 7.8 | 0.73 s | 740 MB | Simulated | [CC BY 4.0][card-v3] |
| [Cohere 2.0][tc-2b] | 3.7 | 3.1 / 5.0 | 1.97 s | 2,352 MB | No | [Apache-2.0][card-2b] |
| [Whisper large-v3-turbo][tc-turbo] | 5.5 | 5.5 / 10.8 | 9.85 s | 886 MB | No | [MIT][card-turbo] |
| [Whisper small][tc-small] | 13.3 | 14.4 / 20.0 | 2.17 s | 270 MB | No | [Apache-2.0][card-small] |
| [Nemotron 3.5 streaming][tc-nemo] | 10.8 | – | 0.95 s | 751 MB | Yes | [OpenMDW-1.1][card-nemo] |
| [Voxtral Realtime][tc-vox] | 6.3 | – | 19.8 s | 4,732 MB | Too slow | [Apache-2.0][card-vox] |
| [TinyASR][ta-readme] | – | 8.8 / 13.6 | Not published | 32 MB | Yes | [GPL-3.0-or-later][ta-readme] |

Test 1 comes from transcribe.cpp: 676 FLEURS sentences read by adults. [Test 2][ta-bench] comes from TinyASR's authors: up to 400 FLEURS clips, then up to 400 Common Voice clips. Speed is for the processor of an AMD Ryzen 7 PRO 4750U, a 2020 laptop chip. Files are 8-bit versions, except TinyASR (4-bit).

The sources add:

- **Memory:** Nano peaks at [0.65 to 0.97 GB][tc-v2]. Parakeet v3 in its sherpa-onnx format peaked at [1,387 MiB][hex-bench] on an Android emulator. TinyASR needs [40 to 46 MB][ta-readme].
- **Apple Silicon:** Nano needs [0.39 s][tc-nano] for the same clip on an M1 processor.
- **Language:** You can [tell Nano the language][tc-v2]. Parakeet v3 ["can drift into English on accented spontaneous speech"][tc-parakeet]. TinyASR's French model is a [model without English][ta-h].
- **During speech:** TinyASR corrects its live text in a second pass. The table shows the second pass. The live error rate is not published. Nemotron makes [9 to 11 errors][card-nemo], for delays from 1.12 s down to 80 ms. sherpa-onnx has a [Rust example][so-sim] that simulates live text with Parakeet. [Kyutai STT 1B][card-kstt] is also live, but its card gives no French errors or processor speed.

I conclude that Nano, Parakeet Ultra and Parakeet v3 are equal in French, because their confidence intervals overlap. Nano wins on speed, size and language control.

### French children

| Study | Speakers | Result |
|---|---|---|
| [Wallet 2026][taln] | French pupils in CM1 and CM2, spoken summaries in class | Whisper large-v3: 33 word errors (unverified) |
| [Block Medin 2024][medin] | French children aged 5 to 8, reading aloud | Best model: 26 phoneme errors per 100 (13 in quiet, 32 in noise) |
| [Lathouwers 2026][jasmin] | Dutch children aged 7 to 11 | Parakeet v3: 18 word errors, and 6 after training on 8 h of children's speech |
| [Labbé 2025][labbe] | French primary pupils, spoken summaries in class | 1,065 of 2,085 annotations rejected the recording, 481 because it held no speech |

The archive of the first paper was down. I read its figure only in a search extract.

I conclude that Mayoli must plan for 15 to 35 word errors, not 5. The server needs a speech detector and a kind way to say "I did not understand". Training on children's speech can help later.

## Synthesis

| Engine | Errors: plain / hard | First sound | Speed | File | French voices | Licences |
|---|---|---|---|---|---|---|
| [Pocket TTS][pt-readme] | 4.4 / 12.2 (older model) | 126 ms | 3.2× | [219 MB][card-pt] | [`estelle`][pt-readme], and 26 foreign ones | Code MIT, model [CC BY 4.0][card-pt], voice [CC0][card-voices] |
| [Pokka Mini][pk-readme] | 2.9 / 9.4 | 78 ms | 9.9× | 162 MB | One woman | Apache-2.0, voice [CC BY 4.0][pk-voice] |
| [Piper][pp-readme], medium | None | None | None | 63 to 77 MB | [`siwis`][pp-siwis], [`upmc`][pp-upmc] (woman and man) | Code GPL-3.0, voices CC BY 4.0 and CC BY-SA 4.0 |
| [Kokoro-82M][card-kokoro] | 2.5 / 8.7 | 852 ms | 5.5× | 327 MB | [`ff_siwis`][kokoro-voices] | Apache-2.0, recordings CC BY 4.0 |
| [Paradee-8M][card-paradee] | 2.4 / 8.4 | 136 ms | 33× | 8.5 MB | Same as Kokoro | Apache-2.0 |
| [Supertonic 3][card-super] | 2.9 / 22.2 | 1,553 ms | 3.0× | 398 MB | Ten general voices | OpenRAIL-M, [project archived][super-repo] |

Errors, first sound and speed come from the [Open TTS Leaderboard][lb]. Its [method][lb-method] transcribes the French output and counts the errors. Hard sentences hold numbers, dates and codes. First sound is the median on 8 cloud processor cores, with English text. The last three engines do not stream, so they finish a sentence first.

The sources add:

- **Pocket TTS on laptops:** [6.3× and 450 MB of memory][pt-quant] on a MacBook Air M4 processor. The 8-bit mode reaches 4.0× with 234 MB on an x86 server.
- **Pocket TTS in French:** Kyutai reports [4.7 errors][pt-344] for the current model. A developer found that the older model garbled [40% of replies of one or two words][pt-313]. The next model got [82% of single words right][pt-321].
- **Pokka Mini:** [28 ms, 40× and 637 to 845 MiB of memory][pk-bench] on an M4 Pro processor. Its [Rust core][pk-front] reads French text without GPL parts.
- **Kokoro and Paradee:** French needs eSpeak NG, which is [GPL-3.0][espeak]. Kokoro's card warns of ["weakness on short utterances"][kokoro-voices].
- **Piper:** it waits for the whole sentence, unless you first [split the voice into two files][pp-stream]. It has two more current French voices: [`mls`][pp-mls] (CC BY 4.0) and [`tom`][pp-tom] (AGPL-3.0).
- **tiny-voca-fr:** [18 MB][card-voca], Apache-2.0, 2.5 / 6.1 errors, one female and one male voice. It does not stream and needs eSpeak NG.
- **Phonon 40m French:** 2.4 / 5.5 errors, but its licence is [non-commercial][card-phonon].

I conclude:

- No ranking tells which voice a child likes. Someone must listen.
- The language model must write numbers as words. Hard sentences at least triple the errors for most engines.
- The server must join a very short reply to the next sentence.

## Rust and C interfaces

| Engine | Interface | Systems |
|---|---|---|
| [transcribe.cpp][tc-readme] | Crate `transcribe-cpp` 0.6.0 and a C header that [may change before 1.0][tc-h]. MIT. Needs CMake and C++ | Windows, macOS, Linux, [iOS][tc-swift]. No Android build |
| [sherpa-onnx][so-readme] | Crate `sherpa-onnx` 2.0.4 and a C interface. Apache-2.0 | [Windows, macOS, Linux, iOS, Android][so-build] |
| [TinyASR][ta-readme] | Crate `tinyasr` 0.1.0 without dependencies, and a [C header][ta-h] | "Mobile, desktop, and browser" |
| [Pocket TTS][pt-rust] | Kyutai's Rust program (command line or HTTP), built on a fork of the crate [`ptts`][ptts] | Program: Windows, macOS, Linux. Crate: also iOS, Android |
| [Pokka][pk-rust] | Rust crate, from Git only | Windows, macOS, Linux |
| [Piper][pp-lib] | C library `libpiper`, or sherpa-onnx | Windows, macOS, Linux |

sherpa-onnx also [packages Cohere Nano][so-asr], but its Pocket TTS package is [English only][so-tts].

## May Mayoli redistribute them?

This is my reading, not legal advice. Tickets [8][t8] and [11][t11] decide.

| Licence | Items | Condition |
|---|---|---|
| Apache-2.0, MIT, [OpenMDW-1.1][openmdw] | Cohere, Whisper, Voxtral, Nemotron, Pokka, Kokoro, Paradee, transcribe.cpp, sherpa-onnx | Keep the licence text |
| CC0 | Recording of `estelle` | None |
| CC BY 4.0 | Parakeet, Pocket TTS model, SIWIS voices, sound decoder in Pokka | Give credit |
| CC BY-SA 4.0 | Piper `upmc` | Give credit, share changes under the same licence |
| GPL-3.0 | TinyASR and its models, Piper code | Provide the source |
| OpenRAIL-M | Supertonic 3 | [Pass on its limits of use][super-lic] |
| Non-commercial | Phonon 40m French, older Piper `siwis` and `upmc` | Avoid |

Kyutai's card also [lists prohibited uses][card-pt-use] for Pocket TTS.

**Piper trap:** the [older `siwis` and `upmc`][pp-old] come from a base voice whose licence [excludes commercial use][pp-lic]. Piper retrained both in November 2026. Copies from before that date [do not qualify][pp-com]. The [sherpa-onnx packages][so-tts] date from December 2025.

## One step ahead: a phone as server

### Engines on phones

- **Parakeet v3:** [9.5 to 15.6×, with about 770 MB of memory][card-lrt-v3], on a Galaxy S24 Ultra processor. Voz, a version with a restricted licence, reaches [37 to 43×][card-voz] on two mid-range Nothing phones, and 445× on an iPhone 17 Pro.
- **TinyASR:** [48×][ta-readme] on a Galaxy Z Fold7.
- **Cohere Nano:** sherpa-onnx runs it on both systems. The [Core ML version][card-fluid] includes French. The [LiteRT file][card-lrt-nano] is set to English.
- **Pocket TTS:** a [122 MB French file with `estelle`][card-lrt-pt] exists for Android and iOS. It claims 45 to 60 ms to the first sound, on an unnamed device.
- **hex:** Whisper small needed [7.9 s for 12.7 s of speech][hex-bench] on a OnePlus 12. Its tests hold no French.

I found no speed for French synthesis on a mid-range phone.

### Work in the background

| System | Rule |
|---|---|
| iOS | A background app is [normally suspended][ios-modes]. No background mode covers a local server. |
| iOS | A suspended app [runs no code][ios-tn], so it cannot answer a connection. |
| iOS | Bluetooth LE can wake an app for [about 10 s][ios-ble]. |
| iOS | A long task [starts on the screen, after a person's action][ios-cont], and that person can cancel it. |
| iOS | A background app [cannot use the graphics chip][ios-metal] through Metal. |
| Android | A visible service of type [`connectedDevice`][and-types] can keep running for a device on the network. |
| Android | That service normally [cannot start from the background][and-start]. |
| Android | In deep sleep (Doze), the network [stops unless the user exempts the app][and-doze]. |
| Android | From Android 17, the app needs a permission to [accept local connections][and-net]. |

The Apple forum thread in the ticket asked for a human check, so I used Apple's documentation.

I conclude that an Android phone can host the server. An iPhone can host it only while the app is open on the screen.

### Choices that would make this hard later

1. A robot that needs a permanent connection to the server. It must treat an absent server as normal and reconnect. This concerns tickets [17][t17] and [19][t19].
2. Engine calls spread through the server. Put them behind one interface, because transcribe.cpp has no Android build.
3. An engine that needs Python or a graphics chip.
4. Models that need more than about 1 GB of memory.
5. A voice that Mayoli may not redistribute.

## Open questions

1. How many words do these engines miss with French children aged 9 to 12, through the robot's microphone? This needs a small set of recordings, with consent. No ticket covers it.
2. How fast are the engines on Windows? I found no measurement there.
3. Does sherpa-onnx load the retrained Piper voices?
4. How accurate is TinyASR's live text in French?
5. After V1, how does a robot reach an iPhone whose app is suspended?

[t5]: https://github.com/creolabshq/mayoli/issues/5
[t8]: https://github.com/creolabshq/mayoli/issues/8
[t11]: https://github.com/creolabshq/mayoli/issues/11
[t14]: https://github.com/creolabshq/mayoli/issues/14
[t17]: https://github.com/creolabshq/mayoli/issues/17
[t19]: https://github.com/creolabshq/mayoli/issues/19
[tc-readme]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/README.md
[tc-swift]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/bindings/swift/Package.swift
[tc-h]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/include/transcribe.h#L50-L51
[tc-nano]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/cohere-transcribe-2.0-nano.md
[tc-v2]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/cohere-v2.md
[tc-2b]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/cohere-transcribe-2.0.md
[tc-ultra]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/parakeet-ultra.md
[tc-v3]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/parakeet-tdt-0.6b-v3.md
[tc-parakeet]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/parakeet.md
[tc-turbo]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/whisper-large-v3-turbo.md
[tc-small]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/whisper-small.md
[tc-nemo]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/docs/models/nemotron-3.5-asr-streaming-0.6b.md
[tc-vox]: https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/catalog/voxtral-mini-4b-realtime-2602.json
[card-nano]: https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano/blob/d99838e261282b5198596c33d7a106ca66230ff0/README.md
[card-2b]: https://huggingface.co/CohereLabs/cohere-transcribe-2.0/blob/e7a14c47621a0b2f905fe22e42f601ac0e218201/README.md
[card-ultra]: https://huggingface.co/moondream/parakeet-ultra/blob/73175eb7aeb0d82f1e2a6b53b3aabc10a90bcd0b/README.md
[card-v3]: https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3/blob/541d1f99c6b0c3cd0b11a95167540bb8edefd82b/README.md
[card-turbo]: https://huggingface.co/openai/whisper-large-v3-turbo/blob/41f01f3fe87f28c78e2fbf8b568835947dd65ed9/README.md
[card-small]: https://huggingface.co/openai/whisper-small/blob/973afd24965f72e36ca33b3055d56a652f456b4d/README.md
[card-nemo]: https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b/blob/ea30d66debe3740a08b573244286791d423d6b3e/README.md
[card-vox]: https://huggingface.co/mistralai/Voxtral-Mini-4B-Realtime-2602/blob/8160ae27f7475eb76809dc4ac296817a05fc60e8/README.md
[card-kstt]: https://huggingface.co/kyutai/stt-1b-en_fr/blob/1c34c6b4f7e9299bb61985f145052ff131005dde/README.md
[ta-readme]: https://github.com/dkaraush/tinyasr/blob/39021c5372df3d311c9968583c60331e03ab097b/README.md
[ta-h]: https://github.com/dkaraush/tinyasr/blob/39021c5372df3d311c9968583c60331e03ab097b/include/tinyasr.h
[ta-bench]: https://dkaraush.github.io/tinyasr/benchmark.html
[so-readme]: https://github.com/k2-fsa/sherpa-onnx/blob/ad851e937bf70b2f8fa6eb6d94aa52c1989d86e4/README.md
[so-build]: https://github.com/k2-fsa/sherpa-onnx/blob/ad851e937bf70b2f8fa6eb6d94aa52c1989d86e4/sherpa-onnx/rust/sherpa-onnx-sys/build.rs
[so-sim]: https://github.com/k2-fsa/sherpa-onnx/blob/ad851e937bf70b2f8fa6eb6d94aa52c1989d86e4/rust-api-examples/examples/parakeet_tdt_simulate_streaming_microphone.rs
[so-asr]: https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models
[so-tts]: https://github.com/k2-fsa/sherpa-onnx/releases/tag/tts-models
[taln]: https://hal.science/hal-05708377v1
[medin]: https://arxiv.org/abs/2503.04710
[jasmin]: https://arxiv.org/abs/2605.28833
[labbe]: https://aclanthology.org/2025.jeptalnrecital-iaedu.2.pdf
[lb]: https://huggingface.co/spaces/hf-audio/open_tts_leaderboard?version=1.11.1&languages=fr
[lb-method]: https://github.com/huggingface/open-tts-leaderboard/blob/0e95671b2a3fc57a45ce157331cdd8bbcfc069b9/README.md
[pt-readme]: https://github.com/kyutai-labs/pocket-tts/blob/796abfa0037a4172e9334566b3cfbf6df8eec240/README.md
[pt-quant]: https://github.com/kyutai-labs/pocket-tts/blob/796abfa0037a4172e9334566b3cfbf6df8eec240/docs/quantization.md
[pt-rust]: https://github.com/kyutai-labs/pocket-tts/blob/796abfa0037a4172e9334566b3cfbf6df8eec240/rust/README.md
[pt-313]: https://github.com/kyutai-labs/pocket-tts/issues/313
[pt-321]: https://github.com/kyutai-labs/pocket-tts/pull/321
[pt-344]: https://github.com/kyutai-labs/pocket-tts/pull/344
[ptts]: https://github.com/gradium-ai/xn-ptts/blob/7aa5545412374846a0e078f43daaaeb715fa638b/README.md
[card-pt]: https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/tree/0fc18535ef60b43603130f82832a2b6dbbe6b04b/languages/french
[card-pt-use]: https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/blob/0fc18535ef60b43603130f82832a2b6dbbe6b04b/README.md#prohibited-use
[card-voices]: https://huggingface.co/kyutai/tts-voices/blob/323332d33f997de8394f24a193e1a76df720e01a/README.md
[pk-readme]: https://github.com/bgub/pokka/blob/13eb32dabc2c258e466e2f7f9c36a4fe9d13f4f0/README.md
[pk-voice]: https://github.com/bgub/pokka/blob/13eb32dabc2c258e466e2f7f9c36a4fe9d13f4f0/docs/voice-attribution.md
[pk-bench]: https://github.com/bgub/pokka/blob/13eb32dabc2c258e466e2f7f9c36a4fe9d13f4f0/docs/benchmarks.md
[pk-front]: https://github.com/bgub/pokka/blob/13eb32dabc2c258e466e2f7f9c36a4fe9d13f4f0/docs/architecture.md
[pk-rust]: https://github.com/bgub/pokka/blob/13eb32dabc2c258e466e2f7f9c36a4fe9d13f4f0/rust/README.md
[pp-readme]: https://github.com/OHF-Voice/piper1-gpl/blob/cb32f9bd2cbb308aa01bb2c5503190654d22641d/README.md
[pp-lib]: https://github.com/OHF-Voice/piper1-gpl/blob/cb32f9bd2cbb308aa01bb2c5503190654d22641d/libpiper/README.md
[pp-stream]: https://github.com/OHF-Voice/piper1-gpl/blob/cb32f9bd2cbb308aa01bb2c5503190654d22641d/docs/STREAMING.md
[pp-lic]: https://github.com/OHF-Voice/piper1-gpl/blob/cb32f9bd2cbb308aa01bb2c5503190654d22641d/docs/LICENSING.md
[pp-com]: https://github.com/OHF-Voice/piper1-gpl/blob/cb32f9bd2cbb308aa01bb2c5503190654d22641d/docs/COMMERCIAL_USE.md
[pp-siwis]: https://huggingface.co/rhasspy/piper-voices/blob/97f2183611472245675bc257b5849a85ad0e853e/fr/fr_FR/siwis/medium/MODEL_CARD
[pp-upmc]: https://huggingface.co/rhasspy/piper-voices/blob/97f2183611472245675bc257b5849a85ad0e853e/fr/fr_FR/upmc/medium/MODEL_CARD
[pp-old]: https://huggingface.co/rhasspy/piper-voices/blob/e7229f7d33a10e145e109b886d661984201ac3c4/fr/fr_FR/siwis/medium/MODEL_CARD
[pp-mls]: https://huggingface.co/rhasspy/piper-voices/blob/97f2183611472245675bc257b5849a85ad0e853e/fr/fr_FR/mls/medium/MODEL_CARD
[pp-tom]: https://huggingface.co/rhasspy/piper-voices/blob/97f2183611472245675bc257b5849a85ad0e853e/fr/fr_FR/tom/medium/MODEL_CARD
[espeak]: https://github.com/espeak-ng/espeak-ng/blob/10da8e2886b576196784534e7baad2776406018a/COPYING
[card-kokoro]: https://huggingface.co/hexgrad/Kokoro-82M/blob/f3ff3571791e39611d31c381e3a41a3af07b4987/README.md
[kokoro-voices]: https://huggingface.co/hexgrad/Kokoro-82M/blob/f3ff3571791e39611d31c381e3a41a3af07b4987/VOICES.md
[card-paradee]: https://huggingface.co/sahilmahendrakar/Paradee-8M-v1.3/blob/b569f5efb789af5ba643a44af348427242ceb784/README.md
[card-super]: https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/README.md
[super-lic]: https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE
[openmdw]: https://openmdw.ai/license/1-1/
[super-repo]: https://github.com/supertone-oss-archive/supertonic
[card-voca]: https://huggingface.co/DanielSuncost/tiny-voca-fr/blob/d64bedcddfbe06f6d7f74f127fef29499a58e0c0/README.md
[card-phonon]: https://huggingface.co/gradium/phonon-40m-fr
[card-lrt-v3]: https://huggingface.co/litert-community/parakeet-tdt-0.6b-v3/blob/d4eae169c98e8e74706426bf2f81c5402fdf2ae6/README.md
[card-lrt-nano]: https://huggingface.co/litert-community/cohere-transcribe-2.0-nano/blob/c1dab14d136d7c2b2b4d27159eeacdee8a55911a/README.md
[card-lrt-pt]: https://huggingface.co/litert-community/pocket-tts/blob/00c866f2397788f514ab6bbcb931be22afc3b58f/README.md
[card-fluid]: https://huggingface.co/FluidInference/cohere-transcribe-2.0-nano-coreml/blob/e7abe35295a4d6e7cea3d8c81655f7223f10b31f/README.md
[card-voz]: https://huggingface.co/desert-ant-labs/voz/blob/0b54cb6d7d6bb348455c54aea46c0f32badbf018/README.md
[hex-bench]: https://github.com/anomalyco/hex/blob/b39767204ab35f83eedd8cc7ea58f3f65ef8c56e/android/benchmark/README.md
[ios-modes]: https://developer.apple.com/documentation/xcode/configuring-background-execution-modes
[ios-tn]: https://developer.apple.com/library/archive/technotes/tn2277/_index.html
[ios-ble]: https://developer.apple.com/library/archive/documentation/NetworkingInternetWeb/Conceptual/CoreBluetooth_concepts/CoreBluetoothBackgroundProcessingForIOSApps/PerformingTasksWhileYourAppIsInTheBackground.html
[ios-cont]: https://developer.apple.com/documentation/backgroundtasks/performing-long-running-tasks-on-ios-and-ipados
[ios-metal]: https://developer.apple.com/documentation/metal/preparing-your-metal-app-to-run-in-the-background
[and-types]: https://developer.android.com/develop/background-work/services/fgs/service-types
[and-start]: https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start
[and-doze]: https://developer.android.com/training/monitoring-device-state/doze-standby
[and-net]: https://developer.android.com/privacy-and-security/local-network-permission
