idf_component_get_property(spiffs_dir spiffs COMPONENT_DIR)
idf_component_register(SRCS "board.c" "radio.c" "audio.c" "servo.c" "storage.c"
    INCLUDE_DIRS "."
    PRIV_INCLUDE_DIRS "${spiffs_dir}" "${spiffs_dir}/spiffs/src"
    REQUIRES esp_driver_uart esp_lcd esp_wifi esp_timer nvs_flash spiffs esp_netif esp_event mbedtls)

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
    idf_component_get_property(bsp espressif__m5stack_core_s3 COMPONENT_LIB)
    idf_component_get_property(bsp_dir espressif__m5stack_core_s3 COMPONENT_DIR)
    foreach(driver IN ITEMS io_expander feature_en)
        set_source_files_properties("${bsp_dir}/src/bsp_${driver}.c" TARGET_DIRECTORY ${bsp}
            PROPERTIES COMPILE_OPTIONS "-include;${CMAKE_CURRENT_LIST_DIR}/bsp_${driver}.h")
    endforeach()
endif()
