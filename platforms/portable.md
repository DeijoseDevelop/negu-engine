# Control portable de Core · experimental

[Plan](../docs/planes/plan-maestro-negu-portabilidad.md) · [ADR-0123](../docs/adr/0123-control-portable-core.md)

Ejecutar desde la raíz, una carga por vez y bajo [los límites del proyecto](../AGENTS.md). Los ejemplos Linux usan systemd. Sin él se requieren límites equivalentes. El directorio de salida es `target/portable/`.

## Base común antes de Android

[Registro de PM0 y PM1](tests/portable/README.md) para Core en Linux x86-64. Ejecutar `scripts/limit-load.sh platforms/tests/portable/linux.sh` para repetir la batería completa, incluida la preparación de imágenes.

## Preparar solo las imágenes

```sh
scripts/limit-load.sh platforms/tests/portable/prepare.sh
```

Conservar y copiar el directorio `fixtures/` entre ejecutores junto con sus hashes. El script numérico devuelve 42. El control requiere el callback nativo `hostValue`, fuerza GC en reentrada, espera 21 y 42 en la primera sesión y 21 en la segunda, comprueba la microtarea antes y después del drenado, rechaza una imagen truncada y comprueba la invalidación al desinstalar. Un fallo positivo identifica la línea de [control.c](tests/portable/control.c).

## Interoperabilidad ABI C 1.3 · PM1.4–PM1.10

El [informe de interoperabilidad](../docs/planes/informe-interoperabilidad-1.3.md)
y [ADR-0127](../docs/adr/0127-interoperabilidad-nativa-abi-1-3.md) documentan el
contrato aditivo sobre 1.2.0. La ABI 1.3 añade objetos, propiedades, arrays,
funciones, referencias persistentes con generación, `ArrayBuffer`/`TypedArray`,
objetos y funciones del host, SDK C++17 tipado y ruta Kotlin con `NeguValue`.
El corpus portable añade `interop.nbc` y `edges.nbc` y los consumidores
`interop.c`, `cpp_interop.cpp`, `sdk/c/examples/interop.c` y
`sdk/cpp/examples/interop.cpp`.

```sh
scripts/limit-load.sh platforms/tests/portable/linux.sh
scripts/limit-load.sh platforms/tests/portable/desktop.sh runtime
scripts/limit-load.sh platforms/tests/portable/desktop.sh compiler
```

El registro de PM0/PM1 y los hashes de los 16 artefactos están en
[`platforms/tests/portable/README.md`](tests/portable/README.md). La sonda
dinámica rechazó las bibliotecas reales 1.1 y 1.2 sin resolver símbolos 1.3 y
aceptó las dos variantes 1.3; los clientes congelados 1.0/1.1/1.2 compilaron y
pasaron contra la candidata. Las mediciones de coste por operación, memoria y
tamaño se reproducen con `platforms/tests/portable/interop_bench.c` y
`interop_bench_stats.py`; los datos crudos quedan en
`benchmarks/results/pm1-3-interop/`.

## Android con ABI 1.3 · ADR-0128

El [contrato de sesión](../docs/adr/0128-referencias-tipadas-android.md)
se prueba con los siguientes paquetes de Core. Los APK de instrumentación
ejecutan la ruta tipada con CheckJNI. El APK universal procede del AAB de la
aplicación externa con R8 y consume las cabeceras C11 y C++17 mediante Prefab.

| Variante | Paquete | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| runtime | AAR | 1 848 145 | `a2fdfeaf0778fa7d3bd47d43b233fba734ebd203658e14bac806165e68236a52` |
| runtime | APK de prueba | 5 102 332 | `f26fcb797213faf02aeed6f1b866ccc5614c5e6b4d237bbf560ea8507f46573e` |
| runtime | APK universal | 5 142 480 | `6a1fd531261f34511dee77343e84a53b4d91de621037e513c82b401d212ce714` |
| compiler | AAR | 2 400 437 | `9e91f0c7f477975cb5d4190e7ce1c84bfeb49d093f043117efe84e4e641a2b40` |
| compiler | APK de prueba | 6 445 820 | `4bc01dc72fa8886a2be2c912bc3eb553b472d68150f5ae8c5d8d197f873b03b7` |
| compiler | APK universal | 6 485 968 | `41be3e32d75dcc131ac95e83e5e848247be746a957e43ac8257f79ffcc341ccb` |

