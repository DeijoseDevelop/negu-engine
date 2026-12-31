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

Quedan ARM64 físico, APK divididos, API mínima, comprobación de fugas, sesiones persistentes, cancelación y ciclo de vida de una aplicación.

## Apple

En un Mac ARM64 con Xcode y los targets Rust de iOS ARM64, simulador ARM64 y macOS ARM64, ejecutar `platforms/apple/build.sh runtime` y después `platforms/apple/build.sh compiler` bajo límites equivalentes. El script prepara un ZIP y una carpeta SwiftPM por variante, con el módulo C, el adaptador Swift `runNumber` y XCTest. El directorio `sdk/swift/` es una plantilla. Abrir el paquete generado en Xcode para ensayar en simulador y dispositivo firmado. El test del script corre en macOS. Pendientes los tres destinos.

## Escritorio

```sh
scripts/limit-load.sh platforms/tests/portable/desktop.sh runtime
scripts/limit-load.sh platforms/tests/portable/desktop.sh compiler
```

El script de Linux y macOS copia una instalación mínima temporal fuera del árbol y ejecuta CTest. Para Windows usar el paquete MSVC extraído y el mismo proyecto en `platforms/tests/portable`, con `Negu_DIR` apuntando a `lib/cmake/Negu`, `NEGU_IMAGE` a la ruta absoluta de control.nbc y `NEGU_VARIANT=compiler` para el paquete estándar. Compilar con un trabajador y ejecutar CTest en Release. La instalación mínima pasó en Linux x86-64. Quedan los paquetes de distribución y el resto de máquinas nativas.
