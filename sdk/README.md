# SDKs oficiales de Negu Engine

Todos los SDKs oficiales consumen la ABI C estable `libnegu` (`negu.h`,
versión actual **1.3.0**, retrocompatible con **1.0.0**, **1.1.0** y **1.2.0**).
Ningún SDK expone punteros físicos del heap y todos respetan afinidad de hilo y
control explícito de microtareas (`poll_jobs`). El alcance de 1.3 y la matriz de
capacidades por lenguaje se documentan en el [informe de interoperabilidad](../docs/planes/informe-interoperabilidad-1.3.md)
y en [ADR-0127](../docs/adr/0127-interoperabilidad-nativa-abi-1-3.md).

## Diferencias de propiedad y ciclo de vida entre lenguajes

| Aspecto | C11 (`negu.h`) | C++17 (`negu.hpp`) | Python 3 (`ctypes`) | Go (`cgo`) |
| --- | --- | --- | --- | --- |
| Liberación de `Engine`/`Context`/`Module`/`InterruptHandle` | Manual (`negu_*_free`). | RAII automático (`~T()`), no copiables, solo movibles. | Context managers (`with`) y respaldo en `__del__`; llamar `close()` para liberación determinista. | `defer Close()`; orden explícito `ctx.Close()` antes de `eng.Close()`. |
| Afinidad de hilo del `Context` | Hilo creador del SO (`NEGU_ERR_WRONG_THREAD`). | Hilo creador (`negu::Error`). | Hilo OS que invoca `create_context()` (atención al GIL y a `threading.Thread`). | Obligatorio `runtime.LockOSThread()` hasta `ctx.Close()`. |
| `Module` vs `InstalledProgram` | `negu_module_install` retiene su propia referencia `Arc`; se puede liberar `NeguModule*` enseguida y desinstalar con `negu_program_uninstall`. | `NeguInstalledProgram` es un handle generacional por valor; `mod.reset()` no invalida el programa instalado. | `InstalledProgram` es un dataclass inmutable; `mod.close()` no invalida el programa instalado. | `InstalledProgram` es un struct por valor; `mod.Close()` no invalida el programa instalado. |
| Propiedad de buffers (`NeguBuffer`) | Siempre liberar con `negu_free_buffer`. | Copiados a `std::string`/`std::vector<uint8_t>` y liberados internamente. | Copiados a `bytes`/`str` y liberados en `finally`. | Copiados a `[]byte`/`string` y liberados con `defer C.negu_free_buffer`. |
| Callbacks nativos | Puntero + `user_data` + `NeguFinalizerFn` ejecutado al destruir `Context`. | `std::function` heap-allocated liberada por `native_finalizer`. | Python retiene referencias en `self._callbacks` hasta `close()`. | Tabla global sincronizada `cbTable` liberada por `neguGoFinalizer`. |
| Detección gradual de ABI | `negu_abi_version() >= (1<<24)\|(n<<16)` y macro `NEGU_ABI_VERSION`. | `Engine::supports_abi_1_2()` y `supports_abi_1_3()` + guarda `#if NEGU_ABI_VERSION`. | `Engine.supports_abi_1_2()` vía `hasattr(lib, "negu_compiled_capabilities")`; 1.3 pendiente. | `negu.SupportsAbi12()`; 1.3 pendiente. |

## Contrato 1.3 y capacidades por lenguaje

La ABI 1.3 añade símbolos aditivos para objetos, propiedades, claves con
longitud explícita, símbolos, prototipos, `PropertyId`, arrays, funciones,
construcción, referencias persistentes con contexto y generación,
`ArrayBuffer`/`TypedArray`, objetos y funciones del host. Los símbolos y el
layout de 1.0 a 1.2 no cambian; `NeguValue` sigue siendo de 64 bits y un valor
no mantiene por sí solo vivo a un objeto. Consulta la tabla completa y la guía
de migración en el [informe](../docs/planes/informe-interoperabilidad-1.3.md).

| Capacidad | C11 | C++17 | Kotlin | Python 3 | Go |
| --- | --- | --- | --- | --- | --- |
| Núcleo, módulos, jobs, interrupción (1.0–1.2) | sí | sí | sí | sí | sí |
| Objetos, propiedades, prototipos y arrays | sí | sí (`Object`, `Array`, `String`) | sí (`NeguObject`, `NeguArray`) | pendiente | pendiente |
| Funciones, métodos, construcción y host functions | sí | sí (`Function`, `HostFunction`) | sí (`NeguFunction`) | pendiente | pendiente |
| Referencias persistentes con generación | sí | sí (`Persistent`) + `RootScope` | sí (referencias ligadas a sesión) | pendiente | pendiente |
| `ArrayBuffer`, `TypedArray` y copia acotada | sí | sí | `NeguArrayBuffer` con copia | pendiente | pendiente |
| Objetos del host opacos | sí | sí (`HostObject`) | `hostObject` con lectores y escritores Kotlin | pendiente | pendiente |

