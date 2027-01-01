# ![Negu Engine](docs/assets/negu.svg)

<div align="center">

[![CI](https://github.com/DeijoseDevelop/negu-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/DeijoseDevelop/negu-engine/actions/workflows/ci.yml)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-b75a30?logo=rust&logoColor=white)](Cargo.toml)
[![ABI C 1.3.0](https://img.shields.io/badge/ABI_C-1.3.0-335e82)](crates/negu-ffi/include/negu.h)
[![Licencia MIT](https://img.shields.io/badge/licencia-MIT-335e82)](LICENSE)

**[Inicio rápido](#inicio-rápido) · [Integración](#integración) · [Perfiles](#perfiles) · [Arquitectura](#arquitectura) · [Laboratorio](#laboratorio) · [Documentación](docs/README.md)**

</div>

**Negu Engine** es un motor ECMAScript embebible escrito en Rust. Ejecuta JavaScript desde la línea de comandos o incorpóralo a aplicaciones en Rust, C, C++, Python y Go.

- **Compilador opcional.** Distribuye bytecode `.nbc` que el motor verifica al cargarlo.
- **Control por instancia.** Limita la memoria y las instrucciones, y decide cuándo procesar las microtareas.
- **Portabilidad.** El núcleo usa `no_std` + `alloc`. El [workspace principal](Cargo.lock) solo incluye crates propios.

## Inicio rápido

Con Rust estable (edición 2024) y Cargo, ejecuta estos comandos desde la raíz del repositorio.

```sh
cargo build -p negu-cli
./target/debug/negu run \
  benchmarks/workloads/rules-short.js \
  --budget 100000 --heap-limit 16M
```

La salida **`59,1704`** indica que la [regla de decisión](benchmarks/workloads/rules-short.js) aprueba 59 de los 200 registros y que las respuestas suman 1704 caracteres.

### Ejecutar el mismo programa sin compilador

La CLI genera el bytecode en la máquina de desarrollo. El [ejemplo de Nano](crates/negu-engine/examples/nano.rs) solo necesita ese archivo para obtener el mismo resultado.

```sh
./target/debug/negu build \
  benchmarks/workloads/rules-short.js \
  --target bytecode --strip-debug \
  -o target/rules.nbc

cargo run -q -p negu-engine \
  --no-default-features \
  --features nano --example nano \
  -- target/rules.nbc
```

<details>
<summary><strong>Explorar los 917 bytes de <code>rules.nbc</code></strong></summary>

```sh
./target/debug/negu inspect \
  target/rules.nbc
```

En este ejemplo, el [formato v1.2](crates/negu-bytecode/src/format.rs) dedica 34 bytes a la cabecera y 100 al directorio de cinco secciones. Las instrucciones de las dos funciones ocupan 454 bytes. El tamaño puede cambiar con la versión del compilador.

![Mapa del archivo a escala. Cabecera y directorio 134 B, átomos 197 B, constantes 44 B, funciones 84 B, código 454 B y excepciones 4 B.](docs/assets/rules-nbc.svg)

</details>

## Integración

### Rust

Desde tu proyecto, añade [`negu-engine`](crates/negu-engine) con `cargo add --path /ruta/a/negu-engine/crates/negu-engine`. Sustituye la ruta por la de tu copia local.

Este ejemplo simula una lectura de 82 °C en Rust. JavaScript recibe la lectura a través de `temperature()` y decide si debe encender el ventilador.

```rust
use negu_engine::{Engine, Error, Value};

fn main() -> Result<(), Error> {
    let engine = Engine::new(100_000);
    let mut ctx = engine.create_context()?;

    let sensor = Engine::make_host_callback(|_, _, _| Ok(Value::from_int32(82)));
    Engine::register_native(&mut ctx, "temperature", 0, sensor)?;

    let rule = "temperature() >= 80 ? 'encender' : 'apagar'";
    let result = engine.eval_in(&mut ctx, rule)?;
    println!("{}", ctx.format_value(result)); // encender
    Ok(())
}
```

`Engine::new(100_000)` fija el presupuesto de instrucciones. La función `temperature` solo está disponible en el contexto donde se registró.

<details>
<summary><strong>Probar la misma regla en Python</strong></summary>

Guarda el ejemplo como `sensor.py`. El [SDK de Python](sdk/python/negu) usa `ctypes` y requiere Python 3.9 o superior.

```python
from negu import Engine

with Engine(instruction_budget=100_000) as engine, engine.create_context() as ctx:
    ctx.register_native("temperature", 0, lambda ctx, this, args: ctx.number(82))
    result = ctx.eval("temperature() >= 80 ? 'encender' : 'apagar'")
    print(ctx.to_string(result))  # encender
```

Desde la raíz del repositorio, en Linux, compila la biblioteca y ejecuta el ejemplo.

```sh
cargo build --release -p negu-ffi
PYTHONPATH=sdk/python NEGU_LIB_PATH="$PWD/target/release/libnegu.so" python3 sensor.py
```

</details>

### ABI C y SDK

La [ABI C 1.3.0](crates/negu-ffi/include/negu.h) de `libnegu` conserva la compatibilidad con clientes 1.0, 1.1 y 1.2. Añade objetos, propiedades, arrays, funciones, referencias persistentes con generación, `ArrayBuffer`/`TypedArray` y objetos del host; el [informe de interoperabilidad](docs/planes/informe-interoperabilidad-1.3.md) y [ADR-0127](docs/adr/0127-interoperabilidad-nativa-abi-1-3.md) documentan la matriz por lenguaje y la migración. Los ejemplos muestran cómo instalar un programa, invocarlo varias veces, interrumpir la ejecución y liberar los recursos.

| Lenguaje | Interfaz | Ejemplo completo |
| --- | --- | --- |
| C11 | [`negu.h`](crates/negu-ffi/include/negu.h) | [lifecycle.c](sdk/c/examples/lifecycle.c), [interop.c](sdk/c/examples/interop.c) |
| C++17 | [`negu.hpp`](sdk/cpp/include/negu.hpp) con RAII | [lifecycle.cpp](sdk/cpp/examples/lifecycle.cpp), [interop.cpp](sdk/cpp/examples/interop.cpp) |
| Kotlin/Android | [`NeguSession`](sdk/android/README.md) | [ruta tipada](sdk/android/README.md#ruta-tipada-abi-13) |
| Python 3.9+ | [`ctypes`](sdk/python/negu) | [lifecycle.py](sdk/python/examples/lifecycle.py) |
| Go 1.22+ | [`cgo`](sdk/go/negu.go) | [main.go](sdk/go/examples/lifecycle/main.go) |

### Core portable y ABI 1.3

El [ADR-0123](docs/adr/0123-control-portable-core.md) introduce pruebas compartidas y adaptadores de host; [ADR-0127](docs/adr/0127-interoperabilidad-nativa-abi-1-3.md) amplía la ABI a 1.3.0 con 87 símbolos exportados en Linux. Ambos paquetes usan Core T1 sin JIT. Elige uno por aplicación.

| Variante | Construcción de libnegu desde la raíz | Qué acepta |
| --- | --- | --- |
| `runtime` | `cargo build --release -p negu-ffi --no-default-features --target-dir target/portable/desktop/runtime` | Imágenes verificadas. La fuente devuelve `NEGU_ERR_COMPILER_DISABLED`. Los intentos de compilación dinámica con `eval` o `Function` producen una excepción JS. |
| `compiler` | `cargo build --release -p negu-ffi --target-dir target/portable/desktop/compiler` | Las mismas imágenes, fuente y generación dinámica de código. |

En Linux con systemd, antepón `scripts/limit-load.sh` a cada comando y ejecútalos en serie. Usa `release` para capturar pánicos en la frontera C. El perfil `release-size` aborta ante un pánico.

1. Al cargar una biblioteca dinámicamente, consulta `negu_abi_version` antes de resolver los símbolos 1.3. La [sonda C](platforms/tests/portable/probe.c) muestra cómo rechazar bibliotecas 1.1/1.2 sin resolver símbolos ausentes. Inicializa `struct_size` con el tamaño del tipo y consulta `negu_compiled_capabilities` y `negu_context_capabilities` para conocer el paquete y el contexto efectivos.
2. En el hilo propietario, carga con `negu_module_load_nbc`, instala con `negu_module_install` e invoca con `negu_program_invoke`. El host decide cuándo drenar las promesas con `negu_poll_jobs`. Enraíza valores antes de reentrar y libera los mensajes de `negu_context_last_error_info` con `negu_free_buffer`.
3. Para cancelar desde otro hilo usa `NeguInterruptHandle`. Espera el retorno, retira el programa y libera el contexto en su hilo de origen. Descarta los identificadores de la sesión cerrada. El [consumidor C11](platforms/tests/portable/contract.c) prueba este ciclo con ambas variantes.

En C, protege los valores que deban sobrevivir a una asignación o reentrada con un ámbito de raíces o `negu_ref_new`. En C++ usa `negu::RootScope` o `negu::Persistent`. El identificador opaco de un contexto permanece estable al mover el wrapper C++. Todos los objetos del contexto caducan al cerrarlo. Para un proxy, la lectura ejecuta únicamente `get`. Solicita `has` aparte si necesitas comprobar la presencia de la propiedad.

El [SDK experimental de Android](sdk/android/README.md) ofrece `Negu.runNumber` para una imagen síncrona por contexto. Para conservar estado y ejecutar callbacks, [NeguSession](sdk/android/README.md#sesiones-persistentes) instala una imagen, controla la cola de promesas y permite cancelar y cerrar desde la UI. El [módulo Prefab](sdk/android/README.md#prefab-y-cmake) comparte una sola biblioteca por arquitectura entre JNI, C11 y C++17. La [aplicación Kotlin independiente](platforms/tests/android-app/README.md) muestra cómo consumir un único AAR local y probar el APK minificado desde un AAB. El [paquete Swift](sdk/swift/) es una plantilla pendiente de validación en Apple. Consulta el [registro de compatibilidad](platforms/tests/portable/README.md) para ver qué servicios del host siguen fuera de la ABI.

La [guía de distribución](platforms/README.md) cubre Linux, Windows y macOS, el empaquetado de la biblioteca estática y dinámica y su integración con CMake y `pkg-config`.

## Perfiles

**Core** es el perfil predeterminado. Los tres perfiles comparten la misma máquina virtual.

| Perfil | Capacidades | Host mínimo |
| --- | --- | ---: |
| **Nano** | Bytecode externo, biblioteca esencial y ejecución T0 | 782&nbsp;952&nbsp;B |
| **Core** | Fuente y bytecode, módulos ES, promesas, generadores, colecciones y T0/T1 | 1&nbsp;705&nbsp;248&nbsp;B |
| **Full** | Core con depuración síncrona, variables locales y mapas de código fuente v3 | 1&nbsp;707&nbsp;712&nbsp;B |

Los tamaños corresponden al ejecutable [`minimal_host`](crates/negu-engine/examples/minimal_host.rs) en Linux x86-64, revisión `e6958cc`, con `release-size`. El [informe de tamaños](benchmarks/certificacion-perfiles-af.md#27-tamaños-release-size-y-artefactos-nbc) separa la CLI, las bibliotecas y el bytecode.

**Si solo quieres retirar el compilador**, puedes conservar Core con `default-features = false`. Nano reduce además la biblioteca disponible y excluye, entre otros, `Promise`, `Map`, `BigInt` y los módulos ES. Consulta los [contratos de cada perfil](docs/perfiles.md) o ejecuta `./target/debug/negu --profiles`.

## Arquitectura

![El compilador traduce JavaScript a bytecode. Tanto ese bytecode como los archivos externos pasan por el verificador antes de llegar a la máquina virtual.](docs/assets/ejecucion.svg)

El [compilador](crates/negu-compiler) convierte el código fuente en instrucciones para una máquina de acumulador. El [verificador](crates/negu-bytecode/src/verify.rs) comprueba el contenedor y sus instrucciones antes de que la [VM](crates/negu-vm) reciba el programa.

**T0** es el intérprete de referencia. **T1** añade cachés adaptativas para operaciones frecuentes, como leer una propiedad. Ambos comparten la [representación de valores](crates/negu-runtime), el [recolector de marcado y barrido](crates/negu-gc) y la [biblioteca del perfil](crates/negu-builtins).

<details>
<summary><strong>Qué controla la aplicación anfitriona</strong></summary>

El núcleo carece de DOM, APIs de Node.js y acceso directo a archivos o a la red. La aplicación proporciona las capacidades externas de cada contexto a través de la [API de Rust](crates/negu-engine/src/lib.rs).

| Operación | API |
| --- | --- |
| Exponer una función nativa o resolver módulos ES | `register_native` · `ModuleLoader` |
| Reutilizar un programa verificado | `load_nbc` → `install_module` → `invoke` → `uninstall` |
| Procesar hasta un número determinado de microtareas en orden FIFO | `poll_jobs` |
| Solicitar la cancelación desde otro hilo | `InterruptHandle` |
| Consultar el uso de memoria y los ciclos del recolector | `heap_diagnostics` |

[Pruebas de control del anfitrión](crates/negu-engine/tests/phase4_host.rs) · [Pruebas de límites y recuperación](crates/negu-engine/tests/embedder_safety.rs)

</details>

La [compilación nativa AOT](backends/negu-aot/README.md) con LLVM o Cranelift es opcional. El [piloto JIT de Performance](docs/performance.md) sigue en fase experimental y está desactivado en Nano, Core y Full.

## Laboratorio

La [primera campaña AL–AO](benchmarks/al-ao.md) registra el barrido de
FixedNano, las mediciones de la ABI C, los costes de herramientas y AOT y
la retirada selectiva del piloto T2. Las metas por rival siguen abiertas.

El [informe AH–AK](benchmarks/ah-ak.md) documenta los experimentos de arranque, memoria, llamadas y compilación por perfil.

### Conformidad con ECMAScript

Negu aún no implementa todo ECMAScript. La [evaluación de Test262](docs/adr/0107-conformidad-test262-excepciones-clases-y-builtins.md#4-evidencia) usa la revisión `3bdf15a6e251`. Nano cubre 17 directorios y los otros perfiles, 31. Los porcentajes excluyen las pruebas omitidas.

| Perfil | Aprobadas / ejecutadas | Porcentaje |
| --- | ---: | ---: |
| [Nano](conformance/nano_passlist.txt) | 13 706 / 16 225 | 84,47 % |
| [Core](conformance/regression_passlist.txt) | 29 506 / 37 148 | 79,43 % |
| [Full](conformance/regression_passlist.txt) | 29 506 / 37 148 | 79,43 % |

En una [prueba independiente con 50 bibliotecas](docs/adr/0108-ampliacion-corpus-50-bibliotecas.md), T0 y T1 reprodujeron las **50 salidas de referencia en UTC**. En la zona horaria local coincidieron 48. `dayjs` y `fecha` dieron resultados distintos porque `Date` usa UTC en el núcleo.

### Rendimiento por perfil

El [laboratorio comparativo](benchmarks/README.md) mide por separado la ejecución desde código fuente y desde bytecode. La tabla cuenta las cargas **precompiladas** en las que Negu tardó menos que la referencia en ambas sesiones, con intervalos de confianza simultáneos del 99,5 %.

| Comparación | Base | Reservadas |
| --- | ---: | ---: |
| Nano T0 frente a MicroQuickJS | 2 de 10 | 0 de 3 |
| Core T1 frente a QuickJS-ng | 2 de 10 | 0 de 4 |
| Full T1 frente a Static Hermes | 3 de 10 | 4 de 4 |

La cuarta carga reservada usa `Promise` y queda fuera de Nano. La [campaña completa](benchmarks/certificacion-perfiles-af.md) incluye tiempos, memoria, dispersión y protocolo de reproducción para la revisión `e6958cc` en Linux x86-64, AMD Ryzen 7 7730U y Rust 1.97.1.

## Desarrollo

El [control portable experimental de Core](platforms/portable.md) prepara pruebas para Android, Apple y escritorio. El [consumidor C11 externo](platforms/tests/portable/README.md) pasó en Linux x86-64 con y sin compilador, con enlace dinámico y estático. Ambas variantes pasaron instrumentación y ciclo de vida en Android 15 x86-64 con páginas de 4 y 16 KiB y en Android 16 x86-64 con páginas de 4 KiB. En [Android 16 ARM64 físico](platforms/android/pm2.md) pasaron 17/17 pruebas por variante, multiventana y APK divididos. La certificación sigue abierta.

El [plan maestro AG–AQ](docs/plan-maestro-negu-ventaja-por-perfil.md) propone metas de rendimiento, memoria y arranque frente a cada competidor. La [primera campaña](docs/plan-maestro-negu-ventaja-por-perfil.md#primera-campaña) separa el arranque de proceso de la primera respuesta del motor y del trabajo sostenido.

- [Especificación de arquitectura v4.0](Negu%20Engine%20%E2%80%94%20Especificaci%C3%B3n%20T%C3%A9cnica%20de%20Arquitectura%20v4.0.pdf) y [decisiones de arquitectura](docs/adr)
- [Guía de contribución y verificación](AGENTS.md) y [flujo de integración continua](.github/workflows/ci.yml)

---

<p align="center">
  <img src="docs/assets/pako.png" width="72" alt="Pako, el pangolín de Negu Engine" /><br />
  <a href="LICENSE">Licencia MIT</a> · © 2026 Deiver Vasquez
</p>
