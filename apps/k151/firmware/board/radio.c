#include "drivers.h"
#include <stdatomic.h>
#include "esp_wifi.h"
#include "esp_spiffs.h"

static atomic_uint scans;
static const wifi_scan_config_t passive = {.scan_type = WIFI_SCAN_TYPE_PASSIVE};

static void scan_done(void *ctx, esp_event_base_t base, int32_t id, void *data) {
    const wifi_event_sta_scan_done_t *done = data;
    if (done->status == 0) atomic_fetch_add(&scans, 1);
    ESP_ERROR_CHECK_WITHOUT_ABORT(esp_wifi_clear_ap_list());
    ESP_ERROR_CHECK_WITHOUT_ABORT(esp_wifi_scan_start(&passive, false));
}

esp_err_t k151_wifi(void) {
    CHECK(esp_netif_init());
    CHECK(esp_event_loop_create_default());
    if (!esp_netif_create_default_wifi_sta()) return ESP_FAIL;
    wifi_init_config_t config = WIFI_INIT_CONFIG_DEFAULT();
    CHECK(esp_wifi_init(&config));
    CHECK(esp_wifi_set_storage(WIFI_STORAGE_RAM));
    CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    CHECK(esp_event_handler_register(WIFI_EVENT, WIFI_EVENT_SCAN_DONE, scan_done, NULL));
    CHECK(esp_wifi_start());
    return esp_wifi_scan_start(&passive, false);
}

uint32_t k151_scans(void) {
    return atomic_load(&scans);
}

uint32_t k151_flash_free(void) {
    esp_vfs_spiffs_conf_t config = {
        .base_path = "/assets",
        .partition_label = "assets",
        .max_files = 1,
        .format_if_mount_failed = false,
    };
    if (esp_vfs_spiffs_register(&config) != ESP_OK) return 0;
    size_t total, used;
    if (esp_spiffs_info("assets", &total, &used) != ESP_OK || used >= total) return 0;
    return total - used;
}
