#include "drivers.h"
#include <stdatomic.h>
#include "esp_wifi.h"

static atomic_uint scans;
static atomic_bool failed;
static const wifi_scan_config_t passive = {.scan_type = WIFI_SCAN_TYPE_PASSIVE};

static void scan_done(void *ctx, esp_event_base_t base, int32_t id, void *data) {
    const wifi_event_sta_scan_done_t *done = data;
    if (esp_wifi_clear_ap_list() != ESP_OK || done->status != 0 ||
        esp_wifi_scan_start(&passive, false) != ESP_OK) {
        atomic_store(&failed, true);
        return;
    }
    atomic_fetch_add(&scans, 1);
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

esp_err_t k151_scans(uint32_t *count) {
    *count = atomic_load(&scans);
    return atomic_load(&failed) ? ESP_FAIL : ESP_OK;
}
