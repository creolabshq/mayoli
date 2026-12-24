# What StackChan K151 needs from Rust

Research for [ticket 3][t3]. We read the sources on 24 December 2026. We ran no test on a robot.

A link leads to the source of a statement. **Conclusion** marks our own reasoning. **Unknown** marks a fact that no primary source gives.

## Answer

- **Conclusion:** Rust can drive each part that V1 needs. Rust code exists for all of them.
- M5Stack changed the screen panel to ILI9342E [on 7 August 2026][docs]. The crates that we read support only the old ILI9342C. We found one Rust project with [both][f-lcd], Femto.
- For the head touch sensor, the light expander and the servos, we found Rust drivers only in Git, not on crates.io.
- **Unknown:** no primary source gives an angle, a speed or a force that is safe near a child's fingers.
- A reset of the ESP32-S3 [does not reset the base][f-reset]. **Conclusion:** the firmware must cut servo power at each start.
- **Conclusion:** a fuse that blocks flashing is unlikely. Read the fuses before the first write.
- Two Rust projects are close to K151: `stackchan-kai` on esp-hal and Femto on ESP-IDF.

## Parts that V1 uses

The ESP32-S3 has [16 MB of flash and 8 MB of quad PSRAM][docs]. All I2C parts share SDA G12 and SCL G11 ([code][c-config]). The AW9523B expander, I2C `0x58`, holds the reset and power-switch lines ([schematic 5][s-core]).

| Part | Component and bus | Pins | Power | Proof |
|---|---|---|---|---|
| Screen | ILI9342C or ILI9342E, 320×240, SPI mode 2, 40 MHz | MOSI G37, clock G36, select G3, data/command G35, reset AW9523B P1_1 | 3.3 V; backlight AXP2101 DLDO1 | [Code][c-panel], [schematics 1, 5][s-core] |
| Touch panel | FT6336U, I2C `0x38` | Reset AW9523B P0_0; interrupt P1_2, then G21 | 3.3 V | [Code][c-touch], [schematic 5][s-core] |
| Head touch | Si12T, three zones, I2C `0x68` | No interrupt pin | Base 3.3 V | [Code][c-si12t], [schematic][s-touch] |
| Microphones | Two, through ES7210, I2C `0x40` and I2S | MCLK G0, BCLK G34, WS G33, data G14 | AXP2101 ALDO2, 3.3 V | [Code][c-config], [schematic 4][s-core] |
| Speaker | AW88298, I2C `0x36` and I2S | Same clocks, data G13, reset AW9523B P0_2 | ALDO1, 1.8 V, and the system supply | [Code][u-amp], [schematic 4][s-core] |
| Lights | 12 WS2812C behind the PY32 expander, I2C `0x6F` | PY32 pin 13 | Base 5 V | [Code][c-expander], [schematic][s-touch] |
| Servos | Two SCS0009 on one serial line, 1 Mbaud | TX G6, RX G7 | 5 V, switched by PY32 pin 0 | [Code][c-servo], [schematic][s-power] |
| Battery level | AXP2101, I2C `0x34`, register `0xA4`, percent | None | Always on | [Code][c-battery] |
| Wi-Fi | Inside the ESP32-S3, 2.4 GHz only | None | 3.3 V | [Docs][docs] |

### Start order

The factory starts I2C, power, expander, touch and screen, [then the base][c-order]. **Conclusion:** keep this order, but cut servo power early.

1. Free the I2C bus. The PY32 can [hold it after a reset][f-recovery].
2. Set the [AXP2101 supplies][u-power]. Clear bits 0 to 4 of register `0x23`, as M5Unified does there. If not, a short voltage drop [can switch the robot off][f-uvp].
3. Reset the amplifier and the screen through the AW9523B. Turn on the base 5 V with [short pulses][g-precharge].
4. Find the PY32. The factory waits [up to 1.2 seconds][c-expander]. Turn off servo power.
5. Read the panel type from the touch controller. Send its start list, then turn on the backlight.
6. Start the [I2S clocks first][e-audio], then the ES7210 and the amplifier. The ES7210 may [not answer without the clock][k-audio].
7. Start Wi-Fi.

### Traps

