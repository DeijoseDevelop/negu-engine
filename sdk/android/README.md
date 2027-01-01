# Negu para Android · experimental

Elige un AAR Core T1 por aplicación. `runtime` solo ejecuta imágenes verificadas. `compiler` también permite compilar fuente mediante la [ABI C 1.3](../../crates/negu-ffi/include/negu.h). La selección se realiza al construir el paquete. Las dos variantes incluyen ARM64 y x86-64 para API 24 o posterior. La API mínima es una configuración de compilación pendiente de prueba en el dispositivo correspondiente.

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

## Sesiones persistentes

[NeguSession](src/main/java/dev/negu/NeguSession.kt) conserva un programa instalado en un contexto Core. Cada instancia tiene su propio `HandlerThread`. El constructor copia la imagen y encola la verificación y el registro de callbacks. Si la apertura falla, la primera operación devuelve el fallo y se solicita el cierre. El presupuesto de instrucciones predeterminado es 10 000 000 por invocación. La cola de trabajos se drena bajo control explícito del host.

Para probar con `control.nbc` del corpus, desde un hilo de trabajo ajeno al de la sesión y al de la UI:

```kotlin
val bytes = context.assets.open("control.nbc").use { it.readBytes() }
val session = NeguSession(bytes, mapOf("hostValue" to NeguCallback { 21 }))
try {
    check(session.invoke().get() == 21.0)
    check(session.readGlobal("settled").get() == "0")
    check(session.pendingJobs().get() > 0)
    session.pollJobs(16).get()
    check(session.readGlobal("settled").get() == "21")
    check(session.invoke().get() == 42.0)
} finally {
    session.closeAsync().get()
}
```

| Operación | Comportamiento |
| --- | --- |
| `invoke()` | Vuelve a ejecutar el programa e informa un resultado numérico. Una respuesta de otro tipo produce el estado 13. |
| `readGlobal(name)` | Lee una variable global como texto formateado por Negu. Sirve para inspección, no serializa objetos. |
| `pendingJobs()`, `pollJobs(limit)` | Consultan trabajos pendientes o ejecutan como máximo el límite positivo solicitado. |
| `collect()` | Solicita GC en el hilo propietario y devuelve los bytes recuperados. |
| `cancel()` | Solicita interrupción cooperativa de la operación activa. Devuelve false en reposo o durante el cierre. Una señal aceptada no garantiza que alcance una operación a punto de terminar. |
| `close()`, `closeAsync()` | Inician el mismo cierre idempotente. El primero retorna sin esperar. El futuro del segundo confirma que se liberaron los recursos nativos. |

Los futuros se completan en el hilo de la sesión o, para entradas rechazadas, en el llamador. Para actualizar una vista usa el ejecutor principal y comprueba que la ventana siga siendo la propietaria. Evita esperar futuros dentro de un callback o una continuación síncrona de la misma sesión. Cancelar el futuro de una operación pendiente permite omitirla. Para interrumpir JS que ya corre usa `session.cancel()`. Un callback Kotlin en ejecución debe retornar por sí mismo.

Los nombres de callbacks y globales están limitados a identificadores ASCII. Los callbacks reciben una lista de argumentos formateados como texto y devuelven un número, una cadena o `null` para `undefined`. El puente transporta texto en UTF-8 con longitud explícita, incluido NUL. No traspasa objetos mutables entre contextos. El callback se conserva hasta destruir el contexto. Las excepciones Kotlin se entregan al futuro tras salir de la VM. Los errores nativos se consultan mediante `NeguException.status` según [negu.h](../../crates/negu-ffi/include/negu.h), por ejemplo 4 para verificación, 7 para presupuesto y 9 para interrupción. Un estado 15 exige abrir otra sesión.

La [actividad de ejemplo](../../platforms/tests/android-app/src/main/java/dev/negu/consumer/MainActivity.kt) solicita GC cuando recibe presión de memoria y cierra al dejar de ser visible. Descarta las respuestas de la generación anterior. Al abrir otra ventana crea un contexto independiente. Solo persiste el resultado de aplicación, nunca una dirección, identificador de sesión ni valor JS. Consulta el [ADR-0126](../../docs/adr/0126-sesiones-android.md) y las [pruebas de instrumentación](src/androidTest/java/dev/negu/SessionTest.kt).


## Ruta tipada ABI 1.3

