#include "board.h"
#include "esp_partition.h"
#include "spiffs_api.h"
#include "spiffs_nucleus.h"

static s32_t deny_write(spiffs *fs, u32_t addr, u32_t size, u8_t *src) {
    return SPIFFS_ERR_RO_ABORTED_OPERATION;
}

static s32_t deny_erase(spiffs *fs, u32_t addr, u32_t size) {
    return SPIFFS_ERR_RO_ABORTED_OPERATION;
}

uint32_t k151_flash_free(void) {
    const esp_partition_t *assets = esp_partition_find_first(
        ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_DATA_SPIFFS, "assets");
    if (!assets || assets->encrypted || assets->size != 4 * 1024 * 1024) return 0;
    esp_spiffs_t volume = {.partition = assets, .lock = xSemaphoreCreateMutex()};
    if (!volume.lock) return 0;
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
    uint32_t total, used, available = 0;
    if (SPIFFS_mount(&fs, &cfg, work, (uint8_t *)&fd, sizeof fd, cache, sizeof cache, NULL) == SPIFFS_OK) {
        if (SPIFFS_info(&fs, &total, &used) == SPIFFS_OK && total > used) available = total - used;
        SPIFFS_unmount(&fs);
    }
    vSemaphoreDelete(volume.lock);
    return available;
}
