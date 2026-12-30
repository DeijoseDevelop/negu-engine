# Plan maestro de Negu Engine · Rendimiento y madurez

**Objetivo.** Reducir el tiempo que tardan las aplicaciones en arrancar y ejecutar trabajo útil en Nano, Core y Full. Medir el coste en memoria, tamaño y compatibilidad de cada mejora. Determinar cuándo compensa activar T2 de forma explícita en Performance.

Este plan continúa el [plan de perfiles y T2](plan-maestro-negu-perfiles-t2.md) desde `1b7803e770a8dd80b6177818c1710d81f7c6f3ea`. R–AF identifican paquetes de trabajo. Las fases de arquitectura se rigen por la [especificación v4.0](../Negu%20Engine%20%E2%80%94%20Especificaci%C3%B3n%20T%C3%A9cnica%20de%20Arquitectura%20v4.0.pdf), en especial §§16 y 21–24, y por [AGENTS.md](../AGENTS.md). Las metas y los experimentos de este documento son propuestas. Cada decisión técnica seguirá su propio proceso de ADR.

**Primer paso.** Ejecutar [R1](#r-diagnóstico-del-motor-compartido) y fijar las protecciones de [AC1](#ac-conformidad-ecmascript-y-bibliotecas). Repetir las diez cargas por pareja antes de modificar la VM. Al cerrar R, explicar qué parte del tiempo de `closures`, `arithmetic-loop` y `fibonacci` se puede recuperar en cada perfil, con qué incertidumbre y qué cambio ensayar primero.

[Comparativa histórica](#comparación-por-perfil) · [Protocolo](#protocolo-de-medición) · [Comandos para R](#primera-campaña-de-r) · [Comandos para AC](#primera-campaña-de-ac) · [Registro de avances](#verificación-y-registro)

| Orden de trabajo | Entrega verificable | Prioridad |
|---|---|---|
| [R](#r-diagnóstico-del-motor-compartido) + [AC](#ac-conformidad-ecmascript-y-bibliotecas) | Referencias reproducibles, costes por operación y protección de la semántica | Crítica, desde el inicio |
| [S](#s-despacho-de-t0) · [T](#t-llamadas-retornos-y-closures) · [U](#u-aritmética-y-bucles) · [V](#v-globales-y-propiedades) | Menos trabajo por instrucción, llamada, iteración y acceso en el núcleo compartido | Crítica, ordenar según R |
| [W](#w-nano-y-memoria-fija) | Nano con T0, presupuesto de memoria comprobado y arranque medido | Crítica |
| [X](#x-arrays-strings-objetos-y-biblioteca) · [Y](#y-asignaciones-y-recolección) · [Z](#z-compilador-y-bytecode) | Menos copias, presión de GC y coste de compilación y carga | Alta, según R |
| [AA](#aa-especialización-adaptativa-t1) · [AB](#ab-performance-y-promoción-a-t2) | Aislar la aportación de T1 y evaluar T2 desde aplicaciones completas | Crítica |
| [AD](#ad-necesidad-de-un-gc-generacional) · [AE](#ae-decisión-sobre-la-fase-8) | Dictamen de necesidad y de apertura de Fase 8 | Condicionada |
| [AF](#af-certificación-comparativa-por-perfil) | Informe reproducible por producto, entrada, plataforma y arquitectura | Crítica, repetir en cada hito |

## Qué queda del plan anterior

- AU1–AU4 y A–Q dejan pruebas y mediciones reutilizables. La [matriz de Q](performance.md#matriz-de-validación-nativa) cubre el piloto de Linux y Windows en x86-64 y ARM64. El [diferencial AOT de Windows](performance.md#diferencial-aot-en-windows) verificó once imágenes con dos emisores, incluida la ejecución con una instrucción menos. Esta comprobación acredita paridad funcional.
- Quedan abiertas [Q2 y Q3 en macOS](plan-maestro-negu-perfiles-t2.md#q-performance-multiplataforma) y la [validación conjunta de los seis destinos](plan-maestro-negu-perfiles-t2.md#criterios-finales). Se mantienen aplazadas por disponibilidad de ejecutores. Continuar con los cuatro destinos verificados y conservar el estado pendiente en cada informe.
- El piloto observa entradas nativas en funciones elegibles. En [Windows x86-64](../benchmarks/q-windows-x64.md) y [ARM64](../benchmarks/q-windows-arm64.md) solo `arithmetic-calls` confirmó amortización automática en esas campañas. Falta medir el beneficio en programas completos. Nano, Core y Full conservan sus [contratos](perfiles.md) y la activación de JIT y AOT sigue fuera de los valores predeterminados.
- Revisar el estado de los ADR propuestos que afecten a cada entrega. Una casilla de un experimento completado registra el resultado del ensayo. La aceptación de un ADR y la disponibilidad de una función para aplicaciones requieren sus propias comprobaciones.

## Comparación por perfil

### Referencias y metas

El contador de tiempo usa las diez cargas comunes **precompiladas**, con un proceso nuevo por muestra, incluido el arranque y excluida la compilación externa. La referencia histórica cuenta medianas menores. La meta exige confirmar la diferencia con el [protocolo de medición](#protocolo-de-medición). Publicar ambos contadores por separado.

| Perfil y configuración | Referencia principal | Menor tiempo histórico | Menor RSS histórico | Meta de tiempo confirmada |
|---|---|---:|---:|---:|
| Nano T0 | MicroQuickJS | 1/10 | 4/10 | ≥ 6/10 |
| Core T1 | QuickJS-ng | 0/10 | 2/10 | ≥ 6/10 |
| Full T1, herramientas apagadas | Static Hermes | 3/10 | 9/10 | ≥ 7/10 |
| Performance experimental | Mismo programa con T1 y promoción desactivada | Sin serie equivalente | Sin serie equivalente | ≥ 15 % menos tiempo total en dos programas repetitivos distintos |

**Procedencia.** Campaña local de `60fe2d4bf81d0b16229bfd13b53fdce8a00baf7f`, Linux x86-64, AMD Ryzen 7 7730U, informe `benchmarks/results/perfiles-60fe2d4/comparativa.md`. Son observaciones descriptivas previas a los últimos cambios. Los datos locales están fuera de Git. R1 debe renovar la medición y archivar resultados y metadatos antes de usarla para aceptar mejoras. Si falta el histórico local, reproducir desde la revisión identificada o indicar que queda sin verificar.

| Carga | Nano / MicroQuickJS | Core / QuickJS-ng | Full / Static Hermes | Experimento que orienta |
|---|---:|---:|---:|---|
| `startup` | 1,742 | 1,827 | 0,639 | Separar proceso, instalación y primera respuesta |
| `fibonacci` | 4,716 | 3,851 | 4,819 | Medir entrada, marco y retorno con recursión |
| `arithmetic-loop` | 9,266 | 4,140 | 2,156 | Cambiar globales por locales manteniendo la operación |
| `string-build` | 0,026 | 2,141 | 1,960 | Separar concatenación, aplanado y lectura |
| `array-ops` | 1,857 | 1,933 | 0,901 | Separar acceso denso, crecimiento y métodos |
| `object-shapes` | 3,641 | 1,380 | 2,173 | Variar forma y cadena de prototipos |
| `closures` | 11,591 | 4,456 | 4,048 | Separar creación, captura, invocación y acceso por índice |
| `app-bundle` | 2,434 | 1,668 | 0,862 | Separar verificación, inicialización y ejecución |
| `richards` | 4,599 | 2,124 | 4,908 | Rastrear métodos, propiedades y asignaciones |
| `deltablue` | 3,605 | 1,809 | 3,793 | Rastrear recorrido de objetos y polimorfismo |

Cada celda divide la mediana de tiempo de Negu por la de su referencia. Menos de 1 indica menor tiempo observado. Se midieron 30 procesos para `startup` y 10 para las demás cargas. Las diferencias entre columnas dependen también del motor de referencia. Para comparar el coste interno de dos perfiles, ejecutar el mismo programa en ambos con idéntico entorno.

### Dimensiones independientes

- **Nano.** Mantener MicroQuickJS con su límite documentado de 64 MiB en la serie histórica. Medir la ruta `FixedNano` aparte, con el tamaño de buffer y la cobertura declarados. Moddable XS aporta una referencia secundaria desde fuente cuando haya entradas equivalentes. Fijar JerryScript y validar su adaptador antes de incorporarlo.
- **Core.** Añadir fuente frente a QuickJS-ng y Boa. El histórico desde fuente fue 0/10 y 10/10 en tiempo respectivamente. Medir también el coste de crear contextos, reutilizar imágenes y cruzar la ABI C.
- **Full.** Repetir fuente frente a Hermes, con 3/10 en el histórico. Medir por separado herramientas apagadas, observación, depuración y AOT. Comparar Full con Core a igualdad de entrada y nivel para aislar el coste de las herramientas.
- **Performance.** Comparar con T0 para semántica y con T1 para rentabilidad. Incorporar V8, JavaScriptCore y SpiderMonkey solo tras fijar revisión, configuración y adaptador de programa completo. Publicar arranque, memoria, tiempo sostenido y energía si hay instrumentación calibrada. Una función aislada queda fuera de esta tabla.
- **Hipótesis de la v4.0 §22.** Evaluar frente a QuickJS-ng, en cargas equivalentes preseleccionadas, −30 % de pico de heap, −25 % de tamaño incremental, −30 % de arranque precompilado y +20 % de trabajo por segundo. Definir la unidad incremental y el host vacío para cada ensayo. Si falta una medida comparable, registrarla como pendiente. El RSS incluye memoria ajena al heap de JavaScript.

## Protocolo de medición

1. **Congelar antes de intervenir.** Guardar SHA completo, estado del árbol, revisión de [cada referencia](../benchmarks/engines.toml), hashes de ejecutables, cargas, salidas y artefactos, versiones de Rust y del compilador nativo, opciones, perfil, nivel, SO, CPU, frecuencia, zona horaria, memoria y restricciones. Separar cada arquitectura, sistema, cuota y familia de entrada. Volver a medir la base si cambia cualquiera de ellos.
2. **Validar el resultado.** Comparar salidas, excepciones y efectos antes de cronometrar. Conservar las [diez cargas](../benchmarks/workloads/) intactas. Crear variantes diagnósticas fuera del denominador. Un caso incompatible, agotado, incorrecto o ausente conserva su fila y queda sin acreditar. Investigar cualquier discrepancia antes de publicar ventajas.
3. **Aislar la variable.** Para cambios de VM usar los mismos bytes verificados en base y candidato. Para cambios de compilador usar el mismo runtime y guardar ambos artefactos. Separar fuente, bytecode y AOT. Medir proceso frío, primera ejecución, llamadas sobre una instancia persistente y carga sostenida por separado. Cronometrar con instrumentación desactivada y repetir aparte para explicar el resultado.
4. **Diseñar la comparación.** Propuesta inicial para R2 y AF por carga y pareja, con un piloto de ruido independiente. Fijar métrica primaria, umbral práctico, tamaño de muestra y semilla antes de medir. Partir de 30 pares de procesos independientes, 100 para arranque, con orden AB/BA equilibrado y aleatorio. Fijar el calentamiento fuera de la ventana sostenida e incluirlo en el total de aplicación. Repetir en otra sesión. Conservar errores e interrupciones con su causa.
5. **Cuantificar incertidumbre.** Publicar muestras, mediana, dispersión, p95 y p99 por motor, cociente de medianas e intervalo de confianza del 95 % por remuestreo de pares completos. Agrupar llamadas y pausas por proceso. Para el recuento de diez cargas usar intervalos simultáneos con corrección de Bonferroni, del 99,5 % por carga. Contar una mejora confirmada si en ambas sesiones el límite superior corregido es inferior a 1 y el ahorro mediano supera el margen práctico prefijado. Tratar colas con pocos datos como descriptivas.
6. **Decidir y poder revertir.** Comparar candidato/base además de Negu/referencia. Proponer inicialmente 5 % de mejora en la métrica primaria y revisar toda subida de más de 3 % en tiempo o memoria de controles. Calibrar esos márgenes con el piloto antes del ensayo. Si se confirma una regresión, retirar el cambio o justificar el intercambio por perfil mediante ADR y nueva medición. Con incertidumbre alta, registrar resultado inconcluso. Estos márgenes nunca permiten perder corrección, cuotas ni seguridad.
7. **Archivar.** Mantener resultados crudos en `benchmarks/results/` y preservarlos fuera de Git mediante artefactos con sumas de comprobación. Enlazar el informe reproducible desde el registro de la etapa. Publicar también cargas desfavorables y combinaciones no medidas. Separar tamaño de CLI, biblioteca estática, dinámica, host mínimo, bytecode, heap, RSS y memoria privada incremental.

## R. Diagnóstico del motor compartido

**Entrada.** Revisión limpia, [laboratorio](../benchmarks/README.md), listas protegidas y referencias verificadas. R decide el orden efectivo de S–Z por tiempo total recuperable y alcance entre perfiles.

- [x] **R1. Renovar la línea base.** Base `1b7803e` + [ADR-0097](adr/0097-ensayos-emparejados-negu-lab.md); 160 series `measure`, 6 campañas emparejadas AB/BA (0 inválidos, 0 discrepancias), tamaños `release-size` y manifiesto SHA-256 en [r-diagnostico.md](../benchmarks/r-diagnostico.md#1-r1--línea-base-emparejada-30-pares-100-en-startup).
- [x] **R2. Preparar ensayos emparejados.** Subcomando `negu-lab paired` (`benchmarks/lab/src/paired.rs`, [ADR-0097](adr/0097-ensayos-emparejados-negu-lab.md)) con orden AB/BA, semilla, pares completos, IC 95 % y Bonferroni 99,5 %, validación estricta, soporte de binarios locales y 5 pruebas unitarias pasando.
- [x] **R3. Atribuir el tiempo.** `phase_bench.rs` ampliado (CPU `schedstat_ns`, `poll_jobs_ns`, reutilización en misma instancia y etapas de compilación), sobrecarga de `--profile-json` (`1,214×–1,491×`) y límite PMU documentado (`perf_event_paranoid = 4`) en [r-diagnostico.md](../benchmarks/r-diagnostico.md#3-r3--fases-del-ciclo-de-vida-y-sobrecarga-del-observador).
- [x] **R4. Contar el trabajo de la VM.** Ejemplo `vm_work_profile.rs` (opcodes/pares por muestreo, `Tier1Stats`, 14 `AllocCategory`, pausas GC con reloj real y `--no-counters`). Detectados 6,46 M de fallos IC con `mega=0` en `richards`/`deltablue` y `RET->LD_UNDEF` (63,2 %) en `array-ops` ([r-diagnostico.md](../benchmarks/r-diagnostico.md#4-r4--trabajo-de-la-vm-cachés-t1-asignaciones-y-gc)).
- [x] **R5. Contrastar tres hipótesis.** `benchmarks/experiments/r5_hypotheses.py` (todas las salidas consistentes): globales = 78–86 % T0 / 37–38 % T1 en `arithmetic-loop`, creación de cierres = 1,3–2,9 %, llamadas ordinarias = 92–112 ns/call (~3× ref.) en [r-diagnostico.md](../benchmarks/r-diagnostico.md#5-r5--contraste-controlado-de-hipótesis).
- [x] **R6. Ordenar las intervenciones.** Orden empírico **V → S → T → U → X → AA → W → Y → Z** con top 3 costes por perfil, falsación y controles en [r-diagnostico.md](../benchmarks/r-diagnostico.md#6-r6--los-tres-costes-principales-por-perfil-y-orden-efectivo-de-s–z).

**Salida.** Otra persona puede reproducir la tabla, distinguir causa observada de hipótesis y repetir el primer experimento con el mismo bytecode. El cociente 11,591 de Nano sirve para priorizar la investigación de `closures`. Por sí solo no mide el coste de una captura.

| Si R confirma este patrón | Primera intervención | Control para verificar la causa |
|---|---|---|
| Coste alto por instrucción en varios bucles locales con pocas asignaciones | S, despacho | Repetir con una mezcla distinta de opcodes y el mismo número de operaciones útiles |
| Gran parte del tiempo se va al entrar y salir de funciones, incluso sin capturas | T, marcos y argumentos | Misma aridad, con y sin captura, con GC y sin presión de memoria |
| El bucle local sigue siendo lento y predominan conversiones o desbordamientos | U, operaciones numéricas | Mantener el alcance y alternar enteros, dobles y coerciones |
| El bucle local reduce gran parte del coste del global | V, resolución de nombres | Igual aritmética cambiando únicamente el lugar donde se guarda el contador |
| La mayor demora ocurre antes de la primera instrucción | W o Z, según el perfil | Separar proceso vacío, verificación, creación de contexto e instalación |
| El tiempo crece con los bytes temporales o las pausas | X o Y, según el origen | Repetir con el mismo volumen de trabajo y distinta vida de los objetos |

## S. Despacho de T0

**Depende de R.** Partir de [ADR-0074](adr/0074-optimizacion-interprete-t0-y-pools-de-ejecucion.md). El intérprete ya reutiliza reservas, mantiene el código fuera del bucle y tiene rutas rápidas de enteros.

- [x] **S1. Localizar el coste por instrucción.** Inspección `objdump` de `dispatch_until` (`24 038 → 24 699 → 25 306 B`, `70` `drop_glue::<VmError>`, derrame de `self` en Full) en [ADR-0099](adr/0099-optimizacion-bucle-despacho-t0.md) y [etapa2-nucleo-v-s-t-u.md](../benchmarks/etapa2-nucleo-v-s-t-u.md).
- [x] **S2. Ensayar una reducción cada vez.** Decodificadores `Option`, `budget` en `%rbp`, `dispatch_wide` frío, `'dispatch: loop` único y brazos fusionados desglosados (`21 937 B` Core / `21 941 B` Full / `17 729 B` Nano, `0` `drop_vmerr`, `after-v → after-s` `8/8` pesadas `confirmed_simultaneous` `0,602×–0,865×` en Core T1).
- [x] **S3. Proteger puntos observables.** Prefijo `WIDE` cubierto (`wide_prefix_hot_opcodes_across_tiers`) junto a `t0_host_control`, `debug`, `deopt_contract` y `fuzz_smoke` en verde ([ADR-0099](adr/0099-optimizacion-bucle-despacho-t0.md)).

**Salida.** Informe antes/después con el mismo bytecode en Nano y Core, repercusión en Full y control de arranque. Descartar una fusión que solo mejore el recuento de despachos o cambie la interrupción observable.

## T. Llamadas, retornos y closures

**Depende de R5.** Repetir la base tras S si cambia el despacho. Estudiar `push_call_from_regs`, [marcos](../crates/negu-vm/src/frame.rs) y celdas de captura.

- [x] **T1. Descomponer la llamada.** Micro-controles `call_simple`, `call_method` y `closure_capture` en [ADR-0100](adr/0100-marcos-ligeros-y-ruta-rapida-llamada-retorno.md) (`call_simple` Core T1 `94,6 → 73,8 ms`, `closure_capture` Nano `90,0 → 69,9 ms`).
- [x] **T2. Evaluar marcos ligeros.** `CallFrame` `Copy <= 48 B` + `frame_extras` disperso, `resize`+`copy_within` único, ruta rápida mismo módulo y `sync_call!` compacto (`dispatch_until` `sub %rsp` `-87 %` / `-93 %`, `0` regresiones en 30 combos en `after-s → after-t`).
- [x] **T3. Separar captura y escape.** Medición separada de creación frente a invocación (`closure_capture` Nano `-22,3 %`, Core T1 `-15,9 %`, Full T1 `75,4 ms`) preservando identidad y duración de `UpvalueCell`.
- [x] **T4. Estresar la vida de las raíces.** `frame_extras` trazado en `VmRoots::trace` y `root_runner_state`; `gc_rooting_zeal`, `embedder_safety`, `audit_au2` y `semantics_regression` en verde ([ADR-0100](adr/0100-marcos-ligeros-y-ruta-rapida-llamada-retorno.md)).

**Salida.** Coste por llamada y por cierre, efecto completo en `fibonacci`, `closures`, `richards` y una aplicación. Los identificadores T1–T4 de esta sección designan tareas de llamadas. Los niveles de ejecución se indican por separado.

## U. Aritmética y bucles

**Depende de R5 y se coordina con V.** Mantener los controles de alcance al evaluar [operaciones numéricas](../crates/negu-vm/src/ops.rs).

- [x] **U1. Aislar aritmética.** Micro-control flotante (5 M iters, `out=1489891.618203`) y separación entre opcodes enteros e invocaciones `slow_*` en [ADR-0101](adr/0101-rutas-rapidas-aritmetica-y-fronteras-ieee754.md).
- [x] **U2. Ensayar especialización acotada.** Opción A (17 ramas `as_number()` en línea, `+1 869 B`, Full `arith 1,068×`) descartada; Opción B (`REM_I8`/`MUL_I8` en línea + `as_number()` en `slow_*`, `+31 B`, `0` regresiones en 30 combos) adoptada ([ADR-0101](adr/0101-rutas-rapidas-aritmetica-y-fronteras-ieee754.md)).
- [x] **U3. Verificar fronteras.** `arithmetic_ieee754_and_coercion_edges_across_tiers` en Core T0/T1 y Nano T0 (`-0.0`, `i32::MIN`, `NaN`, `±Infinity`, `BigInt`, orden `valueOf`).

**Salida.** Informar tiempo por iteración y por programa, con y sin variables globales. Si el ahorro desaparece en el programa original, explicar el coste restante antes de ampliar la especialización.

## V. Globales y propiedades

**Depende de R.** Revisar `load_global_cached`, [cachés de T1](../crates/negu-vm/src/tier1.rs), formas y almacenamiento en [el heap](../crates/negu-gc/src/heap.rs).

- [x] **V1. Medir búsquedas.** Desglose R4/R5 y `vm_work_profile` de globales y fallos de IC (`richards`/`deltablue` `mega=0`) documentado en [ADR-0098](adr/0098-cache-global-por-modulo-y-sondeo-ic.md).
- [x] **V2. Reducir pasos comunes.** `global_slots` perezoso en `LoadedModule` y sondeo lineal `PROBE_LEN = 4` en `Tier1State` (`richards` get `-99,98 %`, set `-99,78 %`; `deltablue` get `-99,92 %`, set `-73,0 %`, `PropIcSlot <= 48 B`).
- [x] **V3. Invalidar correctamente.** `proto_epoch` en diccionario + `global_slot_cache_invalidation_across_tiers` (getters/setters, `writable: false`, `delete`, TDZ, `eval`, `Object.freeze(globalThis)`) en Core T0/T1 y Nano T0 ([ADR-0098](adr/0098-cache-global-por-modulo-y-sondeo-ic.md)).

**Salida.** Explicar cuánto de `arithmetic-loop`, `object-shapes`, `richards` y `deltablue` corresponde a búsquedas. Confirmar que los accesos inestables siguen siendo correctos y medir su penalización.

## W. Nano y memoria fija

**Depende de R y de los cambios compartidos aplicables de S–V.** Mantener T0, compilación externa, `no_std` y la separación de capacidades de [Nano](perfiles.md#flujo-de-nano).

- [x] **W1. Separar los dos recorridos.** `Nano` dinámico (`benchmarks/results/stage3-w/nano-phases.jsonl`) y `FixedNano` (`benchmarks/results/stage3-w/fixed_nano_sweep.txt`, 8 cargas no-AF1 en `[32..512] KiB`, `parity: true` y rechazo `promises-burst`) documentados en [ADR-0104](adr/0104-recorte-tamano-nano-y-ruta-fija.md) y [etapa3a-x-aa-w-z-y-ac6.md](../benchmarks/etapa3a-x-aa-w-z-y-ac6.md).
- [x] **W2. Optimizar dentro del presupuesto.** Descartada fusión `dispatch_wide → dispatch_cold` (`+304 B`, regresiones Zen 3); adoptada limpieza `dispatch_wide` de salida única, `compare_sort_vals`/`collapse_runs` y retirada de rama dispersa en `replace_array_from_sorted` (`mh/nano 777 912 B` final, `0` diffs semánticos en `dispatch_until`) en [ADR-0104](adr/0104-recorte-tamano-nano-y-ruta-fija.md).
- [x] **W3. Comprobar los límites.** `fixed_handles` (5/5), `fixed_nano_runtime` (3/3), `fixed_nano_zero_alloc` (4/4), `profiles` (8/8) y `check-nano-symbols.sh` en salida `0` sobre `stage2-final/nano` ([etapa2-nucleo-v-s-t-u.md](../benchmarks/etapa2-nucleo-v-s-t-u.md)). Nota: `minimal_host` Nano en `release-size` subió a `766 712 B` (`+2,41 %` vs. R1); recorte asignado a `W2`.

**Salida.** Informe Nano/MicroQuickJS en las diez cargas y anexo de memoria fija. Identificar hardware real si se certifica una placa. Conservar las mediciones de escritorio con su plataforma original.

## X. Arrays, strings, objetos y biblioteca

**Depende de R y de las guardas de V cuando se reutilicen.** Trabajar con [secuencias](../crates/negu-vm/src/sequence.rs), biblioteca y [ADR-0094](adr/0094-indices-de-array-y-proxies.md).

- [x] **X1. Arrays.** `Heap::replace_array_from_sorted`, vías densas `GET_ELEM`/`SET_ELEM` en Nano T0, `TimSort` estable y guarda de arrays congelados en `sequence_put` (`array-ops 0,318×` Nano / `0,425×` Core / `0,428×` Full vs. R1, `-5,8 MiB` RSS) en [ADR-0102](adr/0102-optimizacion-arrays-ordenacion-y-cadenas.md).
- [x] **X2. Strings.** Vía rápida `(String, String)` en `slow_add` manteniendo concatenación diferida y paridad de sustitutos (`string-build 0,008×` vs. MicroQuickJS, `0,911×` Nano / `0,931×` Core vs. Etapa 2) en [ADR-0102](adr/0102-optimizacion-arrays-ordenacion-y-cadenas.md).
- [x] **X3. Objetos y biblioteca.** Corrección `proxy_has` para índices canónicos de `ArrayStorage` y rutas rápidas sin asignaciones intermedias en [ADR-0102](adr/0102-optimizacion-arrays-ordenacion-y-cadenas.md) y [etapa3a-x-aa-w-z-y-ac6.md](../benchmarks/etapa3a-x-aa-w-z-y-ac6.md).
- [x] **X4. Verificar uso real.** `runtime_stdlib_h` (7/7), `phase5_stdlib_modern` (15/15), `audit_au1` (3/3), `gc_rooting_zeal` (12/12) y `array_sort_and_string_concat_edges_across_tiers` en Core T0/T1 y Nano T0 ([ADR-0102](adr/0102-optimizacion-arrays-ordenacion-y-cadenas.md)).

**Salida.** Desglose por método de tiempo y bytes, con casos rápidos y generales. Conservar las salidas observables de `Array.from`, `Object.fromEntries`, `Object.freeze` y las operaciones sobre proxies.

## Y. Asignaciones y recolección

**Depende de R4.** Empezar por el recolector actual y cuantificar las reservas evitables que quedan tras T y X.

- [x] **Y1. Construir el perfil de memoria.** Líneas base y posteriores en `benchmarks/results/stage3-y/{before,after}/` (`memory_gc` y `multi_instance` `1, 10, 100` `empty` y `shared`) en [ADR-0106](adr/0106-compactacion-shapes-atomos-y-politica-gc.md).
- [x] **Y2. Reducir presión.** `ShapeTransitions`, `DictState` opcional, `transition_add` exacto y `AtomTable` abierto con `flags: Vec<u8>` O(1) (`empty` `100` Core: `464,60 → 256,20 KiB/ctx`, `-44,9 %`; `shared`: `-43,7 %`); comparada política GC predeterminada frente a `adaptive 256 300` (se conserva predeterminada) en [ADR-0106](adr/0106-compactacion-shapes-atomos-y-politica-gc.md).
- [x] **Y3. Validar sesiones largas.** `one_million_await_suspensions_bounded_heap` (`1 000 000` `await`, `0,93 s`, `71 031 B` / `497` objs / `167` ciclos idénticos en 4 ventanas), `audit_au2` (4/4), `gc_rooting_zeal` (12/12) y `wasm32` en verde ([ADR-0106](adr/0106-compactacion-shapes-atomos-y-politica-gc.md)).

**Salida.** Evaluar la hipótesis previa de −15 % de p95 de pausa sin aumentar el pico y −20 % de memoria privada incremental en contextos inactivos. Publicar el coste residual que alimenta AD incluso si no se alcanzan esas cifras.

## Z. Compilador y bytecode

**Depende de R3.** Separar las rutas de [compilación](../crates/negu-compiler/src/), [verificación](../crates/negu-bytecode/src/) e instalación.

- [x] **Z1. Medir por fase y sección.** `compile_profile`, `nbc_report`, `phase_bench app-bundle` y `.nbc` base/candidato archivados en `benchmarks/results/stage3-z/{before,after}/` ([ADR-0105](adr/0105-peephole-codegen-y-auditoria-bytecode.md)).
- [x] **Z2. Comparar alternativas.** Peephole en `FnBuilder` sensible a destinos de salto (`app-bundle -1 444` insns / `-8,75 %`, `-20,0 %` `verify_ns`, `-14,8 %` `install_ns`, `deltablue 0,971×` Nano / `0,974×` Core sobre runtime fijo) y auditoría de `verify.rs` sin cambios de formato en [ADR-0105](adr/0105-peephole-codegen-y-auditoria-bytecode.md).
- [x] **Z3. Defender las entradas.** Pruebas unitarias en `negu-compiler` (`4/4`), `verifier_fuzz` (`8/8`, compatibilidad v1.0/v1.1/v1.2), `compiler_opt_differential`, `installed_program`, `fuzz_smoke`, `audit_au3` y `semantics_regression` en verde ([ADR-0105](adr/0105-peephole-codegen-y-auditoria-bytecode.md)).

**Salida.** Medir por separado las hipótesis de −10 % en carga y verificación y −5 % en tamaño sin datos de depuración. Informar latencia hasta el primer resultado, memoria del compilador y coste adicional en T0/T1 de cualquier codificación nueva.

## AA. Especialización adaptativa T1

**Depende de S–V y R4.** Repetir la base de T0 tras las optimizaciones compartidas. Partir de la [reserva tardía y política de cachés existente](adr/0075-especializacion-t1-reserva-tardia-y-politica-ic.md).

- [x] **AA1. Medir rentabilidad por sitio.** Diagnóstico `vm_work_profile` de `set_misses` residuales en `overflow` (`deltablue 132 778`, `richards 2 638`) y coste de offsets `debug_state` en Full ([ADR-0103](adr/0103-ic-transicion-desbordamiento-y-paridad-full.md)).
- [x] **AA2. Ensayar especializaciones selectivas.** `Heap::set_slot_transition` atómico + `inline_store_overflow_transition` (`deltablue set_misses -83,4 %`, `richards -82,3 %`) y `debug_state` en caja al final de `VmContext` (`object-shapes` Full/Core `1,048× → 0,957×`) en [ADR-0103](adr/0103-ic-transicion-desbordamiento-y-paridad-full.md).
- [x] **AA3. Validar las transiciones.** `phase5_tier1` (7/7, incl. `overflow_slot_transition_ic_and_invalidation`), `deopt_contract` (5/5), `full_tools_j` (4/4), `debug` (4/4) y `check-nano-symbols.sh` en verde ([ADR-0103](adr/0103-ic-transicion-desbordamiento-y-paridad-full.md)).

**Salida.** Tabla por carga de T0 actualizado, T1 anterior y candidato, en frío y en régimen estable. Evaluar +10 % de trabajo sostenido en las cargas elegidas y el margen previo del 5 % de Full frente a Core con diagnóstico apagado. Medir aparte el coste con herramientas activas.

## AB. Performance y promoción a T2

**Depende de AA, de las protecciones de AC y de la validación de cada destino.** Usar el [piloto aislado](../backends/negu-jit/README.md) y el [dictamen de apertura de Fase 7](adr/0080-dictamen-apertura-fase-7-y-piloto-t2.md). Mantener la activación explícita y el retorno al intérprete.

- [x] **AB1. Repetir los controles de P.** Revalidado en Linux x86-64 (`benchmarks/results/stage4-ab/ab1-promotion-sweep.tsv` y `benchmarks/results/p-cost-20261229T222947.974917Z/`, `0` divergencias de cuota/salida, `ADR-0110`).
- [x] **AB2. Medir cobertura útil.** `ab2_coverage` sobre 16 cargas no reservadas (`benchmarks/results/stage4-ab/ab2-coverage.txt`, `ADR-0110`): `AC6` y las 10 cargas base dan `0,0 %` de cuota host-invocable; multifunción `ADR-0080` `stable-i32` logra `forced +85,59 %` / `auto +64,29 %` (`0` deopts, `2` fns) y `overflow-retire-all` cae a `-1,01 %`/`-0,44 %` por `retire_all()`.
- [x] **AB3. Comprobar las transiciones.** Revalidado sobre `f42b540` (`benchmarks/results/stage4-ab/ab3-transition-f42b540.log`, evidencia `o5-1798588851340692122`): `transition -- --include-ignored` `7/7` (11 imágenes idénticas entre T0, T1, T2 forzado, LLVM AOT y Cranelift AOT) y `pilot_m` `9/9` incl. test multifunción (`ADR-0110`).
- [x] **AB4. Calcular rentabilidad.** Campaña `p-cost-20261229T222947.974917Z` (`ADR-0110`): solo `arithmetic-calls` cumple (`forced +89,43 % [87,99, 90,03]`, `auto +77,18 % [73,46, 79,24]`, cruce `34`, `5 104 B`); el resto de cargas no acredita amortización.
- [x] **AB5. Decidir por destino.** [ADR-0110](adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md) y [q-linux-x64.md](../benchmarks/q-linux-x64.md): **no activar** Performance para aplicaciones (`has_jit = false` en Nano/Core/Full); Linux x86-64/ARM64 y Windows x64/ARM64 restringidos/experimentales; macOS ARM64/x64 aplazados.

**Salida.** Una ficha por [Linux x86-64](../benchmarks/q-linux-x64.md), [Linux ARM64](../benchmarks/q-linux-arm64.md) y cada arquitectura de Windows, con alcance, límites, decisión de activación y reversión. Los resultados de una plataforma no habilitan otra. Conservar macOS pendiente. El cierre de esta evaluación admite mantener T2 experimental.

## AC. Conformidad ECMAScript y bibliotecas

**Empieza con R y acompaña cada entrega.** El 95 % es una meta de las selecciones congeladas de [Test262](../conformance/test262.toml) en `3bdf15a6e251c469fea90cc613486b84272785a7`. La tasa se calcula sobre archivos ejecutados en cada perfil. La cobertura total de ECMAScript sigue abierta.

| Perfil | Directorios | Aprobadas / ejecutadas | Tasa | Fallidas | Omitidas | Cierres inesperados | Mínimo para 95 % | Por recuperar |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Nano | 17 | 13 358 / 16 224 | 82,33 % | 2 866 | 15 038 | 0 | 15 413 | 2 055 |
| Core | 31 | 27 952 / 37 148 | 75,24 % | 9 196 | 1 052 | 0 | 35 291 | 7 339 |
| Full | 31 | 27 952 / 37 148 | 75,24 % | 9 196 | 1 052 | 0 | 35 291 | 7 339 |

**Procedencia.** Barrido de `0b649de` en Linux x86-64, [ADR-0094](adr/0094-indices-de-array-y-proxies.md) e informe local `benchmarks/results/perfiles-60fe2d4/post/proxy/informe.md`. Los conjuntos adicionales de Core y Full dieron 21/25 en `built-ins/AggregateError` y 114/334 en `language/module-code`, con 267 omisiones en este último. Mantenerlos separados. Revalidar todos los recuentos en AC1.

| Lote inicial según fallos históricos | Nano | Core | Full | Qué aislar primero |
|---|---:|---:|---:|---|
| `language/statements` | 698 | 1 886 | 1 886 | Alcance, control de flujo y errores tempranos |
| `language/expressions` | 460 | 1 805 | 1 805 | Referencias, clases, evaluación y coerción |
| `built-ins/RegExp` | Fuera de selección | 1 299 | 1 299 | Sintaxis, flags y comportamiento de los métodos |
| `built-ins/Array` | 386 | 552 | 552 | Índices, descriptores e iteración |
| `built-ins/TypedArray` y `built-ins/DataView` | Fuera de selección | 878 | 878 | Validación, conversión y límites del buffer |
| `built-ins/Object` | 412 | 308 | 308 | Claves, prototipos y descriptores |
| `built-ins/String` | 260 | 306 | 306 | Unicode, conversión y métodos |

Los dos directorios de lenguaje suman 3 691 fallos en cada perfil moderno. Aun recuperándolos todos faltarían 3 648 para el objetivo. La prioridad dentro de cada lote depende de causas compartidas, casos recuperables y usos reales. Un directorio puede contener muchas causas diferentes.

- [x] **AC1. Congelar identificadores.** Línea base `1b7803e` verificada con 0 pérdidas y 0 cierres inesperados en Nano (`13 358/16 224`), Core (`27 952/37 148`) y Full (`27 952/37 148`, idéntico a Core), más `--write-status-tsv` con estado y motivo por identificador en `benchmarks/results/ac1-baseline/` ([r-diagnostico.md](../benchmarks/r-diagnostico.md#2-protecciones-ac1-ac2-ac5-y-ac6-base)).
- [x] **AC2. Mantener estabilidad.** `audit_au3` (17/17) y `embedder_safety` (4/4) pasaron en debug y release con pila de 1 MiB bajo Rust `1.97.1` y `1.100.1` ([r-diagnostico.md](../benchmarks/r-diagnostico.md#2-protecciones-ac1-ac2-ac5-y-ac6-base)).
- [x] **AC3. Atacar causas compartidas.** Lotes 1–2 en [ADR-0107](adr/0107-conformidad-test262-excepciones-clases-y-builtins.md) (`stage3b-test262`): lexer estricto para separadores numéricos, palabras reservadas en `bump_contextual_ident` y `FunctionExpression` `[~Yield, ~Await]`, `Function.length` con `DEF_METHOD` flag `7` sin cambiar `.nbc`, elevación de claves computadas de clase, `CHECK_OBJ_COERCIBLE` + `TO_PROP_KEY` único, `last_thrown` en `Runner` con respaldo en caja en `ModernContextState`, `string_proto`/`number_proto` `PrimitiveWrapper`, accesores Annex B de `Object.prototype`, `slow_set_elem` `!NANO`, `plain_dense` de `Array.prototype.sort` y rechazo `Symbol`/`BigInt` en `num_format_method` ([etapa3b-conformidad-y-corpus.md](../benchmarks/etapa3b-conformidad-y-corpus.md)).
- [x] **AC4. Ampliar la cobertura moderna.** Lote 3 en [ADR-0107](adr/0107-conformidad-test262-excepciones-clases-y-builtins.md): `DataView` y `Date.prototype.set*` (`coerce_index`/`coerce_number_opt`), `yield*` en `async function*` y `for await..of` nulish (`== null`) con `await` por paso según ECMA-262 §15.5.5, y tablas `#![no_std]` compactas en `RegExp` (12 scripts, alias `General_Category`, 19 propiedades binarias, pares sustitutos UTF-16 `u`/`v` y `\u{...}`). Propiedades Unicode adicionales (`390` fallos) e internacionalización completa permanecen fuera del núcleo compacto ([etapa3b-conformidad-y-corpus.md](../benchmarks/etapa3b-conformidad-y-corpus.md)).
- [x] **AC5. Ampliar el corpus a 50 bibliotecas.** [ADR-0108](adr/0108-ampliacion-corpus-50-bibliotecas.md) (`tests/libraries/manifest.json`): `50` bibliotecas JS puras de archivo único fijadas por versión y SHA-256 (más `semver@7.6.3` omitida por grafo `require` de Node), **50/50** en `TZ=UTC` (T0 y T1) y **48/50** en zona local (`dayjs` y `fecha` por `Date` UTC-0) frente a `quickjs-ng v0.19.0`, tras corregir tres bugs reales del motor (`Date` `Object.prototype.toString`, `RegExp \u{...}` + `MAX_CAPTURES 32→128` y hoisting de `FunctionDecl` en `StmtKind::Block`) en [etapa3b-conformidad-y-corpus.md](../benchmarks/etapa3b-conformidad-y-corpus.md).
- [x] **AC6. Medir JSON y plugins en el laboratorio.** `json-roundtrip` y `plugin-sandbox` (`15` pares, `0` inválidos, `benchmarks/results/stage3a-final/ac6-dirs.tsv`): Full vs. Static Hermes `2/2` simultáneas (`0,604×` y `0,520×`, RSS `4,48/4,41` vs. `9,45/9,31 MiB`), Core vs. QuickJS-ng (`1,497×`, `1,637×`), Nano vs. MicroQuickJS (`1,377×`, `1,611×`) y memoria sostenida Core (`121 725 B` / `79 757 B`) en [etapa3a-x-aa-w-z-y-ac6.md](../benchmarks/etapa3a-x-aa-w-z-y-ac6.md).
- [x] **AC7. Promover resultados.** `benchmarks/results/stage3b-test262/` sobre `3bdf15a6e251` con `0` pérdidas y `0` cierres inesperados: Nano **`13 706 / 16 225` (`84,47 %`, `+348`)**, Core y Full **`29 506 / 37 148` (`79,43 %`, `+1 554`)**, `I6` `AggregateError` `21/4/0/0` y `module-code` `116/218/267/0` (`+2`). Listas `conformance/nano_passlist.txt` (`13 706/13 706`) y `conformance/regression_passlist.txt` (`29 506/29 506` en Core y Full) promovidas y re-verificadas con `0` regresiones; la meta `95 %` sigue abierta por exclusiones deliberadas de Nano y los grupos restantes de Core en [etapa3b-conformidad-y-corpus.md](../benchmarks/etapa3b-conformidad-y-corpus.md).

**Controles del corpus.** El histórico de UTC fue 19/19 en T0 y T1. En la zona local T1 dio 18/19 por `dayjs`. Mantener ambas condiciones visibles. Reproducir `marked` 4.3.0, `immer` 10.1.1 y `ajv` 6.12.6 con registro desactivado. Documentar aparte cualquier variante que requiera una capacidad del host. Si se dispone de los bundles originales del auditor, fijarlos por hash y reproducirlos por separado.

**Salida.** La meta de corpus es 50/50 en condiciones declaradas. La conformidad se informa exclusivamente mediante Test262. El DOM, las APIs de Node, los archivos, los sockets y la consola del host permanecen fuera del núcleo.

## AD. Necesidad de un GC generacional

**Depende de Y y AC6.** En Fase 7 este bloque solo analiza el recolector actual. Cualquier prototipo generacional requiere antes una decisión favorable en AE.

- [x] **AD1. Medir supervivencia.** Feature opt-in `gc-cohort-stats` y `gc_cohort_audit` (`benchmarks/results/stage4-ad/{baseline,cohort,overhead}.txt`, [ADR-0111](adr/0111-analisis-necesidad-gc-generacional.md)): a `64 MiB`, GC es `0,00 %`–`0,77 %` en todas las cargas reales (`p99 ≤ 469 µs`), `object-shapes` `6,06 %` (`100 %` sup. joven), `await-100k` `15,80 %` (`0,15 %` sup. joven, `0` `old→young`); `gc-retained@1 MiB` satura (`96,00 %`, *thrashing*); sobrecoste de instrumentación `+3,02 %` a `+13,11 %`.
- [x] **AD2. Comparar alternativas.** [ADR-0111](adr/0111-analisis-necesidad-gc-generacional.md) y [etapa4-ab-ad-ae.md](../benchmarks/etapa4-ab-ad-ae.md): contraste de reducción de asignaciones, ajuste de *mark-and-sweep* y modelo generacional (barreras, *remembered set*, `HandleSlot`, *ephemerons*, cota de Amdahl) con dictamen de mantener *mark-and-sweep* en los cuatro perfiles.

**Salida.** Dictamen por perfil con carga afectada, objetivo de pausa incumplido, ahorro máximo plausible y coste adicional admisible. Si predominan llamadas o asignaciones evitables, volver a T o Y. Un modelo favorable permite proponer investigación a AE.

## AE. Decisión sobre la Fase 8

**Depende de AB, AC, AD y de la evidencia disponible de AF.** Respetar el cierre de Fase 7 y evaluar por separado cada línea de investigación.

- [x] **AE1. Revisar suficiencia.** Inventario sobre `60979ad` en [ADR-0112](adr/0112-dictamen-fase-8-t3-osr-y-gc.md): estabilidad T0/T1, Test262 (`84,47 %` Nano / `79,43 %` Core y Full), `AC5` `50/50` UTC, `ADR-0109`, `ADR-0110` y brechas abiertas de Fase 7 (`macOS`, re-ejecuciones post-3B ARM64/Windows y puerta `AB5`).
- [x] **AE2. Evaluar necesidad.** Evaluación cuantitativa separada para T3 (`0 %` cobertura real T2), OSR (`DECL_GLOBAL`/bucles de una entrada) y GC generacional/concurrente/compactador (`ADR-0111`) en [ADR-0112](adr/0112-dictamen-fase-8-t3-osr-y-gc.md).
- [x] **AE3. Emitir el dictamen.** [ADR-0112](adr/0112-dictamen-fase-8-t3-osr-y-gc.md) y [etapa4-ab-ad-ae.md](../benchmarks/etapa4-ab-ad-ae.md): **aplazamiento** de T3, OSR y GC generacional; **rechazo** de GC concurrente y compactador actual; criterios de abandono y pruebas de reapertura definidos; Fase 7 permanece abierta.

**Salida.** Decisión verificable. La implementación de T3, OSR y un recolector generacional, concurrente o compactador queda para planes posteriores sujetos a la apertura correspondiente.

## AF. Certificación comparativa por perfil

**Se inicia con R1.** Actualizar el informe tras S–V, W–Z, AA–AB y cada lote de AC. Entregar la evidencia intermedia a AE y consolidar el dictamen al final. El cierre de un perfil puede publicarse aunque otro siga pendiente.

- [x] **AF1. Validar con cargas reservadas.** Candidato `e6958cc` congelado antes de desellar `rules-short`, `service-steady`, `host-calls` y `promises-burst` (`benchmarks/results/stage5-af/dirs.tsv`, 2 sesiones AB/BA, 30 pares, `0` inválidos; rechazo limpio de Nano en `promises-burst.js` con `ReferenceError: Promise is not defined`): Full vs. Static Hermes `4/4` sim. (`0,516×–0,591×`), Nano vs. mquickjs `0/3`, Core vs. QuickJS-ng `0/4` ([certificacion-perfiles-af.md](../benchmarks/certificacion-perfiles-af.md#1-validación-con-cargas-reservadas-af1)).
- [x] **AF2. Auditar las parejas.** 24 corridas `negu-lab paired` (S1/S2 base `30/100`, modo fuente `15/50`, `vs R1`: Nano `10/10`, Core `10/10`, Full `10/10` IC 95 %), `phase_bench`, `multi_instance` (`269,36 KiB/ctx` `-42,0 %` vs. R1), `profile-sizes.json` (`release-size`) e hipótesis v4.0 §22 ([certificacion-perfiles-af.md](../benchmarks/certificacion-perfiles-af.md#2-auditoría-comparativa-por-perfil-af2)).
- [x] **AF3. Certificar el uso embebido.** ABI C `1.2.0` + heredada `1.0/1.1`, SDKs C11/C++17/Python 3 (`4/4`)/Go (`2/2`), `verify-package.sh` (`53` símbolos `T`), pruebas release (`profiles 8/8`, `t0_host_control 3/3`, `gc_rooting_zeal 13/13`, `fixed_* 12/12`, `debug 4/4`, `deopt_contract 5/5`, `full_tools_j 4/4`, `audit_au3 17/17`, `embedder_safety 4/4` en pila de `1 MiB`) y AOT LLVM vs. Cranelift (`8/8` cargas, `100 %` nativas, `fallback=0`, paridad exacta) ([certificacion-perfiles-af.md](../benchmarks/certificacion-perfiles-af.md#3-certificación-de-uso-embebido-y-aot-af3)).
- [x] **AF4. Publicar un dictamen por perfil.** Dictamen explícito `meta alcanzada` / `no alcanzada` / `evidencia insuficiente` para Nano, Core, Full y Performance, conformidad 3B (`84,47 %` Nano / `79,43 %` Core y Full, `AC5` `50/50` UTC), macOS aplazado y backlog priorizado en [certificacion-perfiles-af.md](../benchmarks/certificacion-perfiles-af.md#4-dictamen-final-por-perfil-af4) y [ADR-0113](adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md).

**Salida.** Informe que permita elegir un perfil por sus costes y capacidades. Las conclusiones quedan acotadas a la pareja, plataforma, versión, formato y carga ensayados. Una ventaja en un microbenchmark o una ejecución de CI correcta por sí sola resulta insuficiente para certificar rendimiento.

## Cómo ejecutar el plan

### Recursos y orden

Aplicar [AGENTS.md §6](../AGENTS.md) desde la raíz. Una sola carga pesada, un trabajador y un perfil a la vez, incluidos los procesos hijos. En Linux con systemd usar [limit-load.sh](../scripts/limit-load.sh) con 75 % de un núcleo, prioridad nice 15, presión de memoria a 2 GiB, máximo 3 GiB y cero swap. Esperar seis segundos con CPU global al 70 % o menos. Sin systemd usar límites equivalentes o aplazar la carga.

Comprobar antes y durante cada ejecución con `free -h`, `uptime` y `systemctl --user show negu-load.scope -p MemoryCurrent -p CPUUsageNSec` mientras esté activo el grupo. Detener la carga propia si queda menos del 20 % de RAM disponible, menos de 4 GiB o la CPU global se mantiene por encima del 85 %. Esperar margen e investigar cualquier agotamiento de memoria antes de reintentar. Conservar las restricciones reales en el informe.

### Primera campaña de R

Verificar previamente los motores fijados y los requisitos del [laboratorio](../benchmarks/README.md#reproducir-la-línea-base), incluida la procedencia de Hermes. Reservar las cargas de validación de AF1. Ejecutar los comandos de uno en uno y revisar cada salida antes del siguiente. Estas series del ejecutor actual sirven para diagnóstico y para preparar R2.

```sh
git rev-parse HEAD
git status --short
scripts/limit-load.sh cargo build --locked --release -p negu-lab
scripts/limit-load.sh target/release/negu-lab measure --suite base --tier t0 negu-nano
scripts/limit-load.sh target/release/negu-lab measure --suite base mquickjs
scripts/limit-load.sh target/release/negu-lab measure --suite base --tier t0 negu
scripts/limit-load.sh target/release/negu-lab measure --suite base --tier t1 negu
scripts/limit-load.sh target/release/negu-lab measure --suite base quickjs-ng
scripts/limit-load.sh target/release/negu-lab measure --suite base boa
scripts/limit-load.sh target/release/negu-lab measure --suite base --tier t0 negu-full
scripts/limit-load.sh target/release/negu-lab measure --suite base --tier t1 negu-full
scripts/limit-load.sh target/release/negu-lab measure --suite base hermes
```

Registrar los directorios impresos y cotejar `stdout` entre los archivos `summary.json` de cada pareja por carga y formato. Exigir cero fallos, salidas estables, completas y válidas. Revisar cada entrada de `_omitted` y conservar su motivo. En R3 comenzar por una carga y repetir el desglose con los demás perfiles y controles. Las repeticiones internas de `phases` no equivalen a procesos independientes.

```sh
scripts/limit-load.sh target/release/negu-lab phases --profile nano --tier t0 --runs 10 --workload closures
scripts/limit-load.sh target/release/negu-lab phases --profile core --tier t1 --runs 10 --workload closures
scripts/limit-load.sh target/release/negu-lab phases --profile full --tier t1 --runs 10 --workload closures
```

### Primera campaña de AC

Comprobar el checkout de Test262. Crear un directorio nuevo por campaña y conservar las listas candidatas fuera de las listas protegidas. Revisar la diferencia de identificadores además del total. El modo `--check-passlist` permite repetir solo los casos protegidos entre barridos completos.

```sh
mkdir -p benchmarks/results
d=$(mktemp -d benchmarks/results/ac1-XXXXXXXX)
scripts/limit-load.sh cargo build --locked --release -p negu-test262
scripts/limit-load.sh target/release/negu-test262 run --profile nano \
  --compare-passlist conformance/nano_passlist.txt --write-passlist "$d/nano.txt" \
  --json "$d/nano.json" --failures-json "$d/nano-failures.json"
scripts/limit-load.sh target/release/negu-test262 run --profile core --expanded \
  --compare-passlist conformance/regression_passlist.txt --write-passlist "$d/core.txt" \
  --json "$d/core.json" --failures-json "$d/core-failures.json"
scripts/limit-load.sh cargo build --locked --release -p negu-test262 --features full --target-dir target/test262-full
scripts/limit-load.sh target/test262-full/release/negu-test262 run --profile full --expanded \
  --compare-passlist conformance/regression_passlist.txt --write-passlist "$d/full.txt" \
  --json "$d/full.json" --failures-json "$d/full-failures.json"
```

Para AC5 usar [la preparación del corpus](../tests/libraries/setup.py) y [el comparador](../tests/libraries/run_libraries.py) bajo los mismos límites. Para AB seguir [la receta de amortización](../benchmarks/README.md#coste-y-amortización-de-t2) y las verificaciones nativas de [Linux](../scripts/verify-performance.sh) y [Windows](../scripts/verify-performance.ps1) en sus destinos.

### Verificación y registro

Antes de cada commit, ejecutar en este orden y detenerse ante el primer fallo.

```sh
scripts/limit-load.sh cargo fmt --all --check
scripts/limit-load.sh cargo clippy --workspace --all-targets -- -D warnings
scripts/limit-load.sh cargo test --workspace
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown
scripts/limit-load.sh cargo build --workspace
```

Añadir las pruebas específicas de cada etapa, incluidas las de los espacios de trabajo aislados si cambian. Preservar `no_std` + `alloc`, las dependencias unidireccionales, el compilador separable, la ABI pública y el control del host sobre los trabajos. Cualquier fallo nuevo empieza por una prueba que lo reproduzca. Las decisiones técnicas, cambios de formato y dependencias requieren [ADR](adr/0000-plantilla.md) en commit propio sin marca de agua. Respetar las reglas de publicación de [AGENTS.md §11](../AGENTS.md).

Marcar cada casilla en este documento al verificarla, adjuntando la revisión y el enlace al informe. Para experimentos descartados registrar el motivo y la reversión. Para funciones terminadas exigir también la aceptación del ADR aplicable y actualizar README y AGENTS.md §2 cuando cambie lo visible. Conservar pendientes las tareas aplazadas y las metas sin evidencia.

| Campo del informe de etapa | Contenido mínimo |
|---|---|
| Identidad | Tarea, revisión base y candidata, ADR y estado |
| Pregunta | Hipótesis, métrica primaria, umbral, controles y condición para descartar |
| Reproducción | Plataforma, cuotas, binarios, comandos, semillas, datos y hashes |
| Resultado | Antes y después, intervalos, colas, memoria, tamaño y casos desfavorables |
| Corrección | Pruebas, diferenciales, Test262 por característica, pérdidas y cierres |
| Decisión | Conservar, revertir, repetir o aplazar, con motivo y siguiente tarea |
