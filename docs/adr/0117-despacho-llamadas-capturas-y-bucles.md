# ADR-0117: Optimizar despacho, llamadas, capturas inmutables y bucles

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, etapa AJ del plan maestro AG–AQ
- **Especificación v4.0:** §§10, 11, 15, 19 y 21

## Contexto

La [atribución AG7](../../benchmarks/ag-linea-base.md) situó el coste de
bucle global (`e1_global_loop`: `133–149 ns/op`), llamadas y clausuras
(`e2_*`: `142–195 ns/op`) y presión en `dispatch_until` entre las mayores
oportunidades restantes tras AH y AI. El bucle `dispatch_until` comprobaba
`step_hooks` en cada instrucción, mantenía `self.acc` en memoria en lugar de
una variable local, incrementaba contadores de `Tier1State` incluso con
`counters == None`, ejecutaba `check_interrupt()` y `Vec::resize`/`truncate`
en cada `CALL`/`RET`, promovía parámetros/constantes inmutables a
`UpvalueCell`, y realizaba doble búsqueda (`get_object` + `get_object_mut`)
en `STORE_GLOBAL` y doble resolución de `ObjectKind::Function` en
`CALL_METHOD`.

## Opciones consideradas

### Opción A: Fusiones extensas en línea dentro de `dispatch_until` (iteración 2)

- Duplicar `RET`/`CALL` dentro de `LDA`, fusionar `LDI8/LDK + LT_JMP_FALSE` y
  encadenar hasta 6 instrucciones (`LOAD_GLOBAL + MUL + ADD + REM + ADD + STORE_GLOBAL`).
- Compromiso medido: infló `dispatch_until::<false>` a **`30 547 B`** (Core) y
  **`26 060 B`** (Nano) con marco de pila `0x228` (`552 B`), degradando
  `arithmetic-loop` (`0,907× → 0,953×` Core, `0,903× → 0,999×` Nano) y
  `richards` (`0,978× → 1,019×` Core, `0,943× → 1,008×` Nano).

### Opción B: `dispatch_until` compacto, `slow_neg` fuera de línea, `reg_top`, capturas inmutables seguras y `STORE_GLOBAL` único

- **AJ1 (`tier1.rs`, `lib.rs`, `debug.rs`, `deopt.rs`):**
  - Proteger `record_call`, `record_back_edge`, `register_module` y
    `register_or_reuse_module` con `self.counters.is_some()` (crecimiento
    perezoso `#[cold] fn record_call_slow` para preservar contadores cuando
    `set_counters_enabled(true)` se activa después de instalar módulos).
  - Parametrizar `dispatch_until<const HOOKS: bool>` (`run_until_depth` elige
    `<false>` sin hooks; `debug.rs` y `deopt.rs` usan `<true>`), promover
    `acc` a variable local (`sync_call!` / `sync_val!`), cachear
    `cur_constants` y `g_oh`, y extraer la ruta lenta no-`i32` de `op::NEG` a
    `#[cold] #[inline(never)] fn slow_neg` (desalojando por completo
    `vm_roots!` del bucle caliente).
  - Fusiones secuenciales cortas y reversibles bajo `!HOOKS && (budget & 0xFF) != 0`
    (cobrando `budget -= 1` por instrucción fusionada): `store_next!` (`STA`),
    `LDA + SUB_I8/ADD_I8` y `LOAD_GLOBAL + INC | (MUL_I8 -> ADD_I8 -> REM_I8)`.
  - Atajo en línea para `Array.length` (`<= i32::MAX`) en `op::GET_PROP`.
- **AJ2 (`lib.rs`, `async_mod.rs`, `debug.rs`, `deopt.rs`, `aot.rs`, `sequence.rs`, `stdlib1.rs`, `stdlib2.rs`):**
  - Cursor `reg_top` en `Runner` (`vm_roots!` y `roots!` de `stdlib1.rs`/`stdlib2.rs`
    trazan `&self.regs[..self.reg_top]`, con variante `all_regs` para
    `PausedSession`/`DeoptState`; `call_js_cmp2` en `sequence.rs` y
    `collection_call` en `stdlib2.rs` respetan `reg_top`), `RET` sin
    `Vec::truncate` y fast-path en línea de `CALL`/`CALL_METHOD` en el mismo
    módulo sin `check_interrupt()` por llamada JS→JS y con un único
    `get_object` en `CALL_METHOD`. Se añade `#[allow(clippy::large_enum_variant)]`
    en `RunOutcome` (`debug.rs`) para preservar la API bajo `clippy` con `full,nano`.