- **Bus speed.** Use 100 kHz for I2C. [`stackchan-kai`][k-bus] and [Femto][f-bus] had errors at 400 kHz.
- **Address `0x68`** is the head touch sensor. The motion-sensor search in M5Unified [also tries it][u-imu].
- **G35** is also the SD card output, so do not use the SD card. **G0** is also the boot pin.
- **Audio clocks.** Speaker and microphones share them and need the same rate and frame size. To remove echo, the factory reads [four 16-bit slots and sends two 32-bit slots][c-patch]. **Conclusion:** V1 can stop playback during a press and use plain two-slot I2S.
- **Microphone off.** The ES7210 powers both microphones ([schematic 4][s-core]). Use the Espressif [stop sequence][a-stop], then stop I2S.
- **USB.** Both USB-C ports share their data lines ([schematic 2][s-core], [base][s-adapter]). Connect only one.

## Drivers

**Kai** is [`stackchan-kai`][k-readme], MIT or Apache-2.0, 22 December 2026. It marks its drivers as experimental. **Femto** is [a StackChan firmware][f-readme], MIT, 21 December 2026.

| Part | Crate | Rust in Git only | ESP-IDF C component | Vendor code to port |
|---|---|---|---|---|
| Old panel | [`mipidsi`][cr-mipidsi] 0.10.0, MIT, 2026-02-17 | Femto | [`m5stack_core_s3`][co-bsp] 4.1.0, Apache-2.0, 2026-09-02 | [M5GFX][g-lists], FreeBSD licence |
| New panel | None found | [Femto][f-lcd] | `m5stack_core_s3` | [Factory][c-elist], MIT |
| Touch panel | [`ft6336u-dd`][cr-ft] 0.2.0, MIT or Apache-2.0, 2026-09-23 | Kai 0.8.1, Femto | [`esp_lcd_touch_ft5x06`][co-ft] 1.1.1, Apache-2.0, 2026-08-12 | Not needed |
| Head touch | None found | Kai 0.5.1, Femto | None found | [Factory][c-si12t], MIT |
| Microphones | [`es7210`][cr-es] 0.1.0, MIT, 2026-04-28 | Kai 0.4.1 | [`esp_codec_dev`][co-codec] 1.6.2, Apache-2.0, 2026-07-23 | [M5Unified][u-mic], MIT |
| Speaker | Inside [`core-s3`][cr-cores3] 0.6.0, MIT, 2026-12-16 | Kai 0.4.1 | `esp_codec_dev` | [M5Unified][u-amp], MIT |
| Lights, servo power | None found | Kai 0.2.1, Femto | None found | [Factory][c-py32], MIT |
| Servos | [`rustypot`][cr-rusty] 1.16.0, Apache-2.0, 2026-11-26, but only for a computer | Kai 0.6.1, Femto, [`scs-servo`][scs-servo] 0.1.0 | None found | [FTServo][c-scscl], MIT; an older library was [GPL][i52] |
| Power, battery | [`axp2101-dd`][cr-axp] 0.3.1, MIT or Apache-2.0, 2026-09-23 | Kai 0.8.1, Femto | Supplies only, in `m5stack_core_s3` | [Factory][c-axp], MIT |
| AW9523B | [`embedded-aw9523`][cr-aw] 0.3.0, MIT, 2026-06-12 | Kai 0.6.1, Femto | [`esp_io_expander_aw9523`][co-aw] 1.0.0, Apache-2.0, 2026-04-13 | Not needed |

Both foundations cover the rest with crates under MIT or Apache-2.0.

| Need | esp-hal | ESP-IDF |
|---|---|---|
| Two-way I2S | [`esp-hal`][cr-hal] 1.3.0, 2026-12-08, [with slots][h-tdm], unstable API | [`esp-idf-hal`][cr-idfhal] 0.48.0, 2026-11-23, [with slots][i-tdm] |
| Wi-Fi | [`esp-radio`][cr-radio] 1.0.0-rc.0, 2026-12-10 | [`esp-idf-svc`][cr-idfsvc] 0.54.2, 2026-11-26 |

## Servos

**Control.** Yaw is ID 1 and pitch is ID 2 ([code][c-servo]). A command holds [a position, a time and a speed][c-write]. The factory sends one [every 20 ms][c-loop]. One step is 0.293° in the [datasheet][ds-servo] but [0.3125° in the factory code][c-write]. Measure it.

**Calibration.** With torque off, a person turns the head to the centre. The firmware [stores the raw position][c-zero]. The factory uses NVS `servo`, keys `zero_pos_1` and `zero_pos_2`, with defaults [460 and 620][c-servo]. Femto [reads the same keys][f-nvs].