### Resultados de instrumentación y aplicación externa del 31 de diciembre de 2026

| Página (B) | Imagen x86-64 | Runtime | Compiler | Ciclo de vida con R8 |
| ---: | --- | ---: | ---: | ---: |
| 16384 | `google/sdk_gphone16k_x86_64/emu64xa16k:15/AE3A.240806.041/12890756:user/dev-keys` | 12/12 | 12/12 | 2/2 |
| 4096 | `google/sdk_gphone64_x86_64/emu64xa:15/AE3A.240806.043/12960925:userdebug/dev-keys` | 12/12 | 12/12 | 2/2 |
| 4096 | `google/sdk_gphone64_x86_64/emu64xa:16/BE2A.250530.026.F3/13894323:userdebug/dev-keys` | 12/12 | 12/12 | 2/2 |

Pasaron 72 pruebas de instrumentación y seis ensayos de ciclo de vida. Cada
ensayo confirmó 100/100 aperturas y cierres, recreación por rotación, GC,
cambio de PID y recuperación del valor 42. El registro de imágenes y APK
está en `target/portable/android/all-device-*.txt`. Ejecutar
`python3 platforms/android/check_matrix.py` para comprobarlo y
`python3 platforms/android/inventory.py` para regenerar `native-files.csv`.
Las bibliotecas de ARM64 se inspeccionaron sin ejecutarlas en un teléfono.

| Core | ABI | Motor (B) | JNI (B) | Consumidor (B) | Rust del host (B) |
| --- | --- | ---: | ---: | ---: | ---: |
| runtime | arm64-v8a | 1708488 | 44560 | 281064 | 305520 |
| runtime | x86_64 | 2063936 | 40640 | 277776 | 332480 |
| compiler | arm64-v8a | 2304152 | 44560 | 281064 | 305520 |
| compiler | x86_64 | 2816560 | 40640 | 277776 | 332480 |

La ejecución usa un trabajador y el 75 % de un núcleo, sin swap. Para el
emulador se amplió el umbral de presión a 5 GiB y el máximo a 6 GiB.
Los hashes y recuentos de ADR-0123 a ADR-0126 que siguen son históricos.
El verificador actual exige al menos 12 pruebas por variante e imagen
y verifica los hashes de los APK instalados.

## Android primero

La [guía del SDK](../sdk/android/README.md) explica cómo consumir las cabeceras Prefab y cómo conservar los símbolos de depuración de cada paquete. Desde ADR-0125, la app externa añade un cliente C11, un cliente C++17 y una biblioteca Rust independiente del host. Los hashes de los apartados ADR-0123 y ADR-0124 se conservan como referencias históricas. Para cada construcción consultar su propio `SHA256SUMS`.

Linux x86-64 con Android SDK 36 en `ANDROID_HOME`, NDK 28.2.13676358, JDK 17, Gradle 8.13 en PATH o ruta en `GRADLE`, Python 3 y targets Rust `aarch64-linux-android` y `x86_64-linux-android`. El Gradle de la biblioteca usa AGP 8.13.2 y Kotlin 2.2.21. Se necesita acceso a sus dependencias o caché completa.

```sh
scripts/limit-load.sh platforms/android/build.sh runtime
scripts/limit-load.sh platforms/android/build.sh compiler
```

Cada variante conserva inventario, árbol de features, informes ELF y sumas en `target/portable/android/<variante>/`. La salida es `gradle/outputs/aar/negu-release.aar`. Usar una sola variante en la app Kotlin, con API mínima 24. Copiar el AAR a `app/libs`, declarar `implementation(files("libs/negu-release.aar"))` y empaquetar `number.nbc` en los assets de la aplicación.

