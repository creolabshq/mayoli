idf_component_register(SRCS "board.c" "radio.c" "audio.c" "servo.c"
    INCLUDE_DIRS "."
    REQUIRES esp_driver_uart esp_lcd esp_wifi esp_timer nvs_flash spiffs esp_netif esp_event mbedtls)
