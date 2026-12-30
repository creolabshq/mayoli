#include "drivers.h"
#include <stdatomic.h>
#include <string.h>
#include "bsp/m5stack_core_s3.h"
#include "esp_lcd_panel_ops.h"
#include "esp_lcd_panel_io.h"
#include "nvs_flash.h"

#if CONFIG_BSP_ERROR_CHECK
#error "K151 requires BSP errors to be returned to the caller"
#endif

static i2c_master_dev_handle_t py32, si12t, touch;
static esp_lcd_panel_handle_t panel;
static esp_lcd_panel_io_handle_t lcd;
static atomic_bool delivered;
static DMA_ATTR uint16_t strip[20][BSP_LCD_H_RES];

static esp_err_t attach(uint8_t address, i2c_master_dev_handle_t *device) {
    i2c_device_config_t config = {.device_address = address, .scl_speed_hz = 100000};
    return i2c_master_bus_add_device(bsp_i2c_get_handle(), &config, device);
}

static esp_err_t read_reg(i2c_master_dev_handle_t device, uint8_t reg, uint8_t *value) {
    return i2c_master_transmit_receive(device, &reg, 1, value, 1, 15);
}

static esp_err_t write_reg(i2c_master_dev_handle_t device, uint8_t reg, uint8_t value) {
    return i2c_master_transmit(device, (uint8_t[]){reg, value}, 2, 15);
}

static esp_err_t vm_bit(uint8_t reg, bool high) {
    uint8_t value;
    CHECK(read_reg(py32, reg, &value));
    CHECK(write_reg(py32, reg, (value & 0xfe) | high));
    CHECK(read_reg(py32, reg, &value));
    return (value & 1) == high ? ESP_OK : ESP_ERR_INVALID_RESPONSE;
}

esp_err_t k151_motor_power(bool enabled) {
    return vm_bit(0x05, enabled);
}

static esp_err_t power_init(void) {
    CHECK(bsp_i2c_init());
    CHECK(attach(0x6f, &py32));
    for (int attempt = 0; attempt < 6; ++attempt) {
        uint8_t version;
        vTaskDelay(pdMS_TO_TICKS(200));
        if (read_reg(py32, 0x02, &version) == ESP_OK && version && version != 0xff) {
            CHECK(k151_motor_power(false));
            CHECK(vm_bit(0x03, true));
            CHECK(vm_bit(0x0b, false));
            CHECK(vm_bit(0x09, true));
            CHECK(i2c_master_probe(bsp_i2c_get_handle(), 0x34, 20));
            return bsp_io_expander_init() ? ESP_OK : ESP_FAIL;
        }
    }
    return ESP_ERR_TIMEOUT;
}

static bool color_done(esp_lcd_panel_io_handle_t io, esp_lcd_panel_io_event_data_t *event, void *ctx) {
    atomic_store(&delivered, true);
    return false;
}

esp_err_t k151_screen_init(void) {
    CHECK(bsp_feature_enable(BSP_FEATURE_TOUCH, true));
    CHECK(attach(0x38, &touch));
    vTaskDelay(pdMS_TO_TICKS(300));
    CHECK(write_reg(touch, 0, 0));
    uint8_t id;
    CHECK(read_reg(touch, 0xa6, &id));
    if (id != 0x10 && id != 0x12) return ESP_ERR_NOT_SUPPORTED;
    ESP_LOGI("k151", "FT6336U=%02x ILI9342%c", id, id == 0x10 ? 'C' : 'E');
    const bsp_display_config_t config = {.max_transfer_sz = sizeof strip};
    bsp_lcd_handles_t handles = {0};
    CHECK(bsp_display_new_with_handles(&config, &handles));
    panel = handles.panel;
    lcd = handles.io;
    const esp_lcd_panel_io_callbacks_t callbacks = {.on_color_trans_done = color_done};
    CHECK(esp_lcd_panel_io_register_event_callbacks(lcd, &callbacks, NULL));
    CHECK(esp_lcd_panel_disp_on_off(panel, true));
    return bsp_display_backlight_on();
}

esp_err_t k151_show_row(int y, const uint16_t *row) {
    if (y < 0 || y >= BSP_LCD_V_RES) return ESP_ERR_INVALID_ARG;
    memcpy(strip[y % 20], row, sizeof strip[0]);
    if (y % 20 != 19) return ESP_OK;
    atomic_store(&delivered, false);
    CHECK(esp_lcd_panel_draw_bitmap(panel, 0, y - 19, BSP_LCD_H_RES, y + 1, strip));
    CHECK(esp_lcd_panel_io_tx_param(lcd, -1, NULL, 0));
    return atomic_load(&delivered) ? ESP_OK : ESP_ERR_INVALID_RESPONSE;
}

esp_err_t k151_controls(bool *head, bool *withdraw) {
    uint8_t fingers, zones;
    CHECK(read_reg(touch, 0x02, &fingers));
    *withdraw = (fingers & 0x0f) != 0;
    if (*withdraw) {
        *head = false;
        return ESP_OK;
    }
    CHECK(read_reg(si12t, 0x10, &zones));
    *head = (zones & 0x3f) != 0;
    return ESP_OK;
}

esp_err_t k151_init(bool *reduced) {
    CHECK(power_init());
    CHECK(attach(0x68, &si12t));
    for (int reg = 0x0a; reg <= 0x0f; ++reg) CHECK(write_reg(si12t, reg, 0));
    CHECK(write_reg(si12t, 0x09, 0x0f));
    CHECK(write_reg(si12t, 0x09, 0x07));
    CHECK(write_reg(si12t, 0x08, 0x22));
    for (int reg = 2; reg <= 6; ++reg) CHECK(write_reg(si12t, reg, 0x33));

    CHECK(nvs_flash_init());
    nvs_handle_t settings;
    *reduced = true;
    esp_err_t status = nvs_open("mayoli", NVS_READONLY, &settings);
    if (status == ESP_ERR_NVS_NOT_FOUND) return ESP_OK;
    CHECK(status);
    uint8_t value;
    status = nvs_get_u8(settings, "reduce", &value);
    nvs_close(settings);
    if (status == ESP_ERR_NVS_NOT_FOUND) return ESP_OK;
    CHECK(status);
    *reduced = value != 0;
    return ESP_OK;
}

static esp_err_t save(const char *key, uint8_t value) {
    nvs_handle_t settings;
    CHECK(nvs_open("mayoli", NVS_READWRITE, &settings));
    esp_err_t status = nvs_set_u8(settings, key, value);
    if (status == ESP_OK) status = nvs_commit(settings);
    uint8_t stored;
    if (status == ESP_OK) status = nvs_get_u8(settings, key, &stored);
    if (status == ESP_OK && stored != value) status = ESP_ERR_INVALID_RESPONSE;
    nvs_close(settings);
    return status;
}

esp_err_t k151_revoke(void) {
    return save("voice_routes", 0);
}

esp_err_t k151_set_reduced(bool reduced) {
    return save("reduce", reduced);
}

esp_err_t k151_calibration(int32_t *yaw, int32_t *pitch) {
    nvs_handle_t servo;
    CHECK(nvs_open("servo", NVS_READONLY, &servo));
    esp_err_t status = nvs_get_i32(servo, "zero_pos_1", yaw);
    if (status == ESP_OK) status = nvs_get_i32(servo, "zero_pos_2", pitch);
    nvs_close(servo);
    return status;
}
