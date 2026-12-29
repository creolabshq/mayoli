idf_component_get_property(spiffs_dir spiffs COMPONENT_DIR)
idf_component_register(SRCS "board.c" "radio.c" "audio.c" "servo.c" "storage.c"
    INCLUDE_DIRS "."
    PRIV_INCLUDE_DIRS "${spiffs_dir}" "${spiffs_dir}/spiffs/src"
    REQUIRES esp_driver_uart esp_lcd esp_wifi esp_timer nvs_flash spiffs esp_netif esp_event mbedtls)
