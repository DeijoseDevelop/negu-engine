# Plan 1 · Negu en Android, iOS, escritorio y otros sistemas

**Propuesta de ejecución · 31 de diciembre de 2026 · Negu `b6929a3acd65590fd5a28c6acd9cafbf8aab70ca`**

[Índice](../README.md)

**Primera entrega útil.** Dos aplicaciones pequeñas, una Kotlin y otra Swift, consumen paquetes de Negu desde fuera del repositorio. Ambas cargan el mismo programa `.nbc`, reciben una función nativa, resuelven una promesa, cancelan una ejecución y vuelven a abrir la sesión sin perder recursos. Esta prueba permite depurar el motor antes de introducir el coste y la complejidad de Elur.

La [especificación v4.0](../../Negu%20Engine%20%E2%80%94%20Especificaci%C3%B3n%20T%C3%A9cnica%20de%20Arquitectura%20v4.0.pdf) §§2, 7, 16–17, 20–23 y 25 mantiene escritorio en P0, móvil en P1, otros Unix y WASI en P2 y embebidos en P3. **Daría prioridad de desarrollo a Android y a conseguir el ejecutor de Apple desde el primer día**, conservando las seis combinaciones P0 como control de regresiones. Esto amplía AP3–AP4 del [plan AG–AQ](../plan-maestro-negu-ventaja-por-perfil.md). Las aplicaciones reservadas de AQ permanecen selladas.

## 1. Qué se puede reutilizar

