# SDKs oficiales de Negu Engine

Todos los SDKs oficiales consumen la ABI C estable `libnegu` (`negu.h`,
versión actual **1.1.0**, retrocompatible con **1.0.0**). Ningún SDK expone
punteros físicos del heap y todos respetan afinidad de hilo y control explícito
de microtareas (`poll_jobs`).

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
```

## C++17 (header-only RAII)

Cabecera: `sdk/cpp/include/negu.hpp`.

```sh
g++ -std=c++17 -Wall -Wextra -Werror \
  -Icrates/negu-ffi/include -Isdk/cpp/include \
  sdk/cpp/tests/cpp_sdk_test.cpp \
  -Ltarget/release -Wl,-rpath,"$PWD/target/release" -lnegu -lpthread -lm -o /tmp/cpp_sdk_test
/tmp/cpp_sdk_test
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
