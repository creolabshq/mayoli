#include "bsp_err_check.h"
#undef BSP_ERROR_CHECK_RETURN_NULL
#define BSP_ERROR_CHECK_RETURN_NULL(call) BSP_ERROR_CHECK_RETURN_ERR(call)