Puedes seguir usando `invoke()`, `readGlobal()` y `NeguCallback`. Para conservar
tipos y objetos, añade `typedCallbacks` y usa `invokeTyped()`,
`readGlobalTyped(name)` y `writeGlobalTyped(name, value)`. Elige una variante
del AAR por aplicación. La ruta tipada funciona con bytecode en las dos.

| Tipo | Operaciones y vida útil |
| --- | --- |
| `NeguUndefined`, `NeguNull`, `NeguBoolean`, `NeguNumber`, `NeguString` | Valores independientes. El texto se copia en UTF-8 con longitud explícita. |
| `NeguSymbol`, `NeguBigInt` | Referencias de sesión con representación textual. Conserva el símbolo para usarlo como clave. |
| `NeguObject` | `objectNew`, `get`, `set`, `has`, `delete`, `keys`, `prototype`, `setPrototype`, `callMethod`. |
| `NeguArray`, `NeguFunction` | `arrayNew`, `length`, operaciones por índice y `push`. Las funciones admiten `call` y `construct` si son constructoras. |
| `NeguArrayBuffer` | `arrayBufferNew`, `size`, `read` y `write` sobre rangos de bytes. |
| `NeguHostObject` | `hostObject` publica propiedades virtuales de nombres fijos. JS puede leerlas, enumerarlas y escribir las que tengan escritor. |

**Resultados propios.** Llama a `release()` en cada `NeguReference` que dejes de
usar, incluidos símbolos, BigInt y resultados intermedios. El cierre de la
sesión retira todas las pendientes. Una referencia liberada devuelve
`STALE_REFERENCE` aunque se reutilice su ranura. La sesión rechaza referencias
de otra sesión con `CONTEXT_MISMATCH`.

**Argumentos prestados.** Dentro de un callback tipado puedes usar
`getNow("clave")`, `setNow("clave", valor)` y `retainNow()` en el hilo
propietario. Al retornar caducan los argumentos prestados. Los resultados de
lecturas y promociones son propios. Para liberar uno desde el callback, encola
`release()` sin esperar. Nunca esperes un futuro de la misma sesión en su
hilo. Un getter puede ejecutar JS y lanzar una excepción.

```kotlin
val readId = NeguTypedCallback { args ->
    (args.single() as NeguObject).getNow("id")
}
val session = NeguSession(image, typedCallbacks = mapOf("readId" to readId))
```

Desde un hilo de trabajo externo a la sesión y a la UI, publica una propiedad
antes de ejecutar la imagen. Conserva en Kotlin solo el dato que necesita el
host. En este ejemplo el escritor acepta números.

```kotlin
var answer = 0.0
val host = session.hostObject(mapOf(
    "answer" to NeguHostProperty({ NeguNumber(answer) }, { answer = (it as NeguNumber).value })
)).get()
try {
    session.writeGlobalTyped("host", host).get()
    session.invokeTyped().get()
} finally {
    host.release().get()
    session.closeAsync().get()
}
```

### Ejemplo con interop.nbc

La siguiente sesión corta deja que el cierre libere las referencias aún vivas.

```kotlin
val session = NeguSession(image, instructionBudget = 50_000_000)
try {
    val surface = session.invokeTyped().get(10, TimeUnit.SECONDS) as NeguObject
    val nested = surface.get("nested").get(10, TimeUnit.SECONDS) as NeguObject
    nested.set("value", NeguNumber(41.0)).get(10, TimeUnit.SECONDS)
    val bump = surface.get("bump").get(10, TimeUnit.SECONDS) as NeguFunction
    check(session.collect().get(10, TimeUnit.SECONDS) >= 0)
    val answer = bump.call(surface, listOf(NeguNumber(1.0)))
        .get(10, TimeUnit.SECONDS) as NeguNumber
    check(answer.value == 42.0)
} finally {
    session.closeAsync().get(10, TimeUnit.SECONDS)
}
```

`WireValue` y `TypedBinding.dispatch` son internos y se conservan con reglas de
consumidor R8. Las pruebas de instrumentación cubren sesiones tipadas, valores
explícitos, préstamos de callback, cancelación, cierre y contadores de
referencias; la app externa minificada ejercita la misma ruta en release.
Consulta el [ADR-0128](../../docs/adr/0128-referencias-tipadas-android.md) y el [informe de interoperabilidad](../../docs/planes/informe-interoperabilidad-1.3.md).
