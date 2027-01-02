# Android PM2.4 y PM2.5 · 1 de enero de 2027

Base de trabajo `a95087a` más los cambios de [ADR-0129](../../docs/adr/0129-validacion-android-lite.md).
La [matriz anterior](../portable.md) conserva los resultados Android de diciembre.
La campaña en ART se documenta por separado de los controles Linux.

## Sesiones y concurrencia en Linux x86-64

Desde la raíz, después de generar las dos variantes con
[desktop.sh](../tests/portable/desktop.sh) y las imágenes PM0, usar JDK 17,
GCC/G++, rustc y las bibliotecas de la caché Gradle enumeradas en [host.sh](host.sh).

```sh
scripts/limit-load.sh platforms/android/host.sh
```

El control compila los fuentes Kotlin del SDK y los clientes JNI, C11, C++17
y Rust. Usa las bibliotecas Linux existentes y OpenJDK con `-Xcheck:jni`.
Los sustitutos locales de HandlerThread y del lector de assets están fuera del
SDK. Las pruebas de UI, R8 y CheckJNI de Android requieren el AVD.

La batería incluye cierre durante callbacks, cancelación con GC en cola,
cuota agotada, aislamiento y una sesión que sobrevive a 100 sesiones con
buffers de 64 KiB, objetos del host y promesas sin drenar. Cada cierre comprueba
el hilo propietario y el contador agregado de sesiones, callbacks y referencias.
Cada serie adicional reutiliza una JVM por variante y configuración, toma una muestra inicial
y diez muestras después de lotes de 100 ciclos y 100 interrupciones por cierre.
Los CSV, logs y hashes están en `target/portable/android/host/`. RSS incluye
código compilado y cachés de la JVM. El muestreo tras solicitar GC es diagnóstico.
Falta atribuir retención por asignador y contar finalizadores individualmente.

### Diagnóstico Linux de la candidata

Pasaron 17/17 pruebas en cada variante. Las seis series adicionales
terminaron con cero referencias contabilizadas y cero hilos NeguSession
vivos en cada muestra. Cada una incluye 1 000 ciclos con referencias y
1 000 cierres con callback activo. OpenJDK 17, SerialGC y un procesador
visible. RSS en KiB del proceso completo tras el primer y último lote.

| Core | Configuración JVM | Lote 1 | Lote 10 | Diferencia |
| --- | --- | ---: | ---: | ---: |
| runtime | Máximo 256 MiB | 70992 | 91492 | +20500 |
| runtime | Intérprete, máximo 256 MiB | 63960 | 79740 | +15780 |
| runtime | Intérprete, 32 MiB fijos y AlwaysPreTouch | 74524 | 74760 | +236 |
| compiler | Máximo 256 MiB | 70656 | 94244 | +23588 |
| compiler | Intérprete, máximo 256 MiB | 64340 | 80960 | +16620 |
| compiler | Intérprete, 32 MiB fijos y AlwaysPreTouch | 75020 | 75232 | +212 |

El crecimiento persiste al desactivar el JIT de Java. Cambiar a la vez
el tamaño del heap y la precarga reduce la variación observada. Este
control no aísla la contribución de cada factor ni descarta fugas nativas.
Las series son diagnósticas, sin inferencia estadística ni extrapolación a ART.

## Distribución comprobada sin dispositivo

Se usaron los AAB previos a WindowProbe de la campaña 1.3, Bundletool 1.18.3,
Build Tools 36.0.0 y un control sin DEX ni bibliotecas de 8 404 B.
El incremento incluye toda la aplicación de ejemplo, sus fixtures y los clientes.
Es la suma exacta en bytes de los APK seleccionados menos el control.
La descarga comprimida y el uso de disco requieren mediciones aparte.

| API | ABI | Runtime | Compiler |
| --- | --- | ---: | ---: |
| 24 | arm64-v8a | 2 426 620 | 3 016 444 |
| 35 y 36 | arm64-v8a | 2 443 004 | 3 032 828 |
| 24 | x86_64 | 2 778 864 | 3 532 528 |
| 35 y 36 | x86_64 | 2 795 248 | 3 548 912 |

SHA-256 del AAB runtime `e50144c951d49ee4a9e1631079c440e31b8d253ade2bff64c7ea146b4c98d6d0`
y compiler `8912877286954c5137bf2f887cd749378cb1cd4bc1dac06c3fd13ef2086c359f`.
Los 12 conjuntos y seis controles pasaron selección por dispositivo, firma
de prueba y zipalign de 16 KiB. Se cotejaron bibliotecas y assets con el
universal verificado contra AAR y fixtures. El informe por dispositivo está
en `target/portable/android/splits/report.json`. Para repetir la selección
con AAB ya construidos, exportar BUNDLETOOL_CP con el classpath de Bundletool
y ejecutar `scripts/limit-load.sh python3 platforms/android/splits.py`.
El modo `--check` revalida los archivos locales sin regenerarlos.

