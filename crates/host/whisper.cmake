include_guard(GLOBAL)
if(MSVC)
  return()
endif()

file(GLOB sources
  ggml/include/*.h ggml/src/*.h ggml/src/*.c ggml/src/*.cpp
  ggml/src/ggml-blas/* ggml/src/ggml-cpu/*.h ggml/src/ggml-cpu/*.c ggml/src/ggml-cpu/*.cpp
  ggml/src/ggml-cpu/arch/arm/* ggml/src/ggml-cpu/arch/x86/*
  ggml/src/ggml-cpu/amx/* ggml/src/ggml-cpu/llamafile/*)
set(names)
foreach(source IN LISTS sources)
  file(READ ${source} text)
  string(REGEX MATCHALL "[A-Za-z_]*(ggml|gguf|quantize_|iq[23]xs_|iq[23]_|llamafile_)[A-Za-z0-9_]*" found "${text}")
  list(APPEND names ${found})
endforeach()
list(REMOVE_DUPLICATES names)
list(FILTER names EXCLUDE REGEX "^(__|_mm)")
set(header "")
foreach(name IN LISTS names)
  string(APPEND header "#define ${name} whisper_${name}\n")
endforeach()
file(WRITE ${CMAKE_BINARY_DIR}/whisper-names.h "${header}")
add_compile_options(-include ${CMAKE_BINARY_DIR}/whisper-names.h -Wno-macro-redefined)

file(READ src/whisper.cpp text)
if(NOT text MATCHES "n_threads, true, abort_callback")
  string(REPLACE "bool   sched_reset = true) {"
    "bool   sched_reset = true,
       ggml_abort_callback   abort = nullptr,
                      void * abort_data = nullptr) {" text "${text}")
  string(REPLACE "        if (fn_set_n_threads) {"
    "        auto * stop_backend = (ggml_backend_set_abort_callback_t) ggml_backend_reg_get_proc_address(reg, \"ggml_backend_set_abort_callback\");
        if (stop_backend) {
            stop_backend(backend, abort, abort_data);
        }
        if (fn_set_n_threads) {" text "${text}")
  string(REPLACE "ggml_graph_compute_helper(sched, gf, n_threads)"
    "ggml_graph_compute_helper(sched, gf, n_threads, true, abort_callback, abort_callback_data)" text "${text}")
  if(NOT text MATCHES "stop_backend\\(backend" OR NOT text MATCHES "n_threads, true, abort_callback")
    message(FATAL_ERROR "whisper.cpp changed: its encoder would ignore an interruption")
  endif()
  string(APPEND text "
#undef ggml_log_set
extern \"C\" __attribute__((weak)) void ggml_log_set(ggml_log_callback callback, void * data) {
    whisper_ggml_log_set(callback, data);
}
")
  file(WRITE src/whisper.cpp "${text}")
endif()

if(ANDROID OR IOS)
  set(GGML_CPU_ARM_ARCH armv8.2-a+dotprod+fp16 CACHE STRING "")
endif()
if(ANDROID)
  file(WRITE ${CMAKE_BINARY_DIR}/ggml-blas.c "")
  add_library(ggml-blas STATIC ${CMAKE_BINARY_DIR}/ggml-blas.c)
endif()
