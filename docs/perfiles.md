# Perfiles de Negu antes de la Fase 7

Negu permite ejecutar el mismo bytecode en tres configuraciones.
El perfil semántico, el nivel de ejecución, la presencia del compilador y las
opciones de optimización de Cargo son decisiones distintas.

| Producto | Construcción | Estado |
|---|---|---|
| Nano | `cargo build --release -p negu-engine --no-default-features --features nano --example nano` | Consolidado. El host abre un archivo y ofrece `print`. El núcleo usa T0 y la biblioteca esencial. |
| Core | `cargo build --release -p negu-cli` | Predeterminado, T0/T1. La biblioteca admite `--no-default-features` para retirar el compilador. |
| Full | `cargo build --release -p negu-cli --features full --target-dir target/lab-full` | Consolidado. Añade inspección síncrona por instrucción mediante la API Rust. |
| Performance | Investigación | Pendiente de Fase 7. No hay JIT ni una opción que lo simule. |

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
Las líneas y columnas empiezan en uno. Los nombres pertenecen a la función,
sin información de vigencia por bloque. Para imágenes externas, adjuntar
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

## Condiciones pendientes para la Fase 7

1. Completar la medición por perfil, plataforma y feature. Añadir Boa y XS con
   referencias fijadas y cargas equivalentes. Medir memoria por instancia y GC.
2. Medir y reducir las estructuras compartidas que aún retiene Nano. Validar
   un heap preasignado y contabilizar reservas auxiliares antes de prometer
   memoria fija. Comprobar ABI y paquetes independientes.
3. Perfilar llamadas, registros e IC. Aceptar cambios sólo con paridad T0,
   límites exactos y resultados repetibles. Clasificar Test262 por causa y
   característica. Validar ámbitos léxicos por PC.
4. Medir el runtime AOT reducido y alternativas de compactación preservando
   fallback, trazado de raíces y carga zero-copy. Registrar también descartes.
5. Para Performance, fijar el contrato de transición con módulo, función,
   PC, registros, acumulador, cierres, excepciones y presupuesto. Probar
   reconstrucción frente a T0 y raíces precisas en cada safepoint. Exigir
   W^X y compatibilidad de plataforma. Auditar las puertas anteriores antes de T2.
   T3 requiere estabilidad T0/T1 y evidencia de necesidad.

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

`negu --profiles` enumera los cuatro contratos de `Profile::all()` y marca el
perfil activo. `Engine::profile_spec()` describe Core o Full según la compilación.
`Nano::profile_spec()` describe el constructor T0 independiente. Las capacidades
opcionales requieren las features correspondientes. Performance está reservado
para la fase 7 y aún carece de backend JIT.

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
| Nano, 17 directorios | 11 208 (`69.1%`) | 5 003 | 15 051 | **0** |
| Core, 17 directorios | 17 104 (`56.6%`) | 13 107 | 1 051 | **0** |
| Core y Full, 31 directorios | 19 434 (`52.3%`) | 17 714 | 1 052 | **0** |

Las tasas excluyen las omisiones. La tabla de [ADR-0056](adr/0056-conformidad-fase5-object-error-typedarray-y-cobertura-por-perfil.md)
desglosa los directorios y documenta el procedimiento. El heap contabilizado
al arrancar mide 26 696 B en Nano y 63 876 B en Core en Linux x86_64.
El contexto con la feature `nano` mide 960 B. El presupuesto de 512 objetos,
512 cadenas y 1024 shapes reserva 185 344 B para las tablas y el marcado.
