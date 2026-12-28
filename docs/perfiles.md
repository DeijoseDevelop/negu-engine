# Perfiles de Negu antes de la Fase 7

Negu permite ejecutar el mismo bytecode en tres configuraciones.
El perfil semántico, el nivel de ejecución, la presencia del compilador y las
opciones de optimización de Cargo son decisiones distintas.

| Producto | Construcción | Estado |
|---|---|---|
| Nano | `cargo build --release -p negu-engine --no-default-features --features nano --example nano` | Consolidado. El host abre un archivo y ofrece `print`. El núcleo usa T0 y la biblioteca esencial. |
| Core | `cargo build --release -p negu-cli` | Predeterminado, T0/T1. La biblioteca admite `--no-default-features` para retirar el compilador. |
| Full | `cargo build --release -p negu-cli --features full --target-dir target/lab-full` | Consolidado. Añade inspección síncrona por instrucción mediante la API Rust. |
| Performance | Investigación | Piloto T2 separado. El motor distribuido permanece sin JIT. |

## Flujo de Nano

El proceso de construcción puede estar en otra máquina. El host receptor
sólo necesita el ejecutable Nano y un archivo compatible.

```sh
cargo build --release -p negu-cli
target/release/negu build benchmarks/workloads/closures.js --target bytecode --strip-debug -o target/closures.nbc
cargo build --release -p negu-engine --no-default-features --features nano --example nano
target/release/examples/nano target/closures.nbc
```

La salida esperada es `3001579`. La biblioteca ofrece `Nano::new`, `run`,
`run_module`, `register_native`, `interrupt_handle` y `heap_diagnostics`.
La instancia conserva su estado entre ejecuciones. Cada carga registra un módulo
y consume parte del límite por instancia.

La feature aditiva `nano` expone el constructor. Usar `Engine::new` sigue
creando Core. Para comprobar que el compilador está ausente se construye el
ejemplo en una invocación aislada de Cargo. T0 se inicializa sin caché.
El ejecutable aislado omite el despacho T1 y moderno (ADR-0041). El contexto omite el estado moderno de símbolos, módulos y eval.
Los prototipos modernos se omiten en Nano (ADR-0040). El límite de heap actual permite
OOM controlado. Un buffer fijo requiere trabajo adicional.

El verificador infiere requisitos de tablas, constantes, indicadores de función
e instrucciones, incluidas las funciones anidadas. La carga en Nano rechaza
BigInt literal, RegExp literal, generadores, async y enlaces ES antes de ejecutar.
El acceso dinámico a un global ausente conserva la semántica habitual de JS.
El constructor Function carece de compilador dinámico. Las capacidades que
registre el host siguen siendo responsabilidad de éste.

## Depuración de Full

Con `negu-engine --features full`, el host instala el callback en su contexto.
Este fragmento interrumpe la ejecución antes de la primera instrucción de la
línea 12.

```rust
use core::ops::ControlFlow;
ctx.set_debug_hook(|frame| {
    if matches!(frame.location(), Some((12, _))) {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
});
```

El host puede detenerse dentro del callback para inspeccionar los registros y
el acumulador. Al retornar `Continue` se ejecuta la instrucción. `Break` termina
la ejecución con `Interrupted` y no deja una continuación reanudable. Las
posiciones proceden de DEBUG y son opcionales. Con `eval_in_with_debug(&mut ctx, source, Some(SourceMap::parse(json)?))`
se pueden consultar `original_location()`, `locals()` y `local_by_name("x")`.
Las líneas y columnas empiezan en uno. Cada `LocalVarSpan` indica registro e intervalo
`[start_pc, end_pc)` del ámbito. En caso de sombreado se muestra solo el
nombre más interno, incluso antes de inicializarse. Para imágenes externas, adjuntar
el mapa y `DebugLocalInfo` al cargar con `load_module_with_debug`.
`clear_debug_hook` retira el callback. `intl` y `aot-hooks` son independientes.

## Validación y medición

```sh
cargo test -p negu-engine --features nano,full --test profiles --test debug
cargo check -p negu-engine --no-default-features --features nano --target wasm32-unknown-unknown
cargo run -p negu-lab -- measure --tier t0 negu negu-nano negu-full
cargo run -p negu-lab -- measure --tier t1 negu negu-full
python3 benchmarks/experiments/profile-sizes.py
```

Nano siempre usa T0 y sólo participa en las filas precompiladas. El CLI de Core
produce sus artefactos. La compilación se mide en el host productor. La receta
de tamaños compila con `release-size` en directorios separados y comprueba la
salida para todas las cargas con y sin DEBUG. Los datos quedan en
`benchmarks/results/`. El ejemplo Nano y el CLI tienen responsabilidades
diferentes. Sus tamaños no miden el coste marginal de la biblioteca.

