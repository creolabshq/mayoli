#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"

esp_err_t k151_init(bool *reduced);
esp_err_t k151_screen_init(void);
esp_err_t k151_controls(bool *head, bool *screen);
esp_err_t k151_show_row(int y, const uint16_t *row);
esp_err_t k151_set_reduced(bool reduced);
esp_err_t k151_calibration(int32_t *yaw, int32_t *pitch);
esp_err_t k151_motor_power(bool enabled);

esp_err_t k151_vault_mount(const char *path);

esp_err_t k151_network_init(void);
esp_err_t k151_announce(const char *hostname);
esp_err_t k151_hotspot_open(const char *name, const char *password);
esp_err_t k151_hotspot_close(void);
esp_err_t k151_join(const char *ssid, const char *password);
uint32_t k151_address(void);
esp_err_t k151_scan_start(void);
esp_err_t k151_scan_stop(void);
esp_err_t k151_scans(uint32_t *count);

#define K151_I2S_FRAMES 160
#define K151_I2S_DESCRIPTORS 6
esp_err_t k151_audio_init(void);
esp_err_t k151_audio_start(bool capture);
esp_err_t k151_audio_unmute(void);
esp_err_t k151_audio_stop(void);
esp_err_t k151_audio_write(const int16_t *pcm, size_t frames);
esp_err_t k151_audio_read(int16_t *pcm, uint16_t *peak);
uint32_t k151_rx_overruns(void);
uint32_t k151_tx_underruns(void);
esp_err_t k151_positions(uint16_t *yaw, uint16_t *pitch);
esp_err_t k151_move(uint8_t id, uint16_t target, uint16_t origin);
