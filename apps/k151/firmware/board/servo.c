#include "drivers.h"
#include "driver/uart.h"

static esp_err_t exchange(uint8_t *request, size_t size, uint8_t *reply, size_t expected) {
    uint8_t checksum = 0;
    for (size_t i = 2; i < size - 1; ++i) checksum += request[i];
    request[size - 1] = ~checksum;
    CHECK(uart_flush_input(UART_NUM_1));
    if (uart_write_bytes(UART_NUM_1, request, size) != size) return ESP_FAIL;
    if (uart_read_bytes(UART_NUM_1, reply, expected, pdMS_TO_TICKS(10)) != expected)
        return ESP_ERR_TIMEOUT;
    if (reply[0] != 0xff || reply[1] != 0xff || reply[2] != request[2] ||
        reply[3] != expected - 4 || reply[4] != 0) return ESP_ERR_INVALID_RESPONSE;
    checksum = 0;
    for (size_t i = 2; i < expected; ++i) checksum += reply[i];
    return checksum == 0xff ? ESP_OK : ESP_ERR_INVALID_CRC;
}

static uint16_t word(const uint8_t *data) {
    return ((uint16_t)data[0] << 8) | data[1];
}

static esp_err_t position(uint8_t id, uint16_t *value) {
    uint8_t read[] = {0xff, 0xff, id, 4, 2, 56, 6, 0};
    uint8_t reply[12];
    CHECK(exchange(read, sizeof read, reply, sizeof reply));
    *value = word(reply + 5);
    uint16_t load = word(reply + 9) & 0x3ff;
    return *value <= 1000 && load < 650 ? ESP_OK : ESP_ERR_INVALID_RESPONSE;
}

esp_err_t k151_positions(uint16_t *yaw, uint16_t *pitch) {
    if (!uart_is_driver_installed(UART_NUM_1)) {
        const uart_config_t config = {
            .baud_rate = 1000000, .data_bits = UART_DATA_8_BITS, .parity = UART_PARITY_DISABLE,
            .stop_bits = UART_STOP_BITS_1, .source_clk = UART_SCLK_DEFAULT,
        };
        CHECK(uart_driver_install(UART_NUM_1, 1024, 0, 0, NULL, 0));
        CHECK(uart_param_config(UART_NUM_1, &config));
        CHECK(uart_set_pin(UART_NUM_1, 6, 7, UART_PIN_NO_CHANGE, UART_PIN_NO_CHANGE));
    }
    CHECK(position(1, yaw));
    return position(2, pitch);
}

esp_err_t k151_move(uint8_t id, uint16_t target, uint16_t origin) {
    if ((id != 1 && id != 2) || target > 1000 || origin > 1000) return ESP_ERR_INVALID_ARG;
    uint8_t limits[] = {0xff, 0xff, id, 4, 2, 9, 4, 0};
    uint8_t reply[10];
    CHECK(exchange(limits, sizeof limits, reply, sizeof reply));
    uint16_t low = word(reply + 5), high = word(reply + 7);
    if (target <= low || target >= high || origin <= low || origin >= high)
        return ESP_ERR_INVALID_STATE;
    uint8_t move[] = {0xff, 0xff, id, 9, 3, 42, target >> 8, target, 0, 180, 0, 0, 0};
    return exchange(move, sizeof move, reply, 6);
}