| Superficie | Evidencia en el repositorio | Trabajo pendiente |
| --- | --- | --- |
| Núcleo | [Fachada Rust](../../crates/negu-engine/src/lib.rs), `no_std` + `alloc`, compilador separable, T0/T1 y verificador | Ejecutar en cada combinación de arquitectura y SO. Validar pila, asignador, alineación, atómicos y presión de memoria. |
| Integración nativa | [ABI C 1.2.0](../../crates/negu-ffi/include/negu.h), clientes 1.0/1.1, `staticlib` y `cdylib`, SDK C11/C++17 y [SDK Kotlin/JNI experimental](../../sdk/android/README.md) | Validar el adaptador Swift, los servicios opcionales del host y la ejecución en dispositivos físicos. |
| Distribución | [Paquetes P0](../../platforms/README.md), [AAR con Prefab](../../sdk/android/README.md#prefab-y-cmake), [CI](../../.github/workflows/ci.yml), [matriz de publicación](../../.github/workflows/release.yml) | Verificar cada paquete nativamente en la revisión candidata. Añadir XCFramework. Una entrada de CI solo demuestra que hay una receta. |
| Portabilidad futura | Comprobación `wasm32-unknown-unknown` y [medición de FixedNano en escritorio](../../benchmarks/al-ao.md) | Ejecutar módulos reales WASM/WASI y medir placas físicas por modelo. El tamaño mínimo de un buffer de escritorio excluye, entre otros costes, la pila. |

**Configuración inicial.** Core T1, T0 como referencia, sin JIT ni AOT. Ofrecer dos variantes separadas de Core, con compilador para desarrollo y sin compilador para aplicaciones que solo cargan imágenes. `--no-default-features` sobre `negu-ffi` quita el compilador y conserva Core. No selecciona Nano. Las opciones `intl`, depuración y la ruta fija se presupuestan y verifican por separado.

## 2. Matriz de entrega y orden de trabajo

| Prioridad | Destino y arquitectura | Paquete y prueba que habilitan el soporte |
| --- | --- | --- |
| P0 | Linux x86-64 y ARM64 GNU | `.so` y `.a`, CLI, CMake y pkg-config. Cliente en la distribución mínima declarada y en una actual. |
| P0 | Windows x64 y ARM64 MSVC | `negu.dll`, `negu.dll.lib` y `negu.lib`. Cliente MSVC de cada arquitectura con carga dinámica y enlace estático. |
| P0 | macOS Intel y Apple Silicon | `.dylib` y `.a`, CLI y cliente firmado. Evidencia por arquitectura nativa y versión mínima. |
| P1 | Android `arm64-v8a` y `x86_64` | AAR con acceso C/C++ y SDK Kotlin. ARM64 físico más emulador x86-64. Probar páginas de 4 y 16 KiB. |
| P1 | iOS/iPadOS ARM64 y simulador ARM64 | XCFramework estático, módulo C y paquete Swift. XCTest en simulador y dispositivo físico. Variante de simulador Intel solo con consumidor y ejecutor compatibles. |
| P2 | FreeBSD, otros Unix, Linux musl | Receta, paquete y prueba nativa separados por ABI. Comenzar con FreeBSD x86-64. |
| P2 | WebAssembly y WASI | Módulo sin SO con host JS, componente WASI 0.2 y, si hace falta, módulo Preview 1. Probar cada contrato en un runtime compatible. |
| P3 | RTOS, ESP32 y otros MCU | Firmware con Nano o FixedNano, modelo de placa, presupuesto en flash/RAM, prueba de arranque y ejecución en hardware. |

Registrar por separado **compila → enlaza → ejecuta → se distribuye → se mide**. El estado pertenece a una tupla de revisión, target, ABI, SO mínimo, perfil, compilador y paquete. Un emulador acredita la prueba funcional identificada. Para recomendar rendimiento en hardware hay que medir en hardware.

## 3. PM0 · Congelar un contrato de host reproducible

**[PM0 y PM1 verificados para el control Core en Linux x86-64](../../platforms/tests/portable/README.md).** Las casillas se limitan a este candidato y a las capacidades necesarias para la aplicación inicial.

- [x] **PM0.1 · Inventario.** Registrar Rust, SDK/NDK, enlazador, compilador de C/C++, versión mínima, arquitectura, características Cargo, hashes y dependencias dinámicas. Construir cada variante en su propio directorio y proceso. Revisar el árbol de features del producto final para detectar activaciones transitivas.
- [x] **PM0.2 · Programa de control.** Ampliar el ensayo de [lifecycle.c](../../sdk/c/examples/lifecycle.c) en un consumidor independiente con pruebas autocontenidas de suma, texto con NUL y emoji, callback reentrante, promesa que queda pendiente hasta `poll_jobs`, excepción, cancelación e instalación reiterada. Guardar los resultados esperados y los pasos en un corpus compartido por C, Kotlin y Swift.
- [x] **PM0.3 · Imágenes.** Producir una vez con el compilador de escritorio y distribuir los mismos bytes a todos los destinos. Probar imágenes de referencia 1.0, 1.1 y 1.2, versión futura, truncado, corrupción y necesidad de biblioteca moderna. El cargador verifica antes de instalar. La verificación estructural se complementa con procedencia e integridad del paquete.
- [x] **PM0.4 · Variantes.** En Core completo contrastar fuente, bytecode, `eval` y `Function`. En Core sin compilador verificar el rechazo explícito de fuente y generación dinámica. Consultar `negu_compiled_capabilities` y `negu_context_capabilities` y comparar con el manifiesto, incluido `has_jit = false`.
- [x] **PM0.5 · Pánicos y compatibilidad.** Mantener `--release` con desenrollado en la frontera C según [ADR-0019](../adr/0019-soporte-p0-y-distribucion.md). El [perfil de tamaño](../../Cargo.toml) usa `panic = "abort"` y no sirve para prometer captura de pánicos. Verificar tamaños, offsets, símbolos, `struct_size`, clientes antiguos, prueba controlada de pánico y errores estructurados.

### Ensayo mínimo idéntico en C, Kotlin y Swift

El ejemplo C actual compila en el dispositivo y usa hilos POSIX. Extraer el programa de prueba y el resultado esperado, producir también su imagen en el equipo de desarrollo y adaptar el mecanismo de hilo a cada SO. Probar cada fallo en una sesión independiente.

| Secuencia | Resultado que debe observar el consumidor |
| --- | --- |
| Instalar el contador del ejemplo, invocarlo dos veces y volver a abrirlo en un contexto nuevo | Valores 21, 42 y 21. El segundo contexto no hereda los globales del primero. |
| Exponer una función nativa que devuelve 21, resolver una promesa y observar el estado antes y después del drenado | La reacción sigue pendiente al salir de JS. Tras drenar, el valor coincide con 21 y no quedan trabajos. |
| Desinstalar el programa y volver a invocar su identificador | Error de programa inválido, sin ejecución residual. |
| Solicitar el uso del contexto desde un segundo hilo y después interrumpir un bucle mediante su handle autorizado | Uso ordinario rechazado por hilo incorrecto. Interrupción visible en el propietario y cierre en ese mismo hilo. |
| Cargar una imagen truncada y después una válida | La primera falla en verificación sin efectos. La segunda se instala y produce la salida esperada. |

**Salida.** Un consumidor C11 ajeno al árbol puede instalar, invocar y retirar programas con los dos paquetes Core en Linux. Publicar el corpus y el registro de compatibilidad del candidato antes de replicarlos.

## 4. PM1 · Resolver las diferencias entre Rust y la ABI C

La [configuración C](../../crates/negu-ffi/src/state.rs) elige `execution_tier`. La [construcción de la biblioteca](../../crates/negu-ffi/Cargo.toml) ofrece `compiler` e `intl`. Hay constantes de perfil e introspección, pero faltan varias operaciones para un host completo.

| Necesidad | Propuesta a validar por ADR | Prueba que decide |
| --- | --- | --- |
| Reloj y aleatoriedad | Exponer el equivalente de `set_clock` y `set_random` de Rust mediante callbacks con datos y finalización. Separar hora civil, reloj monotónico del planificador y entropía segura del host. | Hora simulada en `Date.now()`, cambios de zona probados aparte y dos fuentes independientes por contexto. Una función global JS adicional no configura los intrínsecos. |
| Perfiles | Mantener el constructor actual. Evaluar un punto de entrada aditivo para Nano y una compilación de desarrollo con herramientas Full. Rechazar combinaciones imposibles con diagnóstico. | El mismo proceso aloja Core y Nano aislados, o declara la limitación. Los clientes anteriores conservan su comportamiento. |
| Buffers y objetos | Empezar con argumentos primitivos y texto. Diseñar copia de rangos `ArrayBuffer` y acceso controlado a propiedades cuando lo requiera un consumidor medido. | Límites, vista desplazada, buffer separado, getter que lanza, GC durante callback y ausencia de punteros al heap expuestos. |
| Módulos y depuración | Mantener el primer paquete como script enlazado de antemano. Evaluar un resolutor C explícito y herramientas de depuración independientes. | Grafo permitido con ciclos, módulo denegado, trazas con mapa y errores que identifican la imagen. |

- [x] **PM1.1.** Ensayar primero la aplicación de control con 1.2. No bloquear el primer paquete por funciones opcionales. Marcar cada capacidad ausente de forma visible.
- [x] **PM1.2.** Para extensiones, preferir símbolos nuevos y estructuras versionadas. Revisar especialmente las funciones que devuelven structs por valor antes de modificar su tamaño. Probar enlace antiguo con biblioteca nueva y detección de biblioteca antigua desde el consumidor nuevo.
- [x] **PM1.3.** Mantener el `unsafe` de Rust en la frontera autorizada, sin dependencias externas nuevas en el núcleo. El JNI y los wrappers Swift quedan en adaptadores independientes del motor.

**Contrato de vida útil.** Crear, usar y destruir cada `NeguContext` en el mismo hilo físico. Compartir únicamente objetos admitidos por la cabecera, con vida útil coordinada. Cada valor JS pertenece a su contexto. Enraizarlo antes de otra asignación o reentrada, cerrar ámbitos en orden inverso y devolver cada `NeguBuffer` con `negu_free_buffer`. Prohibir excepciones C++, Java o Swift que crucen callbacks C.

**Cierre bajo carga.** Bloquear entradas nuevas, invalidar la generación, interrumpir desde el controlador si hay trabajo, esperar el retorno sin bloquear la UI y cancelar fuentes de eventos. En el hilo dueño, retirar programas, raíces y callbacks, liberar contexto y finalmente referencias compartidas. Un callback nunca destruye el contexto que lo está ejecutando. Recrear ante un estado no reanudable. Probar cierres repetidos y respuestas tardías.

## 5. PM2 · Android

**Estado en `ae61262`.** El [consumidor externo con R8](../../platforms/tests/android-app/README.md) utiliza el contrato Core de PM0 y PM1. [ADR-0125](../adr/0125-prefab-android.md) cubre Prefab y los clientes nativos. [ADR-0126](../adr/0126-sesiones-android.md) cubre el ciclo de vida de las sesiones. La [campaña x86-64](../../platforms/portable.md) registra 42 pruebas de instrumentación y seis ensayos de la aplicación minificada. API 24 es el mínimo configurado para coincidir con Elur y sigue pendiente de validación.

- [x] **PM2.1 · Construcción.** Crear `platforms/android/`. Fijar NDK y AGP compatibles con 16 KiB, inicialmente NDK r28 o posterior y AGP 8.5.1 o posterior. Usar el Clang del NDK y el mismo nivel API para CMake y Rust. Mapear `aarch64-linux-android` a `arm64-v8a` y `x86_64-linux-android` a `x86_64`. Compilar `negu-ffi` por target y variante, sin compilar la CLI para el teléfono.
- [x] **PM2.2 · Distribución.** Empaquetar una única copia de `libnegu.so` por ABI y cabeceras vía Prefab. Enlazar el puente JNI contra esa copia. Verificar símbolos exportados y dependencias con `llvm-readelf`, reglas de consumidor R8, símbolos de depuración separados y carga en una app Gradle limpia. Probar coexistencia con otras bibliotecas Rust del host.
- [x] **PM2.3 · SDK.** Crear `sdk/android/` con sesiones de cierre explícito, registro seguro de identificadores con generación, callbacks y cancelación. Usar un `HandlerThread` o el hilo JS estable del consumidor. Guardar `JavaVM`, obtener `JNIEnv` en el hilo correcto, equilibrar referencias locales y globales, traducir excepciones pendientes y convertir UTF-16 a UTF-8 con longitud explícita. Probar CheckJNI.
- [ ] **PM2.4 · Aplicación.** [Actividad de referencia](../../platforms/tests/android-app/src/main/java/dev/negu/consumer/MainActivity.kt) y [ensayo de ciclo de vida](../../platforms/android/lifecycle.sh).
  - [x] Cargar `control.nbc` y `number.nbc` desde assets comprimidos con Deflate en los dos APK universales.
  - [x] Arrancar en frío, girar en ambos sentidos, pasar a segundo plano y reanudar. Cerrar con una promesa pendiente y descartar respuestas de sesiones anteriores.
  - [x] Solicitar GC al recibir presión de memoria simulada. Tras terminar el proceso en segundo plano con ADB, verificar el cambio de PID y recuperar el dato 42 en una sesión nueva.
  - [ ] Mantener dos ventanas visibles a la vez y comprobar que cerrar una sesión no interrumpe la otra.
- [ ] **PM2.5 · Validación final.** [Verificación del paquete](../../platforms/android/check_consumer.py) y [comprobación de la matriz](../../platforms/android/check_matrix.py).
  - [x] Inspeccionar los segmentos ELF de todas las bibliotecas ARM64 y x86-64 en ambos AAB y sus APK universales. Verificar cada APK con `zipalign -v -c -P 16 4 app.apk`.
  - [x] Verificar `adb shell getconf PAGE_SIZE` e instalar ambas variantes en emuladores Android 15 (4 y 16 KiB) y Android 16 (4 KiB). Pasaron la instrumentación debug con CheckJNI y la aplicación release minificada.
  - [x] Comprobar los contadores de sesiones y referencias globales JNI tras 100 aperturas y cierres. Registrar tamaños de AAR, APK y bibliotecas por ABI.
  - [ ] Ejecutar ambas variantes en ARM64 físico y cubrir el mínimo API 24. Registrar por separado cada dispositivo, nivel de API y tamaño de página.
  - [ ] Instalar APK divididos generados desde AAB y medir el coste incremental por ABI frente a la aplicación vacía.
  - [ ] Analizar memoria retenida y fugas más allá de los contadores del puente durante los 100 ciclos en hardware.

**Salida.** Informe de instrumentación en ARM64 real y emulador, instalación desde AAB, sin errores JNI ni fugas tras 100 aperturas y cierres. Un fallo exclusivo de release o de 16 KiB bloquea esa publicación.

## 6. PM3 · iOS, iPadOS y reutilización en macOS

- [ ] **PM3.1 · Entorno.** Reservar Mac con Xcode, SDK, simulador, dispositivo y firma para pruebas físicas. Alinear provisionalmente iOS 16 y macOS 14 con `native/apple/Package.swift` de Elur. Establecer y publicar por separado el mínimo real del SDK independiente.
- [ ] **PM3.2 · Binarios.** Construir `libnegu.a` para `aarch64-apple-ios` y `aarch64-apple-ios-sim`. Añadir `x86_64-apple-ios` solo si se mantiene simulador Intel. Unir arquitecturas de simulador entre sí cuando proceda. Mantener dispositivo, simulador y macOS como plataformas separadas en `xcodebuild -create-xcframework`, aunque compartan ARM64.
- [ ] **PM3.3 · Paquete.** Crear `platforms/apple/` y `sdk/swift/` con módulo C, `negu.h`, mapa de módulo, `Negu.xcframework` y SwiftPM. Probar primero `binaryTarget` local, después ZIP con checksum, metadatos y símbolos para diagnóstico. Comprobar linkage duplicado con otras bibliotecas estáticas Rust y visibilidad de símbolos.
- [ ] **PM3.4 · Ejecutor.** Usar hilo dedicado con cola y bucle propios para el contexto general. Un actor Swift o una cola serial por sí solos no garantizan identidad de hilo. Reservar `MainActor` para UI o un contexto creado deliberadamente allí. El cierre explícito vuelve al propietario incluso cuando se cancela una tarea. Validar autorelease pools y vida útil de cierres.
- [ ] **PM3.5 · Aplicación.** Pruebas XCTest y de interfaz en UIKit, múltiples escenas, suspensión, regreso a primer plano, avisos de memoria, cancelación y reapertura. Examinar memoria retenida y bloqueos en Instruments. Archivar una app Release firmada que consuma solo el paquete.
- [ ] **PM3.6 · Distribución.** Empaquetar lógica y bytecode con la aplicación, sin páginas ejecutables dinámicas ni dependencia de permisos JIT. Revisar por canal las reglas de código descargado, software ofrecido dentro de la app, permisos y privacidad. Tratar cualquier propuesta de worklets remotos como revisión separada. Firmar datos no equivale a autorización de la tienda.

**Salida.** Misma batería PM0 en simulador y dispositivo, 100 ciclos de sesión sin referencias retenidas, archivo distribuible validado y lista de capacidades publicada. Un simulador verde deja pendiente la certificación física.

## 7. PM4 · Cerrar escritorio por arquitectura

- [ ] **Linux.** Definir piso glibc y versión de símbolos en la distribución más antigua admitida. Revisar `SONAME`, `RUNPATH`, relocación, enlace estático, CMake y pkg-config. Separar musl. Ejecutar en x86-64 y ARM64 reales.
- [ ] **Windows.** Alinear CRT, DLL frente a biblioteca de importación y estática, rutas Unicode, PDB y convención de llamada. Añadir al ensayo del ZIP clientes heredados, C++17 y enlace estático en ambas arquitecturas. Comprobar agotamiento de pila y recuperación con MSVC.
- [ ] **macOS.** Ejecutar el consumidor instalado Intel y ARM64 sin traducción. Revisar versión mínima, `install_name`, `@rpath`, firma y notarización cuando corresponda. Ensayar paquete universal además de los cortes separados si se ofrece. La evaluación de permisos del piloto T2 sigue aparte.
- [ ] **Todos.** Repetir ABI 1.0, 1.1 y 1.2, C11/C++17, Python y Go donde se distribuyan, con artefactos extraídos en directorio limpio. Extender la matriz de PR para cubrir lagunas frente al workflow de publicación. Marcar explícitamente los destinos pendientes de ejecutor.

## 8. PM5 · Receta para incorporar otro sistema

1. Identificar target, endianness, ancho de puntero, alineación, disponibilidad de atómicos de puntero y de 8/32/64 bits, soporte de `Arc`, pila, asignador, TLS, pánico y modelo de hilo. Verificar las rutas de [context.rs](../../crates/negu-vm/src/context.rs) y los límites en `usize`. Abrir ADR ante una nueva abstracción.
2. Compilar primero `negu-engine` sin compilador y ejecutar un programa de control. En un entorno sin `std` usar la fachada Rust con asignador del host o la ruta fija si cubre la carga. La FFI actual usa `std::thread`. Documentar cualquier adaptación de la frontera.
3. Proveer reloj, aleatoriedad, almacenamiento de imágenes y resolución de módulos únicamente a través del host. Probar valores ausentes, errores, agotamiento y recuperación.
4. Añadir consumidor externo, pruebas nativas, paquete, mantenedor y frecuencia de revalidación. Habilitar optimizaciones solo después de comparar con T0 y el mismo corpus.

| Destino | Experimento que determina si continuar |
| --- | --- |
| FreeBSD / Unix | Cliente C y Rust en máquina o VM de la arquitectura declarada, límites de pila, cargador dinámico y CI recurrente. |
| Navegador | `wasm32-unknown-unknown` con API de memoria lineal, límites, carga de imagen y jobs bajo control JS. Comparar descarga, inicio y cruce JS/WASM con el motor del navegador antes de ofrecerlo. |
| WASI | Ejecutar `wasm32-wasip2` en un host de componentes con permisos mínimos y sin preaperturas innecesarias. Mantener `wasm32-wasip1` como prueba de compatibilidad independiente si se necesita. |
| Placa / RTOS | Fijar chip, toolchain, mapa de memoria y watchdog. Ensayar bytecode en flash, verificación prestada, mínimos de buffer y primer OOM. Medir por separado pila máxima, RAM estática, heap, temporales del host, flash y energía. Repetir la prueba de cero asignaciones de [FixedNano](../../crates/negu-engine/tests/fixed_nano_zero_alloc.rs) en el destino. |

## 9. PM6 · Publicación y criterios de rechazo

| Momento | Evidencia mínima |
| --- | --- |
| Cada cambio | Prueba que falla antes de corregir un defecto, cinco verificaciones de [AGENTS.md §6](../../AGENTS.md), pruebas del adaptador y de las variantes afectadas. |
| Candidato | Corpus PM0, GC forzado, OOM, pila de 1 MiB y pila real del host, reentrada, cuota, cola llena, hilo incorrecto, interrupción desde otro hilo y cierre con callbacks vivos. Cero pérdidas, bloqueos o cierres inesperados. |
| Medición | Proceso vacío frente a proceso con motor, creación de contexto, verificación, primera respuesta, ejecución sostenida, callbacks, memoria incremental a 1/2/10 contextos, pausas GC, tamaño descargado e instalado y energía. Separar CLI, biblioteca, bindings e imágenes. |
| Distribución | Paquete consumido fuera del árbol, hashes, licencia, versiones, símbolos, matriz de soporte, diagnóstico de fallos, guía mínima y prueba de vuelta al último paquete e imágenes compatibles. |

Aplicar el [protocolo de medición](../plan-maestro-negu-ventaja-por-perfil.md#cómo-se-acredita-una-ventaja) con cuotas idénticas dentro de cada comparación. En teléfono registrar además SoC, SO, frecuencia de pantalla, batería, estado térmico e instrumentación. Conservar las muestras fuera de Git. No extrapolar de Linux al móvil.

**Orden de entregas.** PM0 → primer AAR y primer XCFramework → PM1 según las pruebas reales → aplicaciones físicas y cierre P0 → publicación → P2/P3. Preparar PM1 y los ejecutores desde el inicio. El prototipo de Elur puede comenzar tras PM0. Una plataforma sin pruebas conserva su estado experimental sin bloquear a las demás.

Estos lotes son propuestas. Los paquetes, la gestión de capacidades y cualquier cambio de ABI necesitan los ADR correspondientes antes de integrarse. Usar la [plantilla](../adr/0000-plantilla.md), asignar numeración al iniciar cada decisión, documentar alternativas, pruebas y coste, y separar los commits. Mantener el ciclo y los límites de [AGENTS.md](../../AGENTS.md).

## Referencias para ejecutar el plan

- Android Developers · [JNI](https://developer.android.com/ndk/guides/jni-tips), [AAR y Prefab](https://developer.android.com/build/native-dependencies), [páginas de 16 KiB](https://developer.android.com/guide/practices/page-sizes) y [políticas de Google Play](https://support.google.com/googleplay/android-developer/answer/18977446).
- Apple · [XCFramework](https://developer.apple.com/documentation/xcode/creating-a-multiplatform-binary-framework-bundle), [SwiftPM binario](https://developer.apple.com/documentation/xcode/distributing-binary-frameworks-as-swift-packages) y [App Review Guidelines §§2.5.2, 2.5.6 y 4.7](https://developer.apple.com/app-store/review/guidelines/).
- Rust · [Android](https://doc.rust-lang.org/rustc/platform-support/android.html), [iOS](https://doc.rust-lang.org/rustc/platform-support/apple-ios.html), [WASM sin SO](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html), [WASI Preview 1](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip1.html) y [WASI 0.2](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip2.html).