```kotlin
// En un hilo de trabajo
val result = context.assets.open("number.nbc").use {
    dev.negu.Negu.runNumber(it.readBytes())
}
check(result == 42.0)
```

La construcción inspecciona también los cuatro ELF del AAR después del procesamiento de Gradle. Comprueba arquitectura, segmentos LOAD para 16 KiB, símbolos públicos de la cabecera, entradas JNI, dependencia de libnegu, clase Kotlin y regla de consumidor. En el candidato histórico de ADR-0123 se generaron ambos AAR y sus APK de instrumentación con Java y Kotlin en JVM 17.

| Core | SHA-256 del AAR release |
| --- | --- |
| runtime | `9d777c1a68e14a900eb4eae6b75dcefa0e266ddb46ca837fa15761cf641951bc` |
| compiler | `8e60599e2cee554f792fcb18c3ade37e86a39c6fc3f66380c86c5bc0c08b3e19` |

Para ensayar los dos APK debug en AVD temporales se necesita KVM, Android Emulator, cmdline-tools/latest, build-tools 36.0.0, puertos 5584 y 5586 libres y las imágenes x86-64 API 35 `google_apis` y `google_apis_playstore_ps16k`. El script usa un núcleo virtual y 2560 MiB de RAM invitada. Verifica página, ABI y ZIP, solicita CheckJNI y registra el resultado por variante.

```sh
scripts/limit-load.sh platforms/android/emulator.sh 16384
scripts/limit-load.sh platforms/android/emulator.sh 4096
```

Para la prueba instrumentada en hardware, conectar un único destino autorizado, comprobar su arquitectura y tamaño de página y repetir la prueba por variante.

```sh
adb shell getprop ro.product.cpu.abi
adb shell getconf PAGE_SIZE
scripts/limit-load.sh "${GRADLE:-gradle}" -p sdk/android --no-daemon --max-workers=1 -Pengine=runtime connectedDebugAndroidTest
```

### Registro de instrumentación del 31 de diciembre de 2026

En Linux x86-64 con KVM y Android Emulator 37.1.11, los APK debug de la biblioteca pasaron `zipalign -c -P 16 4` y la instrumentación. Se comprobó `debug.checkjni=1` antes de instalar. Cada prueba repite 100 veces el control C compartido y verifica que `runNumber` devuelve 42 antes y después de rechazar una imagen truncada.

| Android 15 x86-64 | Página medida | runtime | compiler |
| --- | --- | --- | --- |
| AE3A.240806.043 / 12960925 | 4096 B | 1/1 | 1/1 |
| AE3A.240806.041 / 12890756 | 16384 B | 1/1 | 1/1 |

Los dos destinos recibieron los mismos APK. SHA-256 de runtime `1f37a2069972c54d8f7f3bc80e25b9dcb4204c60e14758b0e629855c46cc7bdb` y de compiler `7528d3ab49e1748aaee0b1a995debfcba5262a2dfbb50a9bbffb684adafd6909`. Evidencia local en `target/portable/android/device-*.txt` y `{runtime,compiler}/instrumentation-*.txt`. Se amplió la memoria solo para estos ensayos por autorización del usuario, con presión a 5 GiB y máximo de 6 GiB. Se mantuvieron cero swap, 75 % de un núcleo y nice 15. El script no eleva límites por sí solo.

La instrumentación cubre el control compartido y el adaptador numérico. La batería POSIX se ejecuta en Linux.

### Aplicación externa minificada

La [receta de la aplicación](tests/android-app/README.md) toma los AAR anteriores sin recompilar el motor. Se construyeron ambos AAB release con R8 y se generaron APK universales mediante bundletool 1.18.1 con AAPT2 de Build Tools 36.0.0. Ambos APK pasaron `apksigner verify` y `zipalign -c -P 16 4`. Las cuatro bibliotecas y los dos assets de cada paquete coincidieron byte a byte con sus originales. Los hashes corresponden a esta ejecución con firma de depuración local en los APK.