- **AJ3 (`hir.rs`, `codegen.rs`, `tests/ah_ak.rs`):**
  - `FnAnalysis::captured_by_value` sólo cuando `!has_eval && is_nested && !mutated && !non_unique`
    para: (1) parámetros simples sin `default`, sin rest y sin `uses_args`; y
    (2) `const` simples con inicializador fuera de bucles, no capturados por
    `FunctionDecl` izadas y no autorreferenciados durante `in_const_init` (TDZ).
    Reutiliza el descriptor `UpvalueDesc { is_local: true, index: r }` y el
    soporte ya existente de valores directos en `Heap::get_closure_upvalue`,
    sin alterar el formato `.nbc`.
- **AJ4 (`lib.rs`):**
  - `STORE_GLOBAL` en un único `get_object_mut(g_oh)` (ejecutando
    `write_barrier` tras soltar el préstamo bajo `gc-cohort-stats`).

### Opción C: Cambiar la ISA o añadir especialización de globales en compilador

- Afectaría al formato `.nbc`, verificador y backends AOT/T2; queda fuera del
  alcance de AJ.

## Decisión

Se adopta la **Opción B** (`aj4`) y se descarta la **Opción A** por regresión
de tamaño/presión de caché en `dispatch_until`.

## Evidencia

Mediciones en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`,
`scripts/limit-load.sh`) frente a los binarios congelados de AG. Datos en
`benchmarks/results/aj-verify/{summary,summary_aj2,summary_aj3,summary_aj4}.json`.

### Ablación de tamaño de `dispatch_until::<false>` (`nm --size-sort`, `objdump`)

| Revisión | Core `.text` (B) | Core `%rsp` | Nano `.text` (B) | Nota |
| --- | ---: | ---: | ---: | --- |
| AG (base) | 21 526 | `0x228` | 16 191 | sin `HOOKS` genérico |
| Iteración 2 (`aj2`) | 30 547 | `0x228` | 26 060 | fusiones pesadas (`LDA+RET/CALL`, cadenas `STORE_GLOBAL`) |
| `aj3` | 25 160 | `0x1a8` | 22 088 | quitó `vm_roots!` (`slow_neg`) pero omitió `ADD_I8`/`REM_I8` en `LOAD_GLOBAL` (Nano `arithmetic-loop` `1,098×/1,120×`) |
| **`aj4` (final)** | **25 178** | **`0x1a8`** | **22 098** | restaura `MUL_I8 -> ADD_I8 -> REM_I8` corto y compacta `CALL`/`CALL_METHOD` |

Nota: Core `dispatch_until::<true>` ocupa `22 818 B` y Nano `<true>` `20 415 B`
(Nano `%rsp` `<false>`: `0x148`).

### Aislamiento VM (`agnbc`) vs. candidato completo (`newnbc`) en Iteración 1 (`n = 20` pares, S1 Core)

- `fibonacci`: `0,818×` (`agnbc`) vs. `0,842×` (`newnbc`).
- `closures`: `0,918×` (`agnbc`) vs. `0,923×` (`newnbc`).
- `arithmetic-loop`: `0,915×` (`agnbc`) vs. `0,907×` (`newnbc`).
- `richards`: `0,994×` (`agnbc`) vs. `0,978×` (`newnbc`).
- `deltablue`: `0,944×` (`agnbc`) vs. `0,922×` (`newnbc`).

### Resultados finales `aj4` frente a AG (`negu-lab paired`, `n = 20` pares, S1 / S2, `.nbc` nuevo)

| Perfil | Carga | S1 pared (IC 99,5 %) | Veredicto S1 | S2 pared (IC 99,5 %) | Veredicto S2 | RSS S1 / S2 |
| --- | --- | --- | --- | --- | --- | ---: |
| Nano | `fibonacci` | `0,903×` `[0,552, 1,348]` | `inconclusive` | `0,565×` `[0,548, 0,926]` | `confirmed_simultaneous` | `0,966×` / `0,971×` |
| Nano | `arithmetic-loop` | `0,926×` `[0,911, 0,975]` | `confirmed_simultaneous` | `0,969×` `[0,927, 1,008]` | `inconclusive` | `0,971×` / `0,945×` |
| Nano | `closures` | `0,884×` `[0,579, 0,922]` | `confirmed_simultaneous` | `0,902×` `[0,612, 1,346]` | `inconclusive` | `1,040×` / `1,011×` |
| Nano | `richards` | `0,991×` `[0,967, 1,018]` | `inconclusive` | `0,977×` `[0,952, 1,003]` | `inconclusive` | `1,013×` / `1,006×` |
| Nano | `deltablue` | `0,931×` `[0,921, 0,944]` | `confirmed_simultaneous` | `0,929×` `[0,913, 0,959]` | `confirmed_simultaneous` | `0,779×` / `0,809×` |
| Core | `fibonacci` | `0,873×` `[0,579, 0,893]` | `confirmed_simultaneous` | `0,865×` `[0,566, 0,888]` | `confirmed_simultaneous` | `1,063×` / `1,073×` |
| Core | `arithmetic-loop` | `0,952×` `[0,916, 0,963]` | `inconclusive` | `0,952×` `[0,919, 0,963]` | `inconclusive` | `1,067×` / `1,052×` |
| Core | `closures` | `0,886×` `[0,847, 0,900]` | `confirmed_simultaneous` | `0,882×` `[0,832, 1,034]` | `confirmed_improvement` | `1,053×` / `1,052×` |
| Core | `richards` | `0,961×` `[0,939, 0,992]` | `inconclusive` | `0,976×` `[0,954, 0,996]` | `inconclusive` | `1,045×` / `1,040×` |
| Core | `deltablue` | `0,909×` `[0,897, 0,923]` | `confirmed_simultaneous` | `0,914×` `[0,897, 0,935]` | `confirmed_simultaneous` | `0,874×` / `0,870×` |
| Full | `fibonacci` | `0,921×` `[0,751, 1,345]` | `inconclusive` | `0,886×` `[0,585, 0,917]` | `confirmed_simultaneous` | `0,990×` / `1,010×` |
| Full | `arithmetic-loop` | `0,929×` `[0,908, 0,996]` | `confirmed_simultaneous` | `0,926×` `[0,913, 0,959]` | `confirmed_simultaneous` | `1,010×` / `1,011×` |
| Full | `closures` | `0,928×` `[0,635, 0,970]` | `confirmed_simultaneous` | `0,935×` `[0,910, 1,297]` | `confirmed_improvement` | `0,995×` / `1,008×` |
| Full | `richards` | `0,958×` `[0,914, 0,965]` | `inconclusive` | `0,949×` `[0,892, 0,971]` | `confirmed_simultaneous` | `0,971×` / `0,979×` |
| Full | `deltablue` | `0,892×` `[0,876, 0,913]` | `confirmed_simultaneous` | `0,893×` `[0,871, 0,922]` | `confirmed_simultaneous` | `0,854×` / `0,846×` |

Cero regresiones de pared en las 30 comparaciones (`ru_maxrss` de `negu` CLI
Core `1,040–1,073×` refleja el desplazamiento de *read-ahead* de fichero
introducido por `lto = "thin"`, documentado en `ADR-0115`; en `deltablue` el
RSS baja `0,846–0,874×` en Core/Full y `0,779–0,809×` en Nano).

### Presupuesto `0` y contadores (`profile_install_and_dispatch` y `vm_work_profile`)

- `profile_install_and_dispatch` (release, `tier=T1 budget=0`): `startup`,
  `rules-short`, `app-bundle`, `richards` (`get_misses=20 187 130`,
  `set_misses=5 068 730`) y `deltablue` (`get_misses=31 562 266`,
  `set_misses=2 234 099`) mantienen `ic_table_bytes: 0` y
  `peak_ic_table_bytes: 0`.
- `vm_work_profile --tier t1 --workload arithmetic-loop`: `loop_hits: 10 000 000`,
  `instructions_executed: 160 000 022`, `top_opcodes: {"LOAD_GLOBAL": 312500}`.

### Estado honesto frente a las metas aspiracionales de AJ

Se consiguen mejoras reproducibles en las 5 cargas y en los 3 perfiles (`−1 %`
a `−44 %`, cero regresiones de pared), pero **no** se alcanzan todavía todas
las cotas aspiracionales fijadas antes de medir dentro del intérprete Rust
seguro sin cambio de ISA:
- `fibonacci <= 0,75×`: **parcial** (Nano S2 `0,565×`; S1/Core/Full `0,865–0,921×`,
  con fuerte bimodalidad por `fib` global y ráfagas de `~70 ms`).
- `closures <= 0,75×`: **parcial** (`0,882–0,935×`; `MAKE_CELL` de `step` ya
  eliminado en `fn #1`).
- `arithmetic-loop <= 0,80×`: **parcial** (`0,926–0,969×`; techo estructural
  de 5 accesos globales y 16 opcodes por iteración bajo el bucle `match`).
- `richards` o `deltablue <= 0,85×`: **parcial** (`deltablue` `0,892–0,931×`;
  la ganancia principal de propiedades e IC corresponde a AK1/AK2).

## Consecuencias

- `dispatch_until` queda sin construcciones `vm_roots!` y con `−5 369 B`
  (Core) / `−3 962 B` (Nano) respecto a la iteración 2.
- `aj3_readonly_captures_preserve_hoisting_mutation_loops_arguments_eval_and_tdz`,
  `aj_sort_comparator_nested_calls_respect_reg_top`
  y `global_and_property_pairs_charge_every_step_with_and_without_hooks`
  protegen la semántica de capturas, TDZ, hoisting, comparadores de `sort`
  anidados (`fast-sort 3.4.1`), `-0` y presupuesto exacto.
- Se conservan ABI C `1.2.0`, formato `.nbc` v1.2, cero dependencias externas,
  `unsafe_code = "deny"` y núcleo `no_std`.