**Switch off.** Send torque off, as the factory does [at rest][c-loop]. Then set PY32 pin 0 low to remove the 5 V.

**Noise.** The datasheet gives 65 dB at 30 cm. Femto [keeps the head still][f-still] while it listens and speaks.

**Safety near fingers.** The sources say:

- M5Stack recommends pitch [5° to 85°][docs] to protect the motor. The factory code allows [yaw ±128° and pitch 3° to 87°][c-servo].
- At 4.8 V the servo stalls at 1.89 kg·cm and turns 60° in 0.125 seconds. Its overload protection needs 2 seconds. It has no toy certification ([datasheet][ds-servo]).
- The factory [stall check][c-stall] covers pitch only.
- [EU][eu-toy] and [US][us-toy] toy rules require protection from moving parts. The parts that we read give no force limit. **Unknown:** if StackChan is legally a toy.

**Conclusion:** the stall force is about 6 N at 3 cm from the axis and 19 N at 1 cm. The servo can pinch. Its own protection is too slow for a finger.

**Proposal for the bench, not proven safe:**

- Yaw ±30° and pitch 15° to 60°, inside the limits of [`my-stackchan`][ms-limits]. At most 30° per second.
- Torque and servo power only during a movement. The head may then sag.
- Stop both axes on a stall, a touch or a stop request. Femto [releases a head that a hand holds][f-grab].
- Test a lower torque limit. A [memory table for this servo family][waveshare] puts it at address 16. It is permanent servo memory, so a flash restore does not undo it.

## Copy, restore and flash

Do this before you pair the robot with the phone app. [Pairing gives it your Wi-Fi password][docs], and a later copy would contain it.

1. Install [`esptool`][esptool-install] 5. On Linux, your account needs [access to the serial port][serial], usually through the `dialout` group.
2. Connect one USB-C cable. M5Stack [recommends the base port][docs]. Keep the head still, because a movement [can interrupt USB][i146] there.
3. Hold RST for three seconds until the light is green. Release it.
4. Read the chip, the flash size and the fuses. This writes nothing.

```sh
PORT=/dev/ttyACM0
esptool --port $PORT --after no-reset flash-id
esptool --port $PORT --after no-reset get-security-info
espefuse --port $PORT summary
```

Stop if a [fuse][espefuse-summary] differs from this table:

| Fuse | Value | Risk with another value |
|---|---|---|
| `SPI_BOOT_CRYPT_CNT` | `Disable` | [The flash is encrypted][fe] |
| `SECURE_BOOT_EN` | `False` | [Only signed firmware starts][sb] |
| `ENABLE_SECURITY_DOWNLOAD` | `False` | [The flash cannot be read][esptool-basic] |
| `DIS_DOWNLOAD_MODE`, `DIS_USB_SERIAL_JTAG`, `DIS_USB_SERIAL_JTAG_DOWNLOAD_MODE` | `False` | USB flashing is blocked |

5. Copy the flash twice. The checksums must match, and each file must have 16,777,216 bytes.

```sh
esptool --port $PORT --after no-reset read-flash 0 ALL factory-1.bin
esptool --port $PORT --after no-reset read-flash 0 ALL factory-2.bin
sha256sum factory-1.bin factory-2.bin
```

6. Restore once. **Risk: this replaces the whole flash.** Continue only with two matching copies and a firm cable.

```sh
esptool --port $PORT --after no-reset write-flash 0x0 factory-1.bin
esptool --port $PORT --after no-reset verify-flash 0x0 factory-1.bin
```

7. Press RST once. The factory firmware must start.

If a write stops early, the robot does not start. The boot loader inside the chip [still works][boot]: repeat steps 3 and 6. The last resort is the [official M5Burner image][docs], which may lose the servo calibration.

Never run an `espefuse burn-` command. [A burned fuse stays burned][espefuse].

Keep the copies and the fuse summary private. The factory firmware reads [a serial number][x-serial] and [a key][x-key] from fuses, and a flash copy does not contain them.

**Conclusion:** we expect no blocking fuse. The public [factory settings][c-sdk] use neither secure boot nor flash encryption, and M5Stack [supports Arduino and UiFlow2][docs]. The real fuses stay **unknown** until step 4.

