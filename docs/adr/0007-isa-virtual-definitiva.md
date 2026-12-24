# ADR-0007: ISA virtual definitiva (máquina de acumulador)

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 1 (puerta de salida)
- **Especificación v4.0:** secciones 10, 11, 13, 16, 21, 23, 24

## Contexto

La puerta de salida de la Fase 1 exige prototipar tres modelos de VM
(**pila**, **registros** y **acumulador**) compartiendo exactamente la
misma semántica, runtime (`Compact64`, `ADR-0005`) y estrategia de
referencias (`handle_raw`, `ADR-0006`), y elegir la ISA virtual definitiva
basada en datos medidos.

Las tres VMs se implementaron en `crates/negu-vm/src/proto/` con flujos
compactos de bytes reales (independientes de `#[repr(Rust)]`), pool de
constantes deduplicado, inmediato `i8`, presupuesto contabilizado de forma
equitativa en saltos hacia atrás y llamadas, cero `unsafe` y cero
dependencias externas. Todas ejecutan el mismo IR común (`ir.rs`) y pasan
equivalencia diferencial bit-a-bit contra los oráculos de Fase 0.

## Opciones consideradas

### Opción A: VM de acumulador estilo V8 Ignition (adoptada)

- Registro `acc` implícito combinado con registros locales/temporales.
- Gana en llamadas (`fibonacci`, `closures`), `array-ops`, tamaño de
  bucle máquina generado por LLVM (`6851 B`), presión de registros (`206`
  referencias a `%rsp`) y tamaño máximo de call frame (`3–7` slots).
- Bytecode `-10.1%` más compacto que `register` (`8404 B` vs. `9350 B`) y
  `-12.0%` menos despachos que `stack`.
- Compromiso: `+18.3%` en `arithmetic-loop` y `+14.6%` en `object-shapes`
  frente a `register`, mitigables en T1 mediante superinstrucciones
  fusionadas sin inflar T0.

### Opción B: VM de registros de 3 direcciones

- Menor número de despachos (`171.1M`, `1.00×`) y mejor velocidad en bucles
  puros de aritmética (`392.8 ms`) y lectura de slots (`25.8 ms`).
- Descartada como ISA base: bytecode más ancho (`9350 B`, `1.00×`), bucle
  LLVM `+36.6%` mayor (`9358 B`), `+47.6%` más presión de `%rsp` (`304`),
  frames más anchos (`6–10` slots), más lenta en cargas de llamadas
  (`fibonacci`: `+22.9%`, `closures`: `+24.6%` frente a `accumulator`) y
  mayor complejidad en el futuro compilador de Fase 3 (asignación de
  registros y `dst` explícito en cada operación).

### Opción C: VM de pila pura

- Bytecode más denso (`7345 B`, `0.79×` vs. `register`) y compilación más
  directa.
- Descartada como ISA base: `1.51×` despachos frente a `register`, más lenta
  que `accumulator` en `arithmetic-loop` (`+17.3%`), `fibonacci` (`+11.7%`),
  `closures` (`+12.0%`), `object-shapes` (`+15.2%`) y `array-ops` (`+5.7%`),
  y mayor presión de registros/frame que `accumulator` (`237` `%rsp`, `4–9`
  slots).

## Decisión

1. Adoptar la **VM de acumulador (Opción A)** como ISA virtual definitiva
   de `negu-vm` (T0), consolidándola como única implementación en el árbol
   activo y retirando los prototipos `stack` y `register` en el commit de
   consolidación (permanecen reproducibles en este commit).
2. Mantener la codificación en flujo de bytes compacto (opcodes de 1 byte,
   inmediatos `i8`, índices de local `u8`, constantes/funciones `u16`,
   saltos `u32` — el contenedor binario `.nbc` verificable sigue abierto
   para Fase 3).
3. Anotar dos lecciones de ingeniería para Fase 2 y T1:
   - Usar `&mut dyn FnMut(...)` en helpers de sort con callback para evitar
     clonación por monomorfización de `driftsort`/`quicksort` (detectada con
     `nm -C -S`, riesgo §24 de la especificación).
   - Evaluar en T1 superinstrucciones fusionadas sobre el acumulador para
     cerrar la brecha en bucles aritméticos puros y acceso a propiedades.

## Evidencia

Corrida reproducible en `benchmarks/results/fase1_isa_20261224/`
(`in_process.md`, `in_process_n20.md`, `rss.txt`, `llvm_asm.txt`),
ejecutada con `rustc 1.97.1 --release` sobre Ryzen 7 7730U, Linux
`7.0.0-56-generic`, `x86_64`, `COUNT = false` para tiempos y `COUNT = true`
aparte para despachos:

