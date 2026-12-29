#pragma once
#include "board.h"
#include "esp_check.h"

#define CHECK(call) ESP_RETURN_ON_ERROR(call, "k151", "%s", #call)