Ejemplos nuevos: [C11](c/examples/interop.c), [C++17](cpp/examples/interop.cpp)
y la ruta tipada de [Kotlin](android/README.md#ruta-tipada-abi-13).

### Vida útil en C y C++

El token `NeguContext *` pertenece a la biblioteca que lo creó y a su hilo
propietario. No se desreferencia ni se serializa. Los wrappers de objetos,
propiedades y raíces guardan ese token, que permanece estable al mover el
`Context`. El contexto debe seguir abierto mientras se utilicen los valores.
Un `Value` copiado sigue siendo un préstamo. Para conservarlo en un callback,
devuélvelo a JS o crea una referencia propia antes de salir.

```cpp
negu::Context ctx(engine);
negu::RootScope roots(ctx);
auto item = negu::Object::create(ctx);
roots.push(item.value());
item.set("answer", negu::Value::int32(42));
negu::Persistent saved(ctx, item.value());
roots.close();
ctx.gc_collect();
auto answer = negu::Object(ctx, saved.get()).get("answer").as_number();
saved.reset();
```

Tanto `RootScope` como `Persistent` se pueden mover y se destruyen en el
hilo del contexto. No admiten copia. Cierra los ámbitos en orden inverso
incluso si mueves un ámbito. Asignar un ámbito a otro que todavía contiene
raíces cierra el destino, así que evita reasignar un ámbito exterior mientras
uno interior siga activo. Para transferir un valor fuera de ese bloque usa
`Persistent`. Rompe los ciclos de referencias fuertes entre el host y JS.

En un objeto ordinario se distingue la ausencia de una
propiedad de un valor `undefined`. En un proxy la lectura se limita a `get`
y la presencia se consulta expresamente con `has`.

## Compilar la biblioteca nativa

```sh
cargo build --release -p negu-ffi
```

Con soporte opcional `Intl`:

```sh
cargo build --release -p negu-ffi --features intl
```

## C (C11)

Cabecera: `crates/negu-ffi/include/negu.h`.

```sh
cc -std=c11 -Icrates/negu-ffi/include crates/negu-ffi/tests/c_abi.c \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/c_abi
/tmp/c_abi
cc -std=c11 -Icrates/negu-ffi/include sdk/c/examples/lifecycle.c \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/c_lifecycle
/tmp/c_lifecycle
cc -std=c11 crates/negu-ffi/tests/legacy_abi_client.c \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/legacy_abi
/tmp/legacy_abi
```

## C++17 (header-only RAII)

Cabecera: `sdk/cpp/include/negu.hpp`.

```sh
g++ -std=c++17 -Wall -Wextra -Werror \
  -Icrates/negu-ffi/include -Isdk/cpp/include \
  sdk/cpp/tests/cpp_sdk_test.cpp \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/cpp_sdk_test
/tmp/cpp_sdk_test
g++ -std=c++17 -Wall -Wextra -Werror \
  -Icrates/negu-ffi/include -Isdk/cpp/include \
  sdk/cpp/examples/lifecycle.cpp \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/cpp_lifecycle
/tmp/cpp_lifecycle
```

```cpp
#include "negu.hpp"

negu::Engine engine;
negu::Context ctx(engine);
auto val = ctx.eval("Promise.resolve(21).then(x => x * 2); 42;");
ctx.poll_jobs();
double n = val.as_number(); // 42.0
```

## Python 3 (`ctypes`, sin dependencias externas)

Paquete: `sdk/python/negu/`. Localiza automáticamente `libnegu` en
`target/{release,debug,release-size,release-fast}/` o en la ruta indicada por
`NEGU_LIB_PATH`.

```sh
NEGU_LIB_PATH="$PWD/target/release/libnegu.so" \
  python3 -m unittest discover -s sdk/python/tests -v
NEGU_LIB_PATH="$PWD/target/release/libnegu.so" \
  python3 sdk/python/examples/lifecycle.py
```

```python
from negu import Engine, ExecutionTier

with Engine(instruction_budget=500_000, execution_tier=ExecutionTier.T1) as eng:
    with eng.create_context() as ctx:
        print(ctx.eval("20 + 22;").as_number())  # 42.0
        ctx.eval("var out = 0; Promise.resolve(7).then(x => { out = x * 6; });")
        ctx.poll_jobs()
        print(ctx.global_get("out").as_number())  # 42.0
```

## Go (`cgo`)

Paquete: `sdk/go/` (`github.com/negu-engine/negu-go`). Cada goroutine que cree y
use un `Context` debe fijar su hilo del SO con `runtime.LockOSThread()`.

```sh
cd sdk/go
CGO_CFLAGS="-I$PWD/../../crates/negu-ffi/include" \
CGO_LDFLAGS="-L$PWD/../../target/release -Wl,-rpath,$PWD/../../target/release -lnegu -lpthread -lm" \
  go test -v ./...
CGO_CFLAGS="-I$PWD/../../crates/negu-ffi/include" \
CGO_LDFLAGS="-L$PWD/../../target/release -Wl,-rpath,$PWD/../../target/release -lnegu -lpthread -lm" \
  go run ./examples/lifecycle
```

```go
runtime.LockOSThread()
defer runtime.UnlockOSThread()

eng, _ := negu.NewEngine(negu.DefaultConfig())
defer eng.Close()
ctx, _ := eng.NewContext()
defer ctx.Close()
v, _ := ctx.Eval("20 + 22;")
n, _ := v.AsNumber() // 42
```
