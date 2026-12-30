#include "bsp_err_check.h"
#undef BSP_ERROR_CHECK_RETURN_ERR
#define BSP_ERROR_CHECK_RETURN_ERR(call) BSP_ERROR_CHECK_RETURN_NULL(call)
