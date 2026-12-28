# SDKs oficiales de Negu Engine

Todos los SDKs oficiales consumen la ABI C estable `libnegu` (`negu.h`,
versión actual **1.2.0**, retrocompatible con **1.0.0** y **1.1.0**). Ningún SDK expone
punteros físicos del heap y todos respetan afinidad de hilo y control explícito
de microtareas (`poll_jobs`).

## Diferencias de propiedad y ciclo de vida entre lenguajes

| Aspecto | C11 (`negu.h`) | C++17 (`negu.hpp`) | Python 3 (`ctypes`) | Go (`cgo`) |
| --- | --- | --- | --- | --- |
| Liberación de `Engine`/`Context`/`Module`/`InterruptHandle` | Manual (`negu_*_free`). | RAII automático (`~T()`), no copiables, solo movibles. | Context managers (`with`) y respaldo en `__del__`; llamar `close()` para liberación determinista. | `defer Close()`; orden explícito `ctx.Close()` antes de `eng.Close()`. |
| Afinidad de hilo del `Context` | Hilo creador del SO (`NEGU_ERR_WRONG_THREAD`). | Hilo creador (`negu::Error`). | Hilo OS que invoca `create_context()` (atención al GIL y a `threading.Thread`). | Obligatorio `runtime.LockOSThread()` hasta `ctx.Close()`. |
| `Module` vs `InstalledProgram` | `negu_module_install` retiene su propia referencia `Arc`; se puede liberar `NeguModule*` enseguida y desinstalar con `negu_program_uninstall`. | `NeguInstalledProgram` es un handle generacional por valor; `mod.reset()` no invalida el programa instalado. | `InstalledProgram` es un dataclass inmutable; `mod.close()` no invalida el programa instalado. | `InstalledProgram` es un struct por valor; `mod.Close()` no invalida el programa instalado. |
| Propiedad de buffers (`NeguBuffer`) | Siempre liberar con `negu_free_buffer`. | Copiados a `std::string`/`std::vector<uint8_t>` y liberados internamente. | Copiados a `bytes`/`str` y liberados en `finally`. | Copiados a `[]byte`/`string` y liberados con `defer C.negu_free_buffer`. |
| Callbacks nativos | Puntero + `user_data` + `NeguFinalizerFn` ejecutado al destruir `Context`. | `std::function` heap-allocated liberada por `native_finalizer`. | Python retiene referencias en `self._callbacks` hasta `close()`. | Tabla global sincronizada `cbTable` liberada por `neguGoFinalizer`. |
| Detección gradual de ABI 1.2 | `negu_abi_version() >= (1<<24)\|(2<<16)` y macro `NEGU_ABI_VERSION`. | `Engine::supports_abi_1_2()` + guarda `#if NEGU_ABI_VERSION`. | `Engine.supports_abi_1_2()` vía `hasattr(lib, "negu_compiled_capabilities")`. | `negu.SupportsAbi12()`. |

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
