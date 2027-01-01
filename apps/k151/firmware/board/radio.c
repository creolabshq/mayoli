#include "drivers.h"
#include <stdatomic.h>
#include <string.h>
#include "esp_wifi.h"
#include "mdns.h"

enum { SHARED_ATTEMPTS = 5, SCAN_WAITS = 50 };
static atomic_uint address, scans;
static atomic_bool member, hotspot, scanning, scan_failed;
static atomic_int attempts;
static const wifi_scan_config_t passive = {.scan_type = WIFI_SCAN_TYPE_PASSIVE};

static void scan_done(const wifi_event_sta_scan_done_t *done) {
    if (!atomic_load(&scanning)) return;
    if (esp_wifi_clear_ap_list() != ESP_OK || done->status != 0 ||
        esp_wifi_scan_start(&passive, false) != ESP_OK) {
        atomic_store(&scan_failed, true);
        return;
    }
    atomic_fetch_add(&scans, 1);
}

static void reconnect(void) {
    atomic_store(&address, 0);
    if (!atomic_load(&member) || atomic_load(&scanning)) return;
    if (atomic_load(&hotspot) && atomic_fetch_sub(&attempts, 1) <= 0) return;
    ESP_ERROR_CHECK_WITHOUT_ABORT(esp_wifi_connect());
}

static void on_event(void *ctx, esp_event_base_t base, int32_t id, void *data) {
    if (base == IP_EVENT) {
        atomic_store(&address, ((const ip_event_got_ip_t *)data)->ip_info.ip.addr);
    } else if (id == WIFI_EVENT_SCAN_DONE) {
        scan_done(data);
    } else if (id == WIFI_EVENT_STA_START || id == WIFI_EVENT_STA_DISCONNECTED) {
        reconnect();
    }
}

esp_err_t k151_network_init(void) {
    CHECK(esp_netif_init());
    CHECK(esp_event_loop_create_default());
    if (!esp_netif_create_default_wifi_sta() || !esp_netif_create_default_wifi_ap()) return ESP_FAIL;
    wifi_init_config_t config = WIFI_INIT_CONFIG_DEFAULT();
    CHECK(esp_wifi_init(&config));
    CHECK(esp_wifi_set_storage(WIFI_STORAGE_RAM));
    CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    CHECK(esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on_event, NULL));
    CHECK(esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, on_event, NULL));
    CHECK(esp_wifi_start());
    return esp_wifi_set_ps(WIFI_PS_NONE);
}

esp_err_t k151_announce(const char *hostname) {
    CHECK(mdns_init());
    return mdns_hostname_set(hostname);
}

uint32_t k151_address(void) { return atomic_load(&address); }

static esp_err_t connect(void) {
    atomic_store(&attempts, SHARED_ATTEMPTS);
    return atomic_load(&member) ? esp_wifi_connect() : ESP_OK;
}

static esp_err_t fill(uint8_t *field, size_t size, const char *value) {
    size_t length = strlen(value);
    if (length > size) return ESP_ERR_INVALID_SIZE;
    memcpy(field, value, length);
    return ESP_OK;
}

esp_err_t k151_join(const char *ssid, const char *password) {
    wifi_config_t config = {.sta = {
        .threshold.authmode = password && *password ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN,
        .sae_pwe_h2e = WPA3_SAE_PWE_BOTH,
    }};
    if (ssid) {
        CHECK(fill(config.sta.ssid, sizeof config.sta.ssid, ssid));
        CHECK(fill(config.sta.password, sizeof config.sta.password, password));
    }
    atomic_store(&member, false);
    CHECK(esp_wifi_disconnect());
    atomic_store(&address, 0);
    CHECK(esp_wifi_set_config(WIFI_IF_STA, &config));
    atomic_store(&member, ssid != NULL);
    return connect();
}

esp_err_t k151_hotspot_open(const char *name, const char *password) {
    wifi_config_t config = {.ap = {.authmode = WIFI_AUTH_WPA2_PSK, .max_connection = 2}};
    CHECK(fill(config.ap.ssid, sizeof config.ap.ssid, name));
    CHECK(fill(config.ap.password, sizeof config.ap.password, password));
    atomic_store(&attempts, 0);
    atomic_store(&hotspot, true);
    esp_err_t status = esp_wifi_set_mode(WIFI_MODE_APSTA);
    if (status == ESP_OK) status = esp_wifi_set_config(WIFI_IF_AP, &config);
    if (status != ESP_OK) ESP_ERROR_CHECK_WITHOUT_ABORT(k151_hotspot_close());
    return status;
}

esp_err_t k151_hotspot_close(void) {
    CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    atomic_store(&hotspot, false);
    if (!atomic_load(&address)) ESP_ERROR_CHECK_WITHOUT_ABORT(connect());
    return ESP_OK;
}

esp_err_t k151_scan_start(void) {
    atomic_store(&scan_failed, false);
    atomic_store(&scanning, true);
    CHECK(esp_wifi_disconnect());
    esp_err_t status = ESP_ERR_WIFI_STATE;
    for (int wait = 0; wait < SCAN_WAITS && status == ESP_ERR_WIFI_STATE; ++wait) {
        vTaskDelay(pdMS_TO_TICKS(10));
        status = esp_wifi_scan_start(&passive, false);
    }
    return status;
}

esp_err_t k151_scan_stop(void) {
    atomic_store(&scanning, false);
    CHECK(esp_wifi_scan_stop());
    return connect();
}

esp_err_t k151_scans(uint32_t *count) {
    *count = atomic_load(&scans);
    return atomic_load(&scan_failed) ? ESP_FAIL : ESP_OK;
}