**Flash a Rust build.** Kai [uses][k-flash] [`espflash`][cr-espflash] 4.7.0, MIT or Apache-2.0, 2026-10-29. It also [replaces the boot loader and the partition table][espflash-segments]. `my-botstack` writes only [the second app slot][b-flash] and keeps the factory app.

## Hardware revisions

M5Stack documents [one change][docs], the new panel. K151-R is [the same robot with a remote control][docs].

Read register `0xA6` of the touch controller. `0x10` is the old panel and `0x12` is the new one ([Espressif][e-rev], [factory][c-panel]). **Unknown:** if the label shows it.

## Rust projects to start from

Of these, only Femto supports the new panel.

| Project | Useful for | Limits |
|---|---|---|
| Kai, esp-hal 1.0 | All V1 parts, simulator, host tests | [Turns torque on and nods][k-nod] at start. [No unsolicited contributions][k-contrib] |
| Femto, ESP-IDF 5.5 | All V1 parts, both panels, simulator, host tests | Audio is [C++][f-audio] |
| [`my-stackchan`][ms-limits], esp-hal, Apache-2.0, 2026-10-12 | Strict servo limits, [torque release at start][ms-release] | No audio found |
| [`stackchan-rs`][srs], esp-hal 1.1, MIT or Apache-2.0, 2026-08-15 | Servos, expander | No microphone found |
| [`core-s3`][cr-cores3], esp-hal 1.3 | Main unit with speaker | No base |
| [`m5unified`][cr-m5u] 0.3.8, ESP-IDF, MIT or Apache-2.0, 2026-05-25 | Vendor C++ code, with servos | Locks [an older M5GFX][m5u-lock] |

**Conclusion:** take single drivers, not a whole firmware. V1 does not need the wake word or the camera of Kai and Femto.

## Parts that V1 does not use

- **Camera:** keep its reset, AW9523B P1_0, low. Leave ALDO3, BLDO1 and BLDO2 off. The factory [turns them on][c-axp]. **Unknown:** if a camera without power disturbs the I2C bus.
- **NFC:** it always has power ([schematic][s-touch]). Send it nothing. **Unknown:** its radio state after power-on.
- **Infrared light:** keep G5 low. **SD card:** keep G4 high and ALDO4 off. **Bluetooth:** do not start it.
- **Motion sensor, clock and light sensor:** leave them alone.

## Battery: 550 or 700 mAh

Use 550 mAh. The M5Stack README said 700 mAh until [29 April 2026][battery-commit]. The docs page said 700 mAh [in February][wb-feb] and 550 mAh [in April][wb-apr]. **Unknown:** if the cell changed or only the text.

The factory charges at [700 mA][c-axp]. **Conclusion:** use less until we read the cell label.

## Open questions for the bench

1. Which fuses, panel, labels and PY32 firmware does our robot have? M5GFX needs PY32 firmware [4 or later][g-fwmin].
2. Is the PSRAM 8 MB? It is [a separate chip][s-core], so `esptool` may not show it. ESP-IDF [prints it at start][idf-psram].
3. What are the real force, speed and noise of each axis? Where can a finger enter?
4. Which audio slot holds which microphone? Does the stop sequence silence both?
5. Does movement interrupt USB on the base port? [Two users report it][i146], and one robot also restarted. A reply blames the connector between head and base.

