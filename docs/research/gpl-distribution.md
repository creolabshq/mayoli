# What may Mayoli ship under GPL-3.0?

Research for [#8](https://github.com/creolabshq/mayoli/issues/8). It feeds [#11](https://github.com/creolabshq/mayoli/issues/11) and [#12](https://github.com/creolabshq/mayoli/issues/12). All sources were read on 24 December 2026. This note prepares a decision. It is not legal advice.

## Conclusions

GPL-3.0 can stay. Creolabs owns all the code today, and [its own licence does not bind it](https://www.gnu.org/licenses/gpl-faq.html#DeveloperViolate). It may ship V1, as long as the firmware and the phone apps contain no GPL code from other people. The desktop app may contain such code.

Plain GPL-3.0 gives other people too few rights. They cannot share a built firmware, because nobody outside Espressif has the source code of the radio libraries. They cannot publish their version of the app on TestFlight, because its terms add limits that the GPL forbids.

A permission under section 7 removes both problems for Mayoli's own code. Creolabs can add it alone today. Once other people have contributed code, each of them must agree.

| Question | Answer | Confidence |
|---|---|---|
| ESP-IDF source code | Yes | High |
| Closed Wi-Fi, PHY and Bluetooth libraries | Creolabs may ship them. Others need a permission | High for the source problem. Medium that no exception solves it |
| `esp-hal` instead of ESP-IDF | Same closed libraries, same answer | High |
| ESP-SR | Not under plain GPL-3.0 | High |
| TestFlight | Yes for Creolabs as only owner. GPL code from others blocks it | Medium to high |
| Google Play test track | Same answer, smaller conflict | Medium |
| Signed updates | Yes. The signing key stays private. The owner of a robot sold with Mayoli must be able to install modified firmware | High |
| Speech models and voices | Include one only if anyone may copy, change and use it for any purpose. Otherwise the app downloads it | Medium to high |
| Box, darkline, Rune | Yes, with their notices | High |
| Faces, fonts, name, logo | Free licences for faces and fonts. Trademark rules for the name and logo | High |

## Options

| Option | Gain | Cost |
|---|---|---|
| **A.** GPL-3.0 with a section 7 permission. Contributors accept the same terms | Forks may ship firmware and apps too | A wider permission later needs every contributor |
| **B.** A, plus a contributor licence agreement (CLA) | Creolabs can change the licence alone later | Contributors must sign, and trust Creolabs |
| **C.** MPL-2.0, MIT or Apache-2.0 for firmware, apps and shared crates | No permission needed. [MPL-2.0 lets binaries use other terms](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-executable-form) | Others may build closed products on this code |
| **D.** Avoid the library or the channel | No licence change | I found no open Wi-Fi driver for the ESP32-S3. iPhone testers lose TestFlight |

I conclude that A is the smallest change that keeps copyleft. B helps only if Creolabs wants to change the licence alone.

The permission should name Espressif's libraries without source, the store terms, and ESP-SR only if #12 accepts it. minimeater and the Signal library, below, have texts to start from.

| Conflict | Does section 7 solve it? | Other ways to remove it |
|---|---|---|
| Radio libraries without source | Yes, for Mayoli's code | Option C |
| ESP-SR works only on Espressif chips | Yes, if named | Leave it out. [SpeexDSP](https://github.com/xiph/speexdsp/blob/7a158783df74efe7c2d1c6ee8363c1e695c71226/COPYING) is an open echo canceller, not tested here |
| TestFlight terms | Yes, for Mayoli's code | CLA and a second licence, [Ad Hoc builds](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/#ADPLA7.3) for a few known devices, or building from source |
| Google Play terms | Yes, for Mayoli's code | The same, or an APK on GitHub Releases |
| Only signed firmware runs | It could, but this is not needed | Keep USB flashing open, or give the owner a key |
| Model with use limits | No. The limit belongs to the model's owner | Another model, or a download by the family |

## Evidence

### Firmware

**Sources**

- ESP-IDF's own code is [Apache-2.0](https://github.com/espressif/esp-idf/blob/b30ad8bac20b2d768f14438f5ccce8fe98412223/docs/en/COPYRIGHT.rst), which is [compatible with GPLv3](https://www.gnu.org/licenses/license-list.html#apache2).
- The [Wi-Fi](https://github.com/espressif/esp32-wifi-lib/blob/5ac149878db2f1306790587d2a4a60e6fede218e/README.rst), [PHY](https://github.com/espressif/esp-phy-lib/blob/cecd9b993c353e8c14f8f48f28a9e8aa9ab6ae83/README.rst), [coexistence](https://github.com/espressif/esp-coex-lib/blob/992f1c482abcf824dcdfcc505d0550a750369696/README.md) and [Bluetooth](https://github.com/espressif/esp32c3-bt-lib/blob/0a08c4b32f3666003080b662a1a61794da24ff0f/README.md) libraries are binaries under Apache-2.0. Anyone may copy them.
- GPL-3.0 requires [the source of everything in the binary](https://www.gnu.org/licenses/gpl-3.0.html#section6), except ["System Libraries"](https://www.gnu.org/licenses/gpl-3.0.html#section1). These come with the operating system or the compiler.
- The FSF gives two signals. Its FAQ says that a library [does not qualify when you distribute it with the program](https://www.gnu.org/licenses/gpl-faq.html#WindowsRuntimeAndGPL). Its [2006 drafting notes](https://gplv3.fsf.org/gpl-rationale-2006-01-16.html) say that a more "low-level" library is more likely to qualify.
- In 2014, an older Espressif SDK was under GPL-3.0, and a user asked for the source of its libraries. Espressif answered that it is ["not able to open source our MAC, and the low level drivers"](https://github.com/espressif/ESP8266_RTOS_SDK/issues/1#issuecomment-67918495). It later [moved that SDK to MIT](https://github.com/espressif/ESP8266_RTOS_SDK/commit/97a53141a1f20af5c49777bec11b8a76cf9d01ae).
- `esp-radio`, from the `esp-hal` project, [depends on `esp-wifi-sys`](https://github.com/esp-rs/esp-hal/blob/5555f9a1f987a867dd3f19384c0c59b726d6b121/esp-radio/Cargo.toml), which [links the same archives](https://github.com/esp-rs/esp-wifi-sys/blob/86817c270ca5d63582fcf9b4d12935dcabcd7cca/esp-wifi-sys-esp32s3/build.rs).
- ESP-SR grants [use "on all ESPRESSIF SYSTEMS products"](https://github.com/espressif/esp-sr/blob/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/LICENSE) and ships [closed archives](https://github.com/espressif/esp-sr/tree/5233ce752c3f8391c7f0f87349402a5f4e82bbfc/lib/esp32s3). In another licence, the FSF calls such a limit [a fatal flaw](https://www.gnu.org/licenses/license-list.html#OculusRiftSDK). It says that every nonfree licence is [incompatible with the GPL](https://www.gnu.org/licenses/license-list.html#NonFreeSoftwareLicenses).
- The open driver esp32-open-mac [does not run on the ESP32-S3](https://github.com/esp32-open-mac/esp32-open-mac/blob/20ce43d595be914b4d3f553b28352bc07e003fa1/README.md).

**I conclude**

- Do not rely on the System Library exception. It is weaker with `esp-hal`, because a crate brings the archives, not an operating system.
- The simulator does not contain these libraries, so it has no conflict.

**Unknown:** no court, FSF or Espressif text settles the exception for these libraries.

### Phone apps

**Sources**

- [TestFlight](https://www.apple.com/legal/internet-services/itunes/testflight/us/terms.html): the tester gets a "non-sublicensable" licence "for a limited time", and may not modify, distribute or copy the app. The app's owner grants this licence.
- [Apple's developer agreement, 5.1](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/#ADPLA5.1): the developer warrants that its licences do not conflict with Apple's terms.
- The FSF calls Apple's store rules ["further restrictions"](https://www.fsf.org/blogs/licensing/more-about-the-app-store-gpl-enforcement) under every GPL version (2010). After its own complaint, [Apple removed the app](https://www.fsf.org/blogs/licensing/vlc-enforcement).
- An [FSF blog post of 2012](https://www.fsf.org/blogs/licensing/left-wondering-why-vlc-relicensed-some-code-to-lgpl) calls Google Play's terms "incompatible with any copyleft license if the project has many copyright holders".
- [Google's developer agreement, 5.3](https://play.google/intl/en_us/developer-distribution-agreement.html) accepts the developer's own licence, but wins in a conflict. [Google's user terms](https://play.google.com/intl/en_us/about/play-terms/index.html) forbid redistribution "except as expressly authorized". They also forbid changes.

**I conclude**

- A copyright owner may [use several licences for the same code](https://www.gnu.org/licenses/gpl-faq.html#ReleaseUnderGPLAndNF). So the store build follows the store terms, and the source stays under GPL-3.0.
- One GPL library from another owner blocks the app. After V1, a GPL speech engine in a phone server would do this.

**Unknown:** I found no FSF text about TestFlight itself.

**Good to know:** TestFlight refuses children under 13. If an app is "primarily intended for children", [testers must be adults](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/#ADPLA7.4). From 2027, certified Android devices worldwide expect apps from [a verified developer](https://developer.android.com/developer-verification/guides), also outside Google Play. A [limited account](https://developer.android.com/developer-verification/guides/limited-distribution) covers 50 devices.

### Additional permission

**Sources**

- Section 7 lets an owner [add exceptions](https://www.gnu.org/licenses/gpl-3.0.html#section7). If they cover only part of a program, the whole stays under plain GPL-3.0.
- The FSF has [a ready text](https://www.gnu.org/licenses/gpl-faq.html#GPLIncompatibleLibs). Only the copyright holders can grant it. People who change the program may leave it out of their own version.
- On GitHub, a contribution arrives [under the licence that the repository states](https://docs.github.com/en/site-policy/github-terms/github-terms-of-service#6-contributions-under-repository-license), unless a separate agreement exists.

**I conclude**

- Every owner of GPL code in the firmware or a phone app must agree.
- If the permission comes first, later contributions carry it (medium to high). The contribution guide should say so and ask for a sign-off (DCO).
- The README should [mention the closed libraries](https://www.gnu.org/licenses/gpl-faq.html#FSWithNFLibs), as the FSF asks.
- A `LICENSE` file alone [is not a clear statement](https://www.gnu.org/licenses/gpl-faq.html#LicenseCopyOnly). The repository has no copyright notice and does not say "GPL-3.0-only" or "or-later".

### Signed updates

**Sources**

- Section 6 requires ["Installation Information"](https://www.gnu.org/licenses/gpl-3.0.html#section6) when a consumer product changes hands, for good or for a fixed term, with the program.
- The [FSF's 2007 drafting notes](https://gplv3.fsf.org/gpl3-dd3-rationale.pdf) name sales, long-term leases and installment purchases. The information "need not consist of cryptographic keys". Modified firmware must not run "only in a disabled fashion".
- A signing key is due [only when the hardware checks the signature](https://www.gnu.org/licenses/gpl-faq.html#GiveUpKeys). [Lending a device to a friend](https://www.gnu.org/licenses/gpl-faq.html#LaptopLoan) does not count.
- The ESP32-S3 can [check updates without hardware Secure Boot](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/security/secure-boot-v2.html#signed-app-verification-without-hardware-secure-boot).

**I conclude**

| Case | Must the owner be able to install modified firmware? |
|---|---|
| A family buys a robot and installs Mayoli | No (medium to high) |
| Someone sells or gives a robot with Mayoli on it | Yes (high) |
| Creolabs lends a robot to a tester | Probably not (medium) |

The rule binds other sellers from the start. It binds Creolabs only when the firmware contains GPL code from others.

One design fits all cases. Check the signature of updates that arrive over the network. Keep USB flashing open and documented. Let modified robots pair. Do not enable hardware Secure Boot, or leave the owner one of its three key slots.

### Speech models and voices

**Sources**

- Code in one executable is [one program](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation). Programs that talk through pipes or sockets are normally separate. An "aggregate" may hold separate works under other licences.
- [CC0](https://www.gnu.org/licenses/license-list.html#CC0), [CC BY 4.0](https://www.gnu.org/licenses/license-list.html#ccby) and [CC BY-SA 4.0](https://www.gnu.org/licenses/license-list.html#ccbysa) are compatible with GPLv3. [Non-commercial](https://www.gnu.org/licenses/license-list.html#CC-BY-NC), [RAIL](https://www.gnu.org/licenses/license-list.html#RAIL) and [Llama](https://www.gnu.org/licenses/license-list.html#Llama) licences are not free.

**I conclude**

| Licence of the model or voice | Include it? |
|---|---|
| MIT, Apache-2.0, BSD, CC0, CC BY 4.0, CC BY-SA 4.0, GPL-3.0 | Yes, in a separate file, with its notice |
| Non-commercial, limited uses, terms to accept, no right to copy, or no licence | No. The app downloads it from its publisher and shows the terms |

- GPL-3.0 may allow a nonfree model beside the app, but then nobody can share the installer freely (medium).
- A download does not remove the limits for the family.
- An engine is code. If the server [links it, in any way](https://www.gnu.org/licenses/gpl-faq.html#GPLStaticVsDynamic), its licence must be compatible with GPL-3.0.

**Unknown:** whether a GPL voice needs its training data as "source". The FSF [was still writing its criteria](https://www.fsf.org/news/fsf-is-working-on-freedom-in-machine-learning-applications) in 2024.

### Reuse

| Source | Licence read | Condition |
|---|---|---|
| Box | [AGPL-3.0](https://github.com/creolabshq/box/blob/d8eac6476b9bb9a5110f79258d6f708c73b95522/LICENSE) | Creolabs relicenses its own code. Fonts, icons and [assets adapted from Rune](https://github.com/creolabshq/box/blob/d8eac6476b9bb9a5110f79258d6f708c73b95522/resources/brand/README.md) keep their licences |
| darkline | [MIT or Apache-2.0](https://github.com/anomalyco/darkline/blob/cfb2ce39fa9278f567c508d6320617edb2903108/README.md#license), at our choice | Keep the notice. Check vendored code, fonts and models separately |
| Rune | [MIT](https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/LICENSE) | Ship its [third-party notices](https://github.com/anomalyco/rune/blob/fe9b5cfd5409a32d66958d3ecad4645197ae2c75/THIRD_PARTY_NOTICES.md) |

AGPL files may also [stay AGPL beside GPL files](https://www.gnu.org/licenses/gpl-3.0.html#section13). Then the AGPL network rule applies to the combination. Mayoli's GPL code cannot enter darkline or Rune, unless its owners relicense it.

### Faces, illustrations, fonts, name and logo

**Sources**

- CC BY-SA 4.0 works [can enter a GPLv3 program](https://creativecommons.org/compatible-licenses/), not the reverse. The result is under [version 3 only](https://www.gnu.org/licenses/license-list.html#ccbysa). CC licences [grant no trademark rights](https://creativecommons.org/licenses/by-sa/4.0/legalcode.en#s2b2) and [forbid added terms](https://creativecommons.org/licenses/by-sa/4.0/legalcode.en#s2a5C_no_restrictions).
- OFL fonts [can ship inside software](https://openfontlicense.org/open-font-license-official-text/). A converted font counts as modified and loses any reserved name.
- [Section 7(e)](https://www.gnu.org/licenses/gpl-3.0.html#section7) lets an owner refuse trademark rights. Anyone may remove other added limits.

**I conclude**

| Part | Licence |
|---|---|
| Faces in the firmware and the parent app | GPL-3.0 with the same permission, or CC BY-SA 4.0. "All rights reserved" would stop others from sharing the firmware |
| Other illustrations | CC BY-SA 4.0 |
| Fonts | OFL 1.1 |
| Name and logo | No trademark licence. Say so under 7(e) and in a short policy. Forks need another name and icon |

If a build contains the logo, its file also needs a licence to copy (medium). CC art from other people meets the TestFlight conflict too (medium).

### What other projects do

| Project | What its documents say |
|---|---|
| [ESPHome](https://github.com/esphome/esphome/blob/556151ef35eaaee15a13f28c41b7773c17121deb/LICENSE), [Tasmota](https://github.com/arendst/Tasmota/blob/898ae4bb2a14f6a113ece9fbade9f04629fe40a1/README.md), [Meshtastic](https://github.com/meshtastic/firmware/blob/c1a78cef2c6372faf3286a906119ff7b1aebd89e/README.md) | GPL firmware. I found no permission for the closed libraries |
| [minimeater](https://github.com/NathanHowell/minimeater/blob/87c100bc9f401584517c1cda7fc5c3424205ace0/LICENSE), [airplay-esp32](https://github.com/rbouteiller/airplay-esp32/blob/35be6fcb58f7224a50b9f8500482fa8a2a989307/LICENSE-EXCEPTION) | Section 7 permission for them. minimeater names `esp-radio` |
| [robo-cat-ears-watch](https://github.com/junderdo/robo-cat-ears-watch/blob/d2f7115b632677f438fc3bf1f7483d876578bb1c/LICENSE-EXCEPTION) | Same, and it also names ESP-SR |
| [KodeOS](https://github.com/kodediy/KodeOS/blob/b815ee2641bf9fbe542cb136e15572c9e2a3c9f6/NOTICE.md) | GPL code, CC BY-SA character art, OFL fonts, names reserved under 7(e) |
| [Nextcloud iOS](https://github.com/nextcloud/ios/blob/28437d9a2a0c2e24ca914ba7d587dfe965074b9a/COPYING.iOS), [iSH](https://github.com/ish-app/ish/blob/35bf43d137364ebbbc155be7d1d7aa980b49333d/LICENSE.IOS) | The owners promise not to act on the App Store conflict |
| [Signal protocol library](https://github.com/signalapp/libsignal-protocol-c/blob/3a83a4f4ed2302ff6e68ab569c88793b50c22d28/README.md) | Permission for App Store binaries under MPL-2.0 |
| [Mastodon iOS](https://github.com/mastodon/mastodon-ios/blob/6891b7dfeced1dfca5161ed918dd48210a059dc4/README.md) | GPL-3.0, a second licence for Apple, and a CLA. Forks need another name and icon |

## Open questions

- Is "Mayoli" free to use and register as a trademark? Not researched.
- Can `esp-hal` check signed updates as ESP-IDF does? Not verified.
- Does local law change these answers? Ask a lawyer before any robot sale or store release.

## Dates of the terms

| Document | Date on the page |
|---|---|
| Apple Developer Program License Agreement | 29 October 2026 |
| TestFlight Terms of Service | 21 June 2023 |
| Google Play developer agreement | 15 September 2025 |
| Google Play Terms of Service (US) | 17 November 2026 |
| Android verification guides | 30 November and 1 December 2026 |
| GitHub Terms of Service | 27 April 2026 |
| GPL FAQ | 13 January 2026 |
| FSF licence list, read in [an archived copy](https://web.archive.org/web/20261223022423/https://www.gnu.org/licenses/license-list.html) | 22 April 2026 |
