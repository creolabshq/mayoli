#include "drivers.h"
#include <stdatomic.h>
#include <stdlib.h>
#include "mbedtls/platform_util.h"
#include "bsp/m5stack_core_s3.h"
#include "esp_codec_dev_defaults.h"

enum { FRAMES = K151_I2S_FRAMES, DESCRIPTORS = K151_I2S_DESCRIPTORS, BLOCK = FRAMES * 2 * sizeof(int16_t) };
static i2s_chan_handle_t tx, rx;
static bool clock_on, rx_on, mic_pending, speaker_pending;
static atomic_bool playing;
static const audio_codec_if_t *speaker, *mic;
static atomic_uint rx_lost, tx_lost;
static void *buffers[DESCRIPTORS];
static atomic_uint seen;

static bool remember_buffer(i2s_chan_handle_t channel, i2s_event_data_t *event, void *ctx) {
    unsigned i = atomic_load(&seen);
    if (i < DESCRIPTORS && event->size == BLOCK) {
        for (unsigned j = 0; j < i; ++j) {
            if (buffers[j] == event->dma_buf) return false;
        }
        buffers[i] = event->dma_buf;
        atomic_store(&seen, i + 1);
    }
    return false;
}

static bool overflow(i2s_chan_handle_t channel, i2s_event_data_t *event, void *ctx) {
    if (channel == rx || atomic_load(&playing)) atomic_fetch_add((atomic_uint *)ctx, 1);
    return false;
}

uint32_t k151_rx_overruns(void) { return atomic_load(&rx_lost); }
uint32_t k151_tx_underruns(void) { return atomic_load(&tx_lost); }

static const audio_codec_ctrl_if_t *control(uint8_t addr) {
    audio_codec_i2c_cfg_t config = {
        .port = BSP_I2C_NUM, .addr = addr, .bus_handle = bsp_i2c_get_handle(),
    };
    return audio_codec_new_i2c_ctrl(&config);
}

esp_err_t k151_audio_init(void) {
    i2s_chan_config_t dma = I2S_CHANNEL_DEFAULT_CONFIG(CONFIG_BSP_I2S_NUM, I2S_ROLE_MASTER);
    dma.dma_frame_num = FRAMES;
    dma.dma_desc_num = DESCRIPTORS;
    dma.auto_clear_after_cb = true;
    CHECK(i2s_new_channel(&dma, &tx, &rx));
    const i2s_std_config_t bus = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(16000),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = BSP_I2S_MCLK, .bclk = BSP_I2S_SCLK, .ws = BSP_I2S_LCLK,
                     .dout = BSP_I2S_DOUT, .din = BSP_I2S_DSIN},
    };
    CHECK(i2s_channel_init_std_mode(tx, &bus));
    CHECK(i2s_channel_init_std_mode(rx, &bus));
    const i2s_event_callbacks_t output = {.on_send_q_ovf = overflow};
    const i2s_event_callbacks_t input = {.on_recv = remember_buffer, .on_recv_q_ovf = overflow};
    CHECK(i2s_channel_register_event_callback(tx, &output, &tx_lost));
    CHECK(i2s_channel_register_event_callback(rx, &input, &rx_lost));

    CHECK(bsp_feature_enable(BSP_FEATURE_SPEAKER, true));
    CHECK(bsp_feature_enable(BSP_FEATURE_MIC, true));
    aw88298_codec_cfg_t amp = {.ctrl_if = control(AW88298_CODEC_DEFAULT_ADDR),
                               .gpio_if = audio_codec_new_gpio(), .hw_gain.pa_gain = 15};
    es7210_codec_cfg_t adc = {.ctrl_if = control(ES7210_CODEC_DEFAULT_ADDR)};
    if (!amp.ctrl_if || !amp.gpio_if || !adc.ctrl_if) return ESP_ERR_NO_MEM;
    speaker = aw88298_codec_new(&amp);
    mic = es7210_codec_new(&adc);
    if (!speaker || !mic) return ESP_FAIL;
    esp_codec_dev_sample_info_t format = {.sample_rate = 16000, .channel = 2, .bits_per_sample = 16};
    CHECK(speaker->set_fs(speaker, &format));
    CHECK(speaker->set_vol(speaker, -24));
    CHECK(mic->set_fs(mic, &format));
    return mic->mute_mic(mic, true);
}

