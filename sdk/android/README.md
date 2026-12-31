# Negu para Android · experimental

Elige un AAR Core T1 por aplicación. `runtime` solo ejecuta imágenes verificadas. `compiler` también permite compilar fuente mediante la [ABI C 1.2](../../crates/negu-ffi/include/negu.h). La selección se realiza al construir el paquete. Las dos variantes incluyen ARM64 y x86-64 para API 24 o posterior. La API mínima es una configuración de compilación pendiente de prueba en el dispositivo correspondiente.

Sigue la [receta de construcción](../../platforms/portable.md#android-primero). Copia `target/portable/android/<variante>/gradle/outputs/aar/negu-release.aar` a `app/libs/`. Declara `implementation(files("libs/negu-release.aar"))` en el módulo Android. Incluye las imágenes en `src/main/assets/`. El SDK usa Java y Kotlin con destino JVM 17. Para una imagen con resultado numérico síncrono, llama a `Negu.runNumber(bytes)` en un hilo de trabajo.

## Prefab y CMake

Para código nativo, activa `android.buildFeatures.prefab = true` en el módulo consumidor. Usa CMake 3.22.1 con el NDK 28.2.13676358 y restringe las ABI a `arm64-v8a` y `x86_64`. En `CMakeLists.txt` incorpora el módulo una vez y enlaza cada cliente.

```cmake
find_package(negu CONFIG REQUIRED)
get_target_property(negu_include negu::negu INTERFACE_INCLUDE_DIRECTORIES)
include("${negu_include}/negu-link.cmake")
target_link_libraries(mi_cliente PRIVATE negu::negu)
```

El módulo de cabeceras proporciona `<negu.h>` para C11 y `<negu.hpp>` para C++17. El archivo incluido enlaza la biblioteca ya presente en `jni/<abi>/libnegu.so` del AAR extraído por AGP. Evita copiarla a `jniLibs` o elegir una copia con `pickFirst`. El ejemplo C++ usa excepciones internamente y las captura antes de volver a JNI. La aplicación de ensayo enlaza su único consumidor C++ con `c++_static`.

Si un proyecto prueba las dos variantes mediante sabores Gradle, dale a cada sabor argumentos CMake distintos como en [build.gradle](../../platforms/tests/android-app/build.gradle). Una configuración CMake compartida puede seleccionar el AAR de otro sabor. El verificador compara los bytes de cada biblioteca contra su AAR de origen.

La [prueba C11](../../platforms/tests/android-app/src/main/cpp/consumer.c) instala una imagen en dos contextos y comprueba el rechazo de identificadores cruzados. [C++17](../../platforms/tests/android-app/src/main/cpp/consumer.cpp) crea otro contexto con RAII sobre el mismo motor e imagen. Otro objeto compartido Rust del host convive con JNI. El ejemplo solo pasa resultados primitivos entre clientes.

## Símbolos y diagnóstico

Conserva junto a cada versión del AAR su `SHA256SUMS`, los informes ELF, `toolchain.txt` y los archivos `symbols/<abi>/*.dbg` de su directorio de salida. Estos últimos se separan antes del strip de Gradle. Para resolver una dirección relativa del módulo usa `llvm-addr2line -Cf -e symbols/arm64-v8a/libnegu.so.dbg <pc>` con la variante y arquitectura exactas. Los errores ofuscados de la app requieren su propio `mapping.txt`.

[ADR-0125](../../docs/adr/0125-prefab-android.md) · [Proyecto de prueba y reproducción](../../platforms/tests/android-app/README.md)
