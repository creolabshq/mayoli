#include "drivers.h"
#include "esp_heap_caps.h"
#include "esp_littlefs.h"
#include "esp_partition.h"

enum { VAULT_OFFSET = 0xE10000, VAULT_BYTES = 0x1F0000 };

static esp_err_t check_blank(const esp_partition_t *region) {
    uint32_t *sector = heap_caps_malloc(region->erase_size, MALLOC_CAP_INTERNAL);
    if (!sector) return ESP_ERR_NO_MEM;
    esp_err_t status = ESP_OK;
    for (size_t at = 0; status == ESP_OK && at < region->size; at += region->erase_size) {
        status = esp_partition_read_raw(region, at, sector, region->erase_size);
        for (size_t i = 0; status == ESP_OK && i < region->erase_size / sizeof *sector; ++i) {
            if (sector[i] != UINT32_MAX) status = ESP_ERR_INVALID_STATE;
        }
    }
    heap_caps_free(sector);
    return status;
}

esp_err_t k151_vault_mount(const char *path) {
    const esp_partition_t *region;
    CHECK(esp_partition_register_external(NULL, VAULT_OFFSET, VAULT_BYTES, "mayoli",
                                          ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_DATA_LITTLEFS,
                                          &region));
    if (region->encrypted) return ESP_ERR_NOT_SUPPORTED;
    const esp_vfs_littlefs_conf_t vault = {.base_path = path, .partition = region};
    if (esp_vfs_littlefs_register(&vault) == ESP_OK) return ESP_OK;
    CHECK(check_blank(region));
    CHECK(esp_littlefs_format_partition(region));
    return esp_vfs_littlefs_register(&vault);
}