El [piloto T2 en Linux x86-64](../backends/negu-jit/README.md#validación-del-piloto-n-y-o) verifica publicación y retirada de código y reanudación de hojas en T0 con `jit-hooks` en pruebas y diagnósticos. Las pruebas de cuota comparan T0, T1, T2 y los dos emisores AOT. ADR-0082, ADR-0083 y ADR-0084 están propuestos. Performance sigue sin activación para aplicaciones. El [diagnóstico experimental y la matriz de Q](performance.md) separan el piloto de la ABI C (ADR-0088 propuesto).

## Puertas para la Fase 7

[`ADR-0080`](adr/0080-dictamen-apertura-fase-7-y-piloto-t2.md) emite el dictamen
**favorable (condicionado por plataforma)** de la Etapa `L` sobre `cca0f11`,
auditando las siete condiciones (`AU1`–`AU4`, conformidad Test262, memoria y
perfiles, variaciones históricas `A4`, brecha T1 vs. nativo, contrato de
reanudación T0/T1 y aislamiento) y fijando el presupuesto del piloto T2 en
`backends/negu-jit/` para **Linux x86-64**. Nano, Core y Full conservan
`has_jit = false` y cero dependencias JIT. Las otras cinco plataformas
(`Linux ARM64`, `Windows x86-64`, `Windows ARM64`, `macOS ARM64`,
`macOS x86-64`) permanecen pendientes de hardware nativo hasta la Etapa `Q`.

[ADR-0059](laboratorio-0059.md) mide los perfiles, Boa, XS, el resto de
referencias y AOT en Linux. Quedan la réplica física en el resto de plataformas
P0 y la evaluación empírica de T2 (`M`–`Q`).

[ADR-0060](adr/0060-contrato-desoptimizacion-safepoints-y-puerta-fase-7.md)
define con `debug` el contrato de captura sobre un contexto T0 exclusivo.
`StackMap::build` describe todas las fronteras del módulo verificado.
`capture_deopt_at` ejecuta hasta la primera visita al punto solicitado.
El estado admite `collect()` y se consume una vez con `execute_from_deopt`.
La ejecución previa puede producir efectos aun si no se alcanza el punto.
El contrato W^X exige retirar ejecutores para escribir y sincronizar cachés
antes de publicar. Quedan la implementación nativa, la auditoría de las
plataformas y el análisis de necesidad de T2. T3 requiere estabilidad T0/T1
y evidencia de necesidad.

Con `fixed-handles`, `Nano::memory_breakdown()` devuelve los bytes de
tablas y marcado y los de almacenamiento indirecto registrado. El segundo
contador incluye capacidades de buffers y carga útil de mapas. Excluye
nodos de mapas, metadatos del asignador, átomos y reservas del host.
Además, `FixedNano` (`ADR-0069`, `ADR-0072`) opera al 100 % dentro de un
búfer `&'buf mut [u8]` propiedad del host sin asignaciones globales ni
`unsafe` en el núcleo, incluyendo verificación directa de `.nbc` crudos
mediante `install_nbc` y `run_nbc` (`verify_borrowed` sobre la Región 3
scratch). Los resultados de escritorio (`benchmarks/results/c4-fixed-nano/sweep.json`)
no certifican por sí solos una placa embebida concreta.

## Dimensionar las tablas de Nano

Activar `--no-default-features --features fixed-handles` y crear la instancia
con `Nano::with_fixed_handles(10000, HeapConfig::default(), 192, 256)`.
Los dos últimos argumentos limitan objetos y cadenas respectivamente.
Son valores de ejemplo para el experimento de [ADR-0042](adr/0042-tablas-fijas-nano.md).
Medir la carga real con `heap_diagnostics()` y consultar la reserva de las
tablas con `handle_storage_bytes()`. Los bytes vivos y los de las tablas
se solapan y no se deben sumar.

Al agotarse una tabla, Nano devuelve `Error::OutOfMemory`. Entre ejecuciones
se puede llamar a `collect_garbage()` tras consumir los valores devueltos al
host. El GC puede invalidar esos valores. Las constantes de módulos cargados
siguen vivas. Reintentar un programa puede repetir efectos ya ejecutados.

## Contrato público y presupuesto

`negu --profiles` enumera los cuatro contratos de `Profile::all()`, marca el
perfil activo y muestra las capacidades compiladas (`compiled_capabilities()`,
incluido `FixedHeapStatus`: `DynamicOnly`, `FixedHandleTablesOnly` o
`FullFixedBuffer`). En ejecución, `Nano::new` reporta `DynamicOnly`,
`Nano::with_fixed_handles`/`with_fixed_budget` reportan
`FixedHandleTablesOnly` y `fixed_nano_capabilities(&nano)` reporta
`FullFixedBuffer` (`ADR-0072`). `Engine::context_capabilities(&ctx)` y
`Nano::capabilities()` reportan la configuración efectiva del contexto (nivel,
biblioteca moderna, `eval`, módulos, `intl`, `debug_hook`, `observer`, reloj,
RNG, presupuestos y estado de heap fijo). `Engine::profile_spec()` y
`Nano::profile_spec()` se mantienen sin cambios incompatibles. Performance
sigue reservado para la fase 7 y aún carece de backend JIT (`has_jit = false`).

Para reutilizar programas verificados sin acumular raíces permanentes ni
consumir slots nuevos, `Engine::{install_module, invoke, uninstall}` y
`Nano::{install, install_module, invoke, uninstall}` operan con
`InstalledProgram` generacional (`ADR-0071`). En Core y Full,
`ProgramKind::{Script, Module}` y `Engine::{run_program, eval_es_module_nbc}`
distinguen explícitamente scripts de módulos ES (incluso vacíos); Nano
rechaza `ProgramKind::Module` con `VerifyError::RequiresModernRuntime`.

Con `fixed-handles`, `Nano::with_fixed_budget(10000, Default::default(), 512, 512, 1024)`
limita objetos, cadenas y shapes, incluyendo el arranque. `fixed_storage_bytes()`
cuenta las capacidades de las tablas y buffers de marcado. Los contenidos
indirectos siguen siendo dinámicos. Véase [ADR-0054](adr/0054-consolidacion-y-formalizacion-de-perfiles.md).

El comando `target/release/negu-test262 run --profile nano` excluye módulos,
pruebas asíncronas, features modernas explícitas y bytecode con requisitos
modernos. Core es el valor por defecto. Los denominadores difieren.

### Cobertura y memoria de arranque

| Serie | Aprobadas y tasa | Fallidas | Omitidas | Crashes |
|---|---:|---:|---:|---:|
| Nano, 17 directorios (`ADR-0077`, `conformance/nano_passlist.txt`) | 13 247 (`81.7%`) | 2 977 | 15 038 | **0** |
| Core, 17 directorios (referencia previa) | 20 177 (`66.8%`) | 10 034 | 1 051 | **0** |
| Core, 31 directorios ampliados (`ADR-0077`, `conformance/regression_passlist.txt`) | 27 773 (`74.8%`) | 9 375 | 1 052 | **0** |
| Full, 31 directorios ampliados (`ADR-0077`, `conformance/regression_passlist.txt`) | 27 773 (`74.8%`) | 9 375 | 1 052 | **0** |

## Costes marginales con `minimal_host` (`release-size`, Linux x86-64)

`crates/negu-engine/examples/minimal_host.rs` ofrece un mismo host mínimo
compilable con cualquier combinación de features (`benchmarks/results/b4-profile-costs/sizes.json`):

| Variante | Tamaño | Delta vs base |
|---|---:|---:|
| `nano` (`--no-default-features --features nano`) | 730 280 B | base Nano |
| `nano-fixed-handles` (`--no-default-features --features fixed-handles`) | 730 280 B | +0 B |
| `runtime-only` (`--no-default-features`) | 1 161 168 B | base Core sin compilador |
| `core` (predeterminado) | 1 562 136 B | +400 968 B vs `runtime-only` |
| `core-intl` (`--features intl`) | 1 587 496 B | +25 360 B vs `core` |
| `full` (`--features full`) | 1 564 232 B | +2 096 B vs `core` |
| `full-intl` (`--features full,intl`) | 1 589 624 B | +25 392 B vs `full` |
| `core-aot-hooks` (`--features aot-hooks`) | 1 590 320 B | +28 184 B vs `core` |
| Core y Full, 31 directorios | 23 048 (`62.0%`) | 14 100 | 1 052 | **0** |

Las tasas excluyen las omisiones. La tabla de [ADR-0058](adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md)
desglosa los directorios y documenta el procedimiento. El heap contabilizado
al arrancar mide 26 696 B en Nano y 68 083 B en Core en Linux x86_64.
El contexto con la feature `nano` mide 968 B. El presupuesto de 512 objetos,
512 cadenas y 1024 shapes reserva 185 344 B para las tablas y el marcado.
