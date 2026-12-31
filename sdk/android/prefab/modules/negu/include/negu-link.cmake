# La biblioteca distribuida por AGP ya está en jni/. Evitar una segunda copia en Prefab.
get_filename_component(_negu_lib "${CMAKE_CURRENT_LIST_DIR}/../../../../jni/${ANDROID_ABI}/libnegu.so" ABSOLUTE)
if(NOT EXISTS "${_negu_lib}")
    message(FATAL_ERROR "No se encontró libnegu para ${ANDROID_ABI} en el AAR de Negu")
endif()
target_link_libraries(negu::negu INTERFACE "${_negu_lib}")
unset(_negu_lib)
