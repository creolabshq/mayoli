#include "board.h"
#include <string.h>
#include "esp_partition.h"
#include "spiffs_api.h"
#include "spiffs_nucleus.h"

static s32_t deny_write(spiffs *fs, u32_t addr, u32_t size, u8_t *src) {
    return SPIFFS_ERR_RO_ABORTED_OPERATION;
}

static s32_t deny_erase(spiffs *fs, u32_t addr, u32_t size) {
    return SPIFFS_ERR_RO_ABORTED_OPERATION;
}

static esp_err_t measure_spiffs(const esp_partition_t *assets, uint32_t *available) {
    esp_spiffs_t volume = {.partition = assets, .lock = xSemaphoreCreateMutex()};
    if (!volume.lock) return ESP_ERR_NO_MEM;
    spiffs fs = {.user_data = &volume};
    spiffs_config cfg = {
        .hal_read_f = spiffs_api_read,
        .hal_write_f = deny_write,
        .hal_erase_f = deny_erase,
        .phys_size = assets->size,
        .phys_erase_block = assets->erase_size,
        .log_block_size = assets->erase_size,
        .log_page_size = CONFIG_SPIFFS_PAGE_SIZE,
    };
    uint8_t work[2 * CONFIG_SPIFFS_PAGE_SIZE];
    _Alignas(void *) uint8_t cache[2 * CONFIG_SPIFFS_PAGE_SIZE];
    spiffs_fd fd;
    uint32_t total, used;
    esp_err_t status = ESP_ERR_NOT_SUPPORTED;
    if (SPIFFS_mount(&fs, &cfg, work, (uint8_t *)&fd, sizeof fd, cache, sizeof cache, NULL) == SPIFFS_OK) {
        if (SPIFFS_info(&fs, &total, &used) == SPIFFS_OK && total >= used) {
            *available = total - used;
            status = ESP_OK;
        }
        SPIFFS_unmount(&fs);
    }
    vSemaphoreDelete(volume.lock);
    return status;
}

// https://github.com/78/xiaozhi-esp32/blob/v2.5.2/scripts/build_default_assets.py
typedef struct {
    uint32_t files, checksum, length;
} packed_header_t;

enum { ENTRY_BYTES = 44, PREFIX_BYTES = 2 };

static bool valid_assets(const packed_header_t *header, const uint8_t *data) {
    uint32_t checksum = 0;
    for (uint32_t i = 0; i < header->length; ++i) checksum += data[i];
    if ((checksum & 0xffff) != header->checksum) return false;
    uint32_t table = header->files * ENTRY_BYTES, next = 0;
    for (uint32_t i = 0; i < header->files; ++i) {
        const uint8_t *entry = data + i * ENTRY_BYTES;
        uint32_t size, offset;
        memcpy(&size, entry + 32, sizeof size);
        memcpy(&offset, entry + 36, sizeof offset);
        uint32_t remaining = header->length - table - next;
        if (!entry[0] || offset != next || remaining < PREFIX_BYTES || size > remaining - PREFIX_BYTES)
            return false;
        if (data[table + next] != 0x5a || data[table + next + 1] != 0x5a) return false;
        next += PREFIX_BYTES + size;
    }
    return table + next == header->length;
}

esp_err_t k151_flash_space(uint32_t *packed_used, uint32_t *spiffs_free) {
    *packed_used = *spiffs_free = 0;
    const esp_partition_t *assets = esp_partition_find_first(
        ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_DATA_SPIFFS, "assets");
    if (!assets || assets->encrypted || assets->size != K151_ASSETS_BYTES) return ESP_ERR_NOT_SUPPORTED;
    packed_header_t header;
    esp_err_t status = esp_partition_read(assets, 0, &header, sizeof header);
    if (status != ESP_OK) return status;
    if (!header.files || header.length > assets->size - sizeof header ||
        header.files > header.length / (ENTRY_BYTES + PREFIX_BYTES)) {
        return measure_spiffs(assets, spiffs_free);
    }
    const void *payload;
    esp_partition_mmap_handle_t mapping;
    status = esp_partition_mmap(assets, sizeof header, header.length, ESP_PARTITION_MMAP_DATA,
                                &payload, &mapping);
    if (status != ESP_OK) return status;
    bool valid = valid_assets(&header, payload);
    esp_partition_munmap(mapping);
    if (!valid) return measure_spiffs(assets, spiffs_free);
    *packed_used = sizeof header + header.length;
    return ESP_OK;
}