[t3]: https://github.com/creolabshq/mayoli/issues/3
[docs]: https://docs.m5stack.com/en/StackChan
[s-core]: https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/490/Sch_M5_CoreS3_v1.0.pdf
[s-power]: https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1205/SCH_Power.pdf
[s-touch]: https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1205/SCH_Touch.pdf
[s-adapter]: https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1205/SCH_Adapter.pdf
[ds-servo]: https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1205/SCS0009.pdf
[c-config]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/config.h#L8-L31
[c-panel]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L565-L622
[c-elist]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L38-L54
[c-touch]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L275-L326
[c-axp]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L96-L119
[c-battery]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/board/stackchan.cc#L185-L199
[c-order]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal.cpp#L23-L43
[c-expander]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_io_expander.cpp#L24-L67
[c-py32]: https://github.com/m5stack/StackChan/tree/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/drivers/PY32IOExpander_Class
[c-si12t]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/drivers/Si12T/Si12T.cpp#L212-L310
[c-servo]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L331-L361
[c-write]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L74-L87
[c-zero]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L126-L142
[c-stall]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L223-L318
[c-loop]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/stackchan/motion/servo.cpp#L38-L67
[c-scscl]: https://github.com/m5stack/StackChan/tree/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/drivers/FTServo_Arduino
[c-patch]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/patches/xiaozhi-esp32.patch#L838-L855
[c-sdk]: https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/sdkconfig.defaults
[u-power]: https://github.com/m5stack/M5Unified/blob/9aac9ffe76ad186583d9a155dc45bb98e551976c/src/utility/Power_Class.inl#L1013-L1045
[u-amp]: https://github.com/m5stack/M5Unified/blob/9aac9ffe76ad186583d9a155dc45bb98e551976c/src/M5Unified.inl#L595-L666
[u-mic]: https://github.com/m5stack/M5Unified/blob/9aac9ffe76ad186583d9a155dc45bb98e551976c/src/M5Unified.inl#L1078-L1135
[u-imu]: https://github.com/m5stack/M5Unified/blob/9aac9ffe76ad186583d9a155dc45bb98e551976c/src/utility/IMU_Class.inl#L78-L88
[g-lists]: https://github.com/m5stack/M5GFX/blob/7b6f7d104c910a924e679af249334c17f8d132c3/src/lgfx/v1/panel/Panel_ILI9342.hpp#L1-L108
[g-precharge]: https://github.com/m5stack/M5GFX/blob/7b6f7d104c910a924e679af249334c17f8d132c3/src/board_detect/m5/esp32s3_cores3.inl#L136-L198
[g-fwmin]: https://github.com/m5stack/M5GFX/blob/7b6f7d104c910a924e679af249334c17f8d132c3/src/board_detect/m5/generated/esp32s3_board_data.hpp#L699-L705
[e-rev]: https://github.com/espressif/esp-bsp/blob/850ee485e9b03c32bc2a2bbc433dbfe98c132a6d/bsp/m5stack_core_s3/src/bsp_display.c#L37-L109
[e-audio]: https://github.com/espressif/esp-bsp/blob/850ee485e9b03c32bc2a2bbc433dbfe98c132a6d/bsp/m5stack_core_s3/src/bsp_audio.c#L136-L162
[a-stop]: https://github.com/espressif/esp-adf/blob/6b0f9a49c1b0d5ce81c4546436a4f050f4a06fe1/components/esp_codec_dev/device/es7210/es7210.c#L313-L326
[x-serial]: https://github.com/78/xiaozhi-esp32/blob/49b4380b3faa0ceadd28a3e78aaf0f311c46c57e/main/ota.cc#L30-L47
[x-key]: https://github.com/78/xiaozhi-esp32/blob/49b4380b3faa0ceadd28a3e78aaf0f311c46c57e/main/ota.cc#L468-L494
[k-readme]: https://github.com/andymai/stackchan-kai/tree/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c
[k-contrib]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/README.md#L128-L140
[k-bus]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/src/board.rs#L136-L146
[k-nod]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/src/board.rs#L220-L240
[k-flash]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/justfile#L169-L170
[k-audio]: https://github.com/andymai/stackchan-kai/blob/0dde43e1a1b0dbc37067b0239e45a0f986b07f4c/crates/stackchan-firmware/src/audio.rs#L8-L21
[f-readme]: https://github.com/DiverOfDark/stackchan/tree/10d487de50f6512b24ce62953fe1f1ee6f70a110
[f-lcd]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/lcd.rs#L21-L55
[f-reset]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/board.rs#L33-L35
[f-bus]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/board.rs#L47-L48
[f-recovery]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/board.rs#L150-L184
[f-uvp]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/crates/femto-drivers/src/axp2101.rs#L166-L172
[f-nvs]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/motion.rs#L157-L167
[f-grab]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/src/motion.rs#L254-L291
[f-still]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/docs/PRD.md?plain=1#L132
[f-audio]: https://github.com/DiverOfDark/stackchan/blob/10d487de50f6512b24ce62953fe1f1ee6f70a110/firmware/components/femto_voice/audio_cores3.cpp#L23-L106
[ms-limits]: https://github.com/sabas0ba/my-stackchan/blob/f46ea910f361faf9f494f38faa7d1d2073633141/firmware/src/actuators.rs#L185
[ms-release]: https://github.com/sabas0ba/my-stackchan/blob/f46ea910f361faf9f494f38faa7d1d2073633141/firmware/src/actuators.rs#L88-L100
[srs]: https://github.com/ciniml/stackchan-rs/tree/fd5c590df68ce2d28a93aa68dd1a4fcd9313d513
[scs-servo]: https://github.com/ciniml/scs-servo-rs/tree/7111d42b9b5865200ecfa8e7355a7439ee4e7632
[b-flash]: https://github.com/fredericalix/my-botstack/blob/074a4523df41a2c0b0d44f1c3de762f8e545e397/firmware/flash.sh#L56-L92
[m5u-lock]: https://github.com/mfiumara/m5unified-rs/blob/7354a8edb222970a8076255ae3910a917bd21fbf/firmware/hello-display/components_esp32s3.lock#L6-L30
[h-tdm]: https://github.com/esp-rs/esp-hal/blob/7d67ff719af9d2b1cc31131898a4b76b110c7107/esp-hal/src/i2s/master/mod.rs#L1027-L1039
[i-tdm]: https://github.com/esp-rs/esp-idf-hal/blob/ad05da4c3ee9526c075ede17337db33d9a516bdc/esp-idf-hal/src/i2s/tdm.rs#L1068-L1094
[idf-psram]: https://github.com/espressif/esp-idf/blob/fff9895c82d744c7237be8847347bdd1b07c6643/components/esp_psram/system_layer/esp_psram.c#L233
[cr-mipidsi]: https://crates.io/crates/mipidsi/0.10.0
[cr-ft]: https://crates.io/crates/ft6336u-dd/0.2.0
[cr-es]: https://crates.io/crates/es7210/0.1.0
[cr-cores3]: https://crates.io/crates/core-s3/0.6.0
[cr-rusty]: https://crates.io/crates/rustypot/1.16.0
[cr-axp]: https://crates.io/crates/axp2101-dd/0.3.1
[cr-aw]: https://crates.io/crates/embedded-aw9523/0.3.0
[cr-m5u]: https://crates.io/crates/m5unified/0.3.8
[cr-espflash]: https://crates.io/crates/espflash/4.7.0
[cr-hal]: https://crates.io/crates/esp-hal/1.3.0
[cr-idfhal]: https://crates.io/crates/esp-idf-hal/0.48.0
[cr-radio]: https://crates.io/crates/esp-radio/1.0.0-rc.0
[cr-idfsvc]: https://crates.io/crates/esp-idf-svc/0.54.2
[co-bsp]: https://components.espressif.com/components/espressif/m5stack_core_s3/versions/4.1.0
[co-ft]: https://components.espressif.com/components/espressif/esp_lcd_touch_ft5x06/versions/1.1.1
[co-codec]: https://components.espressif.com/components/espressif/esp_codec_dev/versions/1.6.2
[co-aw]: https://components.espressif.com/components/espressif/esp_io_expander_aw9523/versions/1.0.0
[waveshare]: https://docs.waveshare.com/Memory_Map_Explanation/SC_Servo_Memory_Map_Explanation
[eu-toy]: https://www.legislation.gov.uk/eudr/2009/48/annex/II
[us-toy]: https://www.ecfr.gov/current/title-16/chapter-II/subchapter-C/part-1505
[espflash-segments]: https://github.com/esp-rs/espflash/blob/1ada950954af4556fb29ceb9f5b5edf11d7f2e8a/espflash/src/image_format/idf.rs#L725-L747
[serial]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/get-started/establish-serial-connection.html#adding-user-to-dialout-or-uucp-on-linux
[esptool-install]: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/installation.html
[esptool-basic]: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/esptool/basic-commands.html
[espefuse]: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/espefuse/index.html
[espefuse-summary]: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/espefuse/summary-cmd.html
[boot]: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/advanced-topics/boot-mode-selection.html
[fe]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/security/flash-encryption.html
[sb]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/security/secure-boot-v2.html
[i52]: https://github.com/m5stack/StackChan/issues/52
[i146]: https://github.com/m5stack/StackChan/issues/146
[battery-commit]: https://github.com/m5stack/StackChan/commit/51a06177f7a820762c63c845bb4fe2a563be3eb4
[wb-feb]: https://web.archive.org/web/20260210051245/https://docs.m5stack.com/en/StackChan
[wb-apr]: https://web.archive.org/web/20260424082043/https://docs.m5stack.com/en/StackChan