## ARM64 físico · Android 16

Modelo 25100RA69G, API 36, arm64-v8a, páginas de 4096 B, alimentación
USB, batería al 10 %. Temperatura de batería inicial, tras Runtime y al
terminar de 37,6, 37,6 y 38,1 °C. No se cambió la configuración global
del teléfono ni se forzó CheckJNI. Se comprobó que no quedaban paquetes
de prueba. Los registros locales están en `target/portable/android/`
con etiqueta `usb-api36-4096`. Los [SHA-256](pm2/SHA256SUMS) identifican
los AAR, APK, AAB y la selección de Bundletool de la campaña con WindowProbe.

Ambas variantes pasaron 16/16 pruebas en la primera ejecución y **17/17**
al añadir MemoryTest. La segunda incluye las 16 primeras. Se verificó
el resultado 42 tras 100 controles en cada lanzamiento del universal,
la sustitución por dos APK de la misma versión y la instalación limpia.
El valor previo fue 0, 42 y 0 respectivamente. Los hashes de ambos APK
instalados coincidieron con los de la selección en cada instalación dividida.
La señal RUNNING_LOW produjo COLLECTED. En cada variante se observaron dos
tareas visibles y se comprobó que la otra sesión seguía respondiendo al
cerrar primero la tarea 1 y al invertir el orden. La aplicación ejecutó
los clientes C11 y C++17 junto con Kotlin.

| Variante | APK firmados (B) | Bloques asignados a los APK (B) | Diferencia de bloques frente al control (B) |
| --- | ---: | ---: | ---: |
| Control vacío | 8 404 | 12 288 | 0 |
| Runtime | 2 455 504 | 2 424 832 | 2 412 544 |
| Compiler | 3 045 328 | 3 018 752 | 3 006 464 |

Se sumó `stat %b × %B` sobre las rutas de `pm path`. En bloques de 512 B
se observaron 24 en el control, 120 en cada base y 4616 o 5776 en el APK
de ABI. La asignación del sistema de archivos puede diferir de la longitud
lógica. Quedan fuera el código optimizado por ART, los datos y las cachés.
El tamaño de descarga comprimido sigue pendiente.

### Serie de memoria en ART

[Runtime](pm2/runtime-arm64.csv) y [Compiler](pm2/compiler-arm64.csv) ejecutaron
por separado diez lotes en un proceso por variante. Cada lote comprende
100 ciclos con referencias persistentes y 100 cierres con callback activo.
Las 22 muestras, incluidas las dos iniciales, registraron cero hilos
NeguSession vivos y cero identificadores contabilizados por el puente.
Tras solicitar GC se leyó el heap Java, el total nativo asignado según
Debug y la memoria proporcional del proceso (PSS).

| Variante | PSS máxima (KiB) | PSS final (KiB) | Java final (B) | Nativa final (B) |
| --- | ---: | ---: | ---: | ---: |
| Runtime | 54 769 | 33 652 | 4 165 424 | 12 914 736 |
| Compiler | 50 553 | 32 821 | 2 977 584 | 12 782 064 |

