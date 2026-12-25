# NeguConfig.cmake — Integración CMake relocalizable para Negu Engine (`libnegu`).
#
# Targets exportados:
#   - Negu::negu         (biblioteca dinámica)
#   - Negu::negu_static  (biblioteca estática, define `NEGU_STATIC`)

get_filename_component(_negu_prefix "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)
set(_negu_include "${_negu_prefix}/include")
set(_negu_libdir "${_negu_prefix}/lib")

if(WIN32)
  if(NOT TARGET Negu::negu AND EXISTS "${_negu_libdir}/negu.dll.lib")
    add_library(Negu::negu SHARED IMPORTED)
    set_target_properties(Negu::negu PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/negu.dll"
      IMPORTED_IMPLIB "${_negu_libdir}/negu.dll.lib"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
    )
  endif()
  if(NOT TARGET Negu::negu_static AND EXISTS "${_negu_libdir}/negu.lib")
    add_library(Negu::negu_static STATIC IMPORTED)
    set_target_properties(Negu::negu_static PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/negu.lib"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
      INTERFACE_COMPILE_DEFINITIONS "NEGU_STATIC"
      INTERFACE_LINK_LIBRARIES "ws2_32;userenv;bcrypt;ntdll"
    )
  endif()
elseif(APPLE)
  if(NOT TARGET Negu::negu AND EXISTS "${_negu_libdir}/libnegu.dylib")
    add_library(Negu::negu SHARED IMPORTED)
    set_target_properties(Negu::negu PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/libnegu.dylib"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
    )
  endif()
  if(NOT TARGET Negu::negu_static AND EXISTS "${_negu_libdir}/libnegu.a")
    add_library(Negu::negu_static STATIC IMPORTED)
    set_target_properties(Negu::negu_static PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/libnegu.a"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
      INTERFACE_COMPILE_DEFINITIONS "NEGU_STATIC"
    )
  endif()
else()
  if(NOT TARGET Negu::negu AND EXISTS "${_negu_libdir}/libnegu.so")
    add_library(Negu::negu SHARED IMPORTED)
    set_target_properties(Negu::negu PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/libnegu.so"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
    )
  endif()
  if(NOT TARGET Negu::negu_static AND EXISTS "${_negu_libdir}/libnegu.a")
    add_library(Negu::negu_static STATIC IMPORTED)
    set_target_properties(Negu::negu_static PROPERTIES
      IMPORTED_LOCATION "${_negu_libdir}/libnegu.a"
      INTERFACE_INCLUDE_DIRECTORIES "${_negu_include}"
      INTERFACE_COMPILE_DEFINITIONS "NEGU_STATIC"
      INTERFACE_LINK_LIBRARIES "pthread;dl;m"
    )
  endif()
endif()

unset(_negu_prefix)
unset(_negu_include)
unset(_negu_libdir)