| Variante | SHA-256 del AAB | SHA-256 del APK universal |
| --- | --- | --- |
| runtime | `e8cc6773bb208d6d6b4b5546a8e0912580475760620a5e525bb663b08e941462` | `f3fac658a51fc1a7c0f8fca96d403951ff61907ac2af6356076f40536d328f41` |
| compiler | `1617592bbe3c5806d7315377ee887d980760688c90ebb763149ec8dfcf59b46a` | `ca83ef3cf4db40b8870ed57e5df402d787946caebb3c95309e75d6b60e6f499a` |

Con el motor y los AAR verificados en ADR-0123, la aplicación independiente pasó las cuatro combinaciones de Android 15 x86-64 de la tabla anterior. Cada APK completó 100 controles por tamaño de página y devolvió 42 después de rechazar una imagen truncada. Se cotejaron los hashes de los APK instalados en ambos emuladores. CheckJNI estaba activado. Para esta ejecución se autorizó presión de memoria a 5 GiB y máximo 6 GiB por grupo temporal, con los demás límites sin cambios. La receta conserva los límites del proyecto por defecto. Los registros locales son `consumer-device-<página>.txt` y `<variante>/consumer/result-<página>.txt` bajo `target/portable/android/`.

### Prefab, sesiones y ciclo de vida · ADR-0125 y ADR-0126

Sobre la base `df54338`, con los cambios de sesiones de ADR-0126, el SDK publica cabeceras C11 y C++17, referencias de generación y callbacks Kotlin. Se mantienen Core T1, ABI C 1.2.0, Rust release con información de líneas, Clang del NDK 28.2.13676358, CMake 3.22.1, AGP 8.13.2 y acceso desde API 24 en la configuración. El motor y los datos de depuración se separan antes de empaquetar. El consumidor externo carga una segunda biblioteca Rust del host y comparte el módulo verificado entre clientes C y C++.

Después de preparar las imágenes y los AAR, ejecutar una sola carga cada vez. El modo `all` reutiliza el arranque del AVD para instrumentación y consumidor. Android 16 requiere la imagen `android-36;google_apis;x86_64` y el puerto 5588. El equipo de pruebas usó la ampliación temporal autorizada a 5 GiB de presión y 6 GiB de máximo solo en emulación, con el resto de límites sin cambios. Los scripts conservan los límites predeterminados.

```sh
scripts/limit-load.sh platforms/android/consumer.sh
scripts/limit-load.sh platforms/android/emulator.sh 16384 all
scripts/limit-load.sh platforms/android/emulator.sh 4096 all
scripts/limit-load.sh platforms/android/emulator.sh 4096 all 36
python3 platforms/android/inventory.py
python3 platforms/android/check_matrix.py
```

El [inventario](android/inventory.py) escribe `target/portable/android/native-files.csv` con los tamaños y hashes de cada biblioteca del APK. Tabla en bytes de los archivos de esta campaña. Los APK son universales, minificados con R8 y firmados para pruebas. Estas cifras excluyen cualquier estimación de RAM o coste incremental en disco de una instalación real.

| Core | AAR | APK | libnegu ARM64 | JNI ARM64 | libnegu x86-64 | JNI x86-64 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| runtime | 1 663 810 | 4 732 816 | 1 551 184 | 18 544 | 1 876 208 | 16 288 |
| compiler | 2 216 024 | 6 092 688 | 2 146 448 | 18 544 | 2 628 128 | 16 288 |

| Core | SHA-256 del AAR | SHA-256 del APK |
| --- | --- | --- |
| runtime | `a680e4fe0bfb6b9e5901672f13e2f1230a2b3d4ceda3d2638b3037cbcbfa802c` | `93bb8e2c49e3421e62e396e4d37db411765bb4d8e610f498843ec4218194526d` |
| compiler | `d54aa11962fde4d26d83953bc192c54ce726b4b564efafb75638552355a2d3cb` | `0f047d8974b61369d5c77d236984bde532a6d78b582aab2966fec8d0de775b73` |