**Ejecución in-process (`n = 20` para las 4 cargas clave; `n = 10` para `array-ops` y `expr-bundle`, 1 warmup):**

| Carga | `stack` | `register` | `accumulator` | Despachos (`stk / reg / acc`) | Max frame (`stk / reg / acc`) |
|---|---:|---:|---:|---|---:|
| `arithmetic-loop` (10M) | 544.93 ms (`±21.8`) | **392.77 ms** (`±28.5`) | 464.48 ms (`±18.4`) | 190M / 130M / 170M | 5 / 6 / **3** |
| `fibonacci` (`fib(28)`) | 49.64 ms (`±0.16`) | 54.61 ms (`±0.44`) | **44.46 ms** (`±0.99`) | 10.3M / 7.7M / 9.8M | 4 / 6 / **3** |
| `closures` (1000×500) | 49.26 ms (`±0.62`) | 54.84 ms (`±6.84`) | **44.00 ms** (`±0.84`) | 12.5M / 8.5M / 12.0M | 8 / 9 / **7** |
| `object-shapes` (200k) | 34.09 ms (`±0.69`) | **25.83 ms** (`±0.55`) | 29.60 ms (`±0.62`) | 10.0M / 6.2M / 9.2M | 9 / 10 / **6** |
| `array-ops` (500k + sort) | 295.08 ms (`±4.57`) | 285.03 ms (`±1.29`) | **279.27 ms** (`±2.39`) | 35.4M / 18.7M / 26.3M | 6 / 8 / **5** |
| `expr-bundle` (80 fns) | 0.010 ms (`±0.000`) | **0.008 ms** (`±0.002`) | 0.011 ms (`±0.001`) | 3000 / 1958 / 2920 | 6 / 7 / **5** |

**Totales acumulados (6 cargas):**

| VM | Bytecode total | Ratio vs `register` | Despachos totales | Ratio vs `register` |
|---|---:|---:|---:|---:|
| `stack` | **7345 B** | 0.79× | 258 230 371 | 1.51× |
| `register` | 9350 B | 1.00× | **171 143 295** | 1.00× |
| `accumulator` | 8404 B | 0.90× | 227 309 124 | 1.33× |

**Inspección de ensamblador LLVM (`nm -C -S` + `objdump -d`, `COUNT = false`):**

| Símbolo | Bytes | Instrucciones x86-64 | Jump tables (`jmp *`) | Referencias a `%rsp` |
|---|---:|---:|---:|---:|
| `exec_accumulator_loop` | **6851 B** | **1579** | 1 | **206** |
| `exec_stack_loop` | 6868 B | 1597 | 1 | 237 |
| `exec_register_loop` | 9358 B | 2113 | 1 | 304 |

**Pico RSS real vía `rss-run` (`parent_maxrss_kib = 1528–1536 KiB`):**

- `arithmetic-loop`: `2464 KiB` (`acc`) vs. `2604 KiB` (`stk`) vs. `2684 KiB` (`reg`).
- `closures`: `2396 KiB` (`acc`) vs. `2604 KiB` (`stk`) vs. `2612 KiB` (`reg`).
- `fibonacci`: `2456 KiB` (`stk`) vs. `2584 KiB` (`acc`) vs. `2620 KiB` (`reg`).
- `object-shapes`: `9376 KiB` (`stk`) vs. `9480 KiB` (`acc`) vs. `9620 KiB` (`reg`).
- `array-ops`: `10104 KiB` (`reg`) vs. `10204 KiB` (`acc`) vs. `10260 KiB` (`stk`).
- `expr-bundle`: `2644 KiB` (`reg`) vs. `2692 KiB` (`stk`) vs. `2708 KiB` (`acc`).

Nota de protocolo (`AGENTS.md` §1 y §9): estas cifras **no** se comparan
directamente con `quickjs-ng`, `mquickjs` o `hermes` (`20261224T211730Z_sandbox`)
como prueba de superioridad porque el prototipo de Fase 1 carece aún de
parser ECMAScript, shapes, strings, builtins y GC.

## Consecuencias

- Más fácil: diseñar el compilador de Fase 3 y el verificador `.nbc` con
  frames compactos y sin asignador de registros complejo; mantener el bucle
  de despacho de T0 pequeño y con baja presión de registros en LLVM; añadir
  especializaciones T1 sobre `acc` más adelante.
- Más difícil: igualar el conteo mínimo de despachos de una VM de registros
  pura en bucles aritméticos cerrados sin recurrir a superinstrucciones en T1.
- Impacto en perfiles: la misma ISA de acumulador sirve a Nano, Core y Full.