esp_err_t k151_audio_read(int16_t *pcm, uint16_t *peak) {
    int16_t block[FRAMES * 2];
    size_t read = 0;
    esp_err_t status = i2s_channel_read(rx, block, sizeof block, &read, 25);
    bool complete = status == ESP_OK && read == BLOCK;
    for (size_t i = 0; complete && i < FRAMES; ++i) {
        int16_t left = block[2 * i], right = block[2 * i + 1];
        pcm[i] = abs(left) >= INT16_MAX ? left : abs(right) >= INT16_MAX ? right : (left + right) / 2;
        int level = abs(pcm[i]);
        if (level > *peak) *peak = level;
    }
    mbedtls_platform_zeroize(block, sizeof block);
    if (!complete) {
        atomic_fetch_add(&rx_lost, 1);
        return ESP_FAIL;
    }
    return ESP_OK;
}

static esp_err_t discard_block(void) {
    int16_t pcm[FRAMES];
    uint16_t peak = 0;
    esp_err_t status = k151_audio_read(pcm, &peak);
    mbedtls_platform_zeroize(pcm, sizeof pcm);
    return status;
}

esp_err_t k151_audio_start(bool capture) {
    if (clock_on || rx_on || mic_pending || speaker_pending) return ESP_ERR_INVALID_STATE;
    static const uint8_t silence[BLOCK * DESCRIPTORS];
    size_t loaded;
    CHECK(i2s_channel_preload_data(tx, silence, sizeof silence, &loaded));
    if (loaded != sizeof silence) return ESP_FAIL;
    CHECK(i2s_channel_enable(tx));
    clock_on = true;
    atomic_store(&playing, !capture);
    if (!capture) {
        speaker_pending = true;
        return speaker->enable(speaker, true);
    }

    CHECK(i2s_channel_enable(rx));
    rx_on = true;
    for (unsigned i = 0; i < DESCRIPTORS && atomic_load(&seen) < DESCRIPTORS; ++i) {
        CHECK(discard_block());
    }
    if (atomic_load(&seen) != DESCRIPTORS) return ESP_FAIL;
    mic_pending = true;
    CHECK(mic->enable(mic, true));
    return mic->set_mic_gain(mic, 18);
}

esp_err_t k151_audio_unmute(void) {
    if (!rx_on || !mic_pending) return ESP_ERR_INVALID_STATE;
    return mic->mute_mic(mic, false);
}

esp_err_t k151_audio_write(const int16_t *pcm, size_t frames) {
    if (!atomic_load(&playing) || frames > FRAMES) return ESP_ERR_INVALID_ARG;
    int16_t stereo[FRAMES * 2] = {0};
    for (size_t i = 0; i < frames; ++i) stereo[2 * i] = stereo[2 * i + 1] = pcm[i];
    size_t written = 0;
    esp_err_t status = i2s_channel_write(tx, stereo, sizeof stereo, &written, 25);
    if (status != ESP_OK || written != BLOCK) {
        atomic_fetch_add(&tx_lost, 1);
        return ESP_FAIL;
    }
    return ESP_OK;
}

esp_err_t k151_audio_stop(void) {
    esp_err_t status = ESP_OK;
    if (rx_on) {
        esp_err_t stopped = i2s_channel_disable(rx);
        status |= stopped;
        if (stopped == ESP_OK) {
            rx_on = false;
            for (unsigned i = 0; i < atomic_load(&seen); ++i) mbedtls_platform_zeroize(buffers[i], BLOCK);
        }
    }
    if (mic_pending) {
        esp_err_t stopped = mic->mute_mic(mic, true);
        stopped |= mic->enable(mic, false);
        status |= stopped;
        mic_pending = stopped != ESP_OK;
    }
    atomic_store(&playing, false);
    if (clock_on) {
        esp_err_t stopped = i2s_channel_disable(tx);
        status |= stopped;
        if (stopped == ESP_OK) clock_on = false;
    }
    if (speaker_pending) {
        esp_err_t stopped = speaker->enable(speaker, false);
        status |= stopped;
        speaker_pending = stopped != ESP_OK;
    }
    return status;
}