La PSS bajó después del lote 3 en Runtime y del 2 en Compiler.
Solicitar GC no garantiza su finalización. Los contadores del proceso
incluyen ART y el arnés. Esta serie no atribuye la retención al motor,
no cuenta todos los finalizadores ni descarta fugas. El [seguimiento PM6](pm6/README.md#segunda-campaña-arm64) añade perfiles de asignación. No se comparan tiempos. El host compiló
en serie con limit-load.sh y controló la ejecución física por ADB con
prioridad 15 mientras arrancaba el AVD bajo cuota.

Con los artefactos recién construidos, conectar un único teléfono USB
desbloqueado en el usuario principal, sin paquetes dev.negu previos.
Aceptar las instalaciones de prueba. El script retira sus paquetes al salir.

```sh
scripts/limit-load.sh platforms/android/physical.sh --empty-control
```

## Ejecución en AVD temporal

Requiere permisos para Gradle, ADB, KVM y las imágenes x86-64 Google APIs
24, 35 y 36, además de la de 16 KiB de API 35. Configurar el entorno de
[Android](../portable.md). Ejecutar por separado con los límites del proyecto.

```sh
scripts/limit-load.sh platforms/android/build.sh runtime
scripts/limit-load.sh platforms/android/build.sh compiler
scripts/limit-load.sh platforms/android/consumer.sh
export NEGU_AVD_RAM=1536
scripts/limit-load.sh platforms/android/emulator.sh 4096 lite 35
NEGU_AVD_RAM=1792 scripts/limit-load.sh platforms/android/emulator.sh 16384 lite 35
scripts/limit-load.sh platforms/android/emulator.sh 4096 lite 36
NEGU_AVD_RAM=1024 scripts/limit-load.sh platforms/android/emulator.sh 4096 lite 24
```

El modo lite crea un AVD temporal con un núcleo y la RAM seleccionada. Comprueba el
nombre del AVD, API, ABI y tamaño de página antes de instalar. Exige 17
pruebas Android por variante y reinstala en modo dividido sobre el universal
con la misma versión, conservando el dato 42. Luego exige una instalación limpia con valor previo 0. En API 35 y 36 exige además
ciclo de vida y dos tareas en modo multiventana con órdenes de cierre inversos.
Una imagen sin ventanas libres deja este control sin validar. API 24 cubre
instrumentación y distribución. Se usa una sesión explícita de PackageManager
para instalar el conjunto en API 24, donde ADB falló al finalizar
install-multiple. La imagen no incluye getconf y se verificó KernelPageSize
en /proc/self/smaps.

### Recursos y límites

Emulator 37.1.11 elevó automáticamente la RAM a 2560 MiB. Se fijó la
memoria de QEMU con `-m` y se comprobó MemTotal dentro de Android.
Con 2048 y 1536 MiB y SwiftShader se perdió la respuesta de ADB durante
el arranque. Con 1024 MiB y SwiftShader se interrumpió el ciclo de vida.
Se cambió a GPU del host sin Vulkan. En API 35 con 1024 MiB la aplicación
recuperó el valor pero no se acreditó un PID nuevo. El script ahora registra
si es preciso recurrir a force-stop. En la ejecución de 1536 MiB con
páginas de 4 KiB bastó am kill para ambas variantes.

La compilación y cada emulador se ejecutaron en serie con
`scripts/limit-load.sh`, CPUQuota 75 % de un núcleo, nice 15,
MemoryHigh 2 GiB, MemoryMax 3 GiB, sin swap y un trabajador.
La campaña no compara tiempos ni certifica el AVD de 2048 MiB.
Las imágenes con 16 KiB sólo cubren x86-64. La actualización entre versiones del consumidor se ensayó después en ARM64.


### Matriz Lite de la candidata

| Sistema x86-64 | Página | RAM configurada | Instrumentación con CheckJNI | Ciclos de vida | Cierres multiventana |
| --- | ---: | ---: | ---: | ---: | ---: |
| Android 7.0, API 24 | 4 KiB | 1024 MiB | 34/34 | Fuera del ensayo | Fuera del ensayo |
| Android 15, API 35 | 4 KiB | 1536 MiB | 34/34 | 2/2 | 4/4 |
| Android 15, API 35 | 16 KiB | 1792 MiB | 34/34 | 2/2 | 4/4 |
| Android 16, API 36 | 4 KiB | 1536 MiB | 34/34 | 2/2 | 4/4 |

En cada fila pasaron Runtime y Compiler con el universal, la actualización
a APK divididos de la misma versión y la instalación limpia. Se cotejaron
ambos archivos instalados con la selección por ABI. En API 36 se observó
una primera ejecución a pantalla completa al perderse el ajuste del AVD
durante el reinicio. Se añadió una espera antes de reiniciar y se verificaron
los ajustes después. Ningún ciclo aprobado en estas filas exigió force-stop
como sustituto de am kill.

En API 35 con páginas de 16 KiB y 1536 MiB la instrumentación se interrumpió
antes del primer resultado. Al repetir, [Android registró LOW_MEMORY](pm2/api35-16k-1536-exit.txt).
El servicio lowmemorykiller terminó también otros procesos del sistema.
El monitor del host detuvo tres intentos con 1792 MiB por presión de recursos.
El siguiente intento completó las dos variantes con 1792 MiB. No se
cuentan los intentos interrumpidos como pruebas superadas. Los valores
predeterminados de Lite corresponden a la RAM de cada fila. El total es
136/136 en AVD y 34/34 en ARM64, con 16/16 cierres multiventana entre
ambos entornos. En ARM64 se probó después la muerte en segundo plano. La rotación sólo se verificó en AVD. No se probó un teléfono con páginas de 16 KiB.

La evidencia se contrasta desde la raíz con los artefactos locales de esta campaña.

```sh
sha256sum -c platforms/android/pm2/SHA256SUMS
python3 platforms/android/splits.py --check
python3 platforms/android/check_matrix.py lite-1024-api24-4096 lite-1536-api35-4096 lite-1792-api35-16384 lite-1536-api36-4096
```