Resultados del 31 de diciembre de 2026 con CheckJNI habilitado y APK x86-64 en AVD temporales. La tabla cuenta pruebas de instrumentación debug. Además, cada combinación superó el ensayo completo de la app release minificada.

| Android | Imagen API | Página | runtime | compiler |
| --- | --- | --- | --- | --- |
| 15 | 35 · AE3A.240806.041 | 16 KiB | 7/7 | 7/7 |
| 15 | 35 · AE3A.240806.043 | 4 KiB | 7/7 | 7/7 |
| 16 | 36 · BE2A.250530.026.F3 | 4 KiB | 7/7 | 7/7 |

Cada combinación ejecuta siete pruebas de instrumentación, incluidas 100 sesiones con promesas pendientes y contadores de identificadores y referencias globales JNI antes y después. La aplicación externa ejecuta clientes C y C++, llama a la biblioteca Rust del host, abre una sesión Kotlin, comprueba la presión de memoria mediante una solicitud de GC, gira en ambos sentidos, pasa al fondo, reanuda y verifica que un proceso nuevo restaure el dato 42. El ensayo envía una notificación de presión de memoria y solicita la muerte de un proceso en segundo plano mediante ADB. No reproduce un OOM real.

El lanzador del sistema falló en ensayos previos de 4 KiB. El primer registro en Android 15 apunta a SystemUiProxy y otro de Android 16 a UiThreadHelper. Se usa Ajustes para pasar la app a segundo plano en esas imágenes y el lanzador en la de 16 KiB. La rotación se completa antes de cada pausa. Los fallos Java se atribuyen por nombre de proceso. Los errores JNI y las señales nativas en el registro de instrumentación bloquean la validación.

`python3 platforms/android/check_matrix.py 16384 4096` valida Android 15 sin arrancar los AVD. El verificador compara los hashes instalados con los APK actuales y confirma los registros de instrumentación, las señales de cierre y el cambio de PID. Archiva `all-device-*.txt`, `<variante>/instrumentation-*.txt`, `<variante>/crash-*.txt`, `<variante>/consumer/{result,lifecycle}-*.txt` y `native-files.csv` desde `target/portable/android/` junto a los artefactos antes de reconstruir.

Pendientes ARM64 físico, API mínima 24, dos ventanas simultáneamente visibles, APK divididos, coste incremental sobre una aplicación vacía y análisis completo de fugas. Los contadores del puente solo verifican las referencias y las sesiones registradas.

## Apple

En un Mac ARM64 con Xcode y los targets Rust de iOS ARM64, simulador ARM64 y macOS ARM64, ejecutar `platforms/apple/build.sh runtime` y después `platforms/apple/build.sh compiler` bajo límites equivalentes. El script prepara un ZIP y una carpeta SwiftPM por variante, con el módulo C, el adaptador Swift `runNumber` y XCTest. El directorio `sdk/swift/` es una plantilla. Abrir el paquete generado en Xcode para ensayar en simulador y dispositivo firmado. El test del script corre en macOS. Pendientes los tres destinos.

## Escritorio

```sh
scripts/limit-load.sh platforms/tests/portable/desktop.sh runtime
scripts/limit-load.sh platforms/tests/portable/desktop.sh compiler
```

El script de Linux y macOS copia una instalación mínima temporal fuera del árbol y ejecuta CTest. Para Windows usar el paquete MSVC extraído y el mismo proyecto en `platforms/tests/portable`, con `Negu_DIR` apuntando a `lib/cmake/Negu`, `NEGU_IMAGE` a la ruta absoluta de control.nbc y `NEGU_VARIANT=compiler` para el paquete estándar. Compilar con un trabajador y ejecutar CTest en Release. La instalación mínima pasó en Linux x86-64. Quedan los paquetes de distribución y el resto de máquinas nativas.
