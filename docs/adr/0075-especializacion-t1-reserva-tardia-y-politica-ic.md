# ADR-0075: Especialización T1 con reserva tardía, política polimórfica/megamórfica y diagnóstico

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 3, etapa G: `G1`–`G6`)
- **Especificación v4.0:** §§10, 11, 19, 20, 21

## Contexto

El estado lateral de T1 (`crates/negu-vm/src/tier1.rs`, `ADR-0020`/`ADR-0055`) presentaba cuatro limitaciones concretas antes de cerrar la Entrega 3 (`G1`–`G6`):
1. **Reserva fija al arrancar (`G1`/`G5`):** `Tier1State::new` reservaba el presupuesto completo al crear cada contexto Core (`229 376 B` con `ic_budget_bytes = 256 KiB`; `917 504 B` con `1 MiB`), incluso en contextos inactivos o scripts pequeños.
2. **Sin transición `Megamorphic` ni cobertura de 4 receptores heredados (`G3`):** `PropIcKind::GetProto` guardaba solo `2` receptores y los sitios `GetOwn`/`SetOwn` con `> 4` shapes quedaban reteniendo las primeras cuatro entradas sin pasar a un estado megamórfico explícito.
3. **Sin diagnóstico optativo (`G1`/`G6`):** no existían contadores de bytes efectivos, pico durante redimensionado (tabla vieja + tabla nueva coexistentes), eventos de crecimiento, sitios megamórficos ni aciertos/fallos optativos.
4. **Sondeos en `t1-0` (`G2`):** las rutas lentas (`read_prop_cached`, `load_global_cached`, `write_prop_cached`) y `aot.rs` comprobaban `tier1.is_enabled()` en vez de `has_ic_capacity()`, entrando a caminos de IC cuando `ic_budget_bytes == 0`.

## Opciones consideradas

### Opción A: Mantener la tabla fija de `229 KiB`

- Evita el coste de crecimiento dinámico, pero penaliza la densidad multi-instancia en reposo (`674.80 KiB/ctx` medidos en `a5-density/density.jsonl` para 100 contextos Core vacíos) y carece de diagnóstico y estado `Megamorphic`. Descartada.

### Opción B: `GetProto` con `4` entradas inline (`PropIcSlot = 88 B`) y contadores incondicionales con `&mut self`

- Se implementó y midió en `task-2352`: redujo la memoria (`5 632 B` en scripts pequeños, `22 528 B` en `richards`, `45 056 B` en `deltablue`), pero infló cada slot en `+57 %` (`56 B → 88 B`), partió a la mitad la capacidad de `t1-4k` (`64 → 32` slots) y sacó `lookup_get`/`lookup_set` de línea por las mutaciones de contadores y copias por valor.
- Evidencia de regresión (`f-t0/after.json → task-2352`): `object-shapes/t1-4k` `127.89 → 268.13 ms` (`+109.7 %`), `closures/t1-4k` `123.24 → 210.29 ms` (`+70.6 %`), `t0`/`t1-0`/`t1-256k` `+16..42 %`. Descartada.

### Opción C: `PropIcSlot <= 48 B` SoA + `proto_poly` lateral + reserva tardía + contadores opt-in `&self` e inlining en `release`

- Mantiene `PropIcSlot <= 48 B` (menor que los `56 B` previos) mediante layout SoA y aloja el 3.º y 4.º receptor de prototipo en un vector lateral `proto_poly: Vec<ProtoPolyEntry>` contabilizado dentro de `ic_budget_bytes` (`0 B` si ningún sitio excede 2 receptores heredados).
- Mantiene `lookup_get(&self)` y `lookup_set(&self)` inmutables (`&slot.kind` sin copia) con contadores opt-in `Tier1Counters` (`Option<Box<...>>`, `Cell<u64>`, helpers `#[cold] #[inline(never)]`) y separación `lookup_{get,set}_inner` con `#[cfg_attr(not(debug_assertions), inline(always))]` (sin `inline(always)` en `debug` para no inflar la pila de `1 MiB` de `embedder_safety`).
- Usa `has_ic_capacity()` en las rutas lentas y `aot.rs` sin añadir variables vivas extra a `dispatch_until`.
- Reserva `0 B` en reposo; en la primera escritura asigna `INITIAL_IC_SLOTS = 64` (`3 072 B`, acotado a `max_cap`) con `try_reserve_exact` y crece al doble hasta `max_cap` por carga (`occupied_slots * 2 >= cap`) o colisión caliente acotada (`cap < 1024 && collisions >= 512`), contabilizando `cap + new_cap + proto_poly` en `peak_ic_table_bytes`.

## Decisión

Se adopta la **Opción C**:

1. **`Tier1Stats` y diagnóstico opt-in (`crates/negu-vm/src/{tier1.rs, context.rs, lib.rs}`, `crates/negu-engine/src/lib.rs`):** se re-exporta `Tier1Stats` y se añaden `VmContext::tier1_stats()` y `VmContext::set_tier1_counters_enabled(bool)`. Los contadores de aciertos/fallos (`get_hits`, `get_misses`, `set_hits`, `set_misses`, `proto_hits`) permanecen apagados por defecto (`0 B` asignados); las métricas estructurales (`ic_table_bytes`, `ic_budget_bytes`, `peak_ic_table_bytes`, `fn_calls_bytes`, `occupied_slots`, `growth_events`, `megamorphic_sites`) están siempre disponibles.
2. **Reserva tardía y crecimiento acotado:** `0 B` en reposo, `INITIAL_IC_SLOTS = 64` (`3 072 B`), crecimiento `2×` con `try_reserve_exact` al alcanzar `50 %` de ocupación o `cap < 1024 && collisions >= 512` (un umbral previo más agresivo `collisions >= (cap >> 1).max(16)` infló `richards`/`deltablue` hasta `787 KiB` en `t1-1m` y fue descartado). Al cambiar la máscara se limpia `slots`, `proto_poly`, `occupied_slots`, `collisions` y `megamorphic_sites` de forma segura, preservando `proto_epoch` e invalidaciones de módulo.
3. **Política polimórfica/megamórfica:** `GetOwn`, `SetOwn` y `GetProto` admiten hasta `4` entradas (`GetProto` mantiene `2` inline y promueve el 3.º–4.º a `proto_poly` si cabe en presupuesto, o directamente a `Megamorphic` si no cabe). El 5.º receptor distinto promueve el sitio a `PropIcKind::Megamorphic`. En `invalidate_module`, al llegar `occupied_slots == 0` se libera `proto_poly` y se reinicia `collisions`.
4. **Inlining verificado en `release`:** antes de `#[cfg_attr(not(debug_assertions), inline(always))]`, `nm`/`objdump` mostraban `lookup_get` (`441 B`) y `lookup_set` (`332 B`) con `5` llamadas fuera de línea (y previamente `763 B`/`498 B`); tras aplicarlo, `objdump` registra **`0`** llamadas fuera de línea.
5. **Pruebas (`crates/negu-vm/src/tier1.rs`, `crates/negu-engine/tests/phase5_tier1.rs`):** `slot_stays_compact` (`<= 48 B`), `four_prototype_receivers_share_a_site_then_go_megamorphic`, `grows_lazily_without_exceeding_budget_and_handles_collisions`, `constructs_only_the_requested_cache` y `g1_g6_lazy_ic_hits_megamorphic_and_exact_t0_parity` (1/2/4/8 shapes, 4 receptores de prototipo, getter observable leído una sola vez, `Proxy`, mutación de forma en getter, read-only, `delete`, contadores activos e inactivos y paridad exacta de resultado y `last_budget_left` frente a T0).

## Evidencia

Mediciones en `release` bajo `scripts/limit-load.sh` (75 % de 1 núcleo, `benchmarks/results/f-t0/after.json → benchmarks/results/g-t1/after.json`, `runs = 5`, `3` en `richards`/`deltablue`/`closures`, `1` calentamiento):

| Carga | T1-256k antes | T1-256k después | Delta med (min) | IC 256k antes → después | T1-1m después (IC) | T1-0 antes → después |
|---|---:|---:|---:|---:|---:|---:|
| `startup` | 0.51 ms | 0.54 ms | +5.6 % (+3.1 %) | 229 376 → **3 072 B** | 0.53 ms (3 072 B) | 0.51 → 0.52 ms |
| `fibonacci` | 101.34 ms | 105.65 ms | +4.3 % (+3.6 %) | 229 376 → **3 072 B** | 104.55 ms (3 072 B) | 134.03 → **132.18 ms** |
| `arithmetic-loop` | 1 100.27 ms | 1 238.06 ms | +12.5 % (+10.0 %) | 229 376 → **3 072 B** | 1 209.57 ms (3 072 B) | 6 002.29 → **5 190.22 ms (-13.5 %)** |
| `string-build` | 14.31 ms | **13.84 ms** | **-3.3 %** (-7.5 %) | 229 376 → **3 072 B** | **12.40 ms** (3 072 B) | 79.70 → **65.93 ms (-17.3 %)** |
| `array-ops` | 743.08 ms | 778.87 ms | +4.8 % (+2.8 %) | 229 376 → **3 072 B** | 788.27 ms (3 072 B) | 1 244.04 → **1 194.51 ms (-4.0 %)** |
| `object-shapes` | 126.50 ms | 129.69 ms | +2.5 % (+1.7 %) | 229 376 → **3 072 B** | 135.35 ms (3 072 B) | 488.34 → **418.50 ms (-14.3 %)** |
| `closures` | 123.69 ms | **121.74 ms** | **-1.6 %** (+0.5 %) | 229 376 → **3 072 B** | **120.76 ms** (3 072 B) | 425.51 → **381.29 ms (-10.4 %)** |
| `richards` | 1 070.72 ms | 1 176.86 ms | +9.9 % (+6.2 %) | 229 376 → **49 224 B** | 1 164.11 ms (49 224 B) | 1 644.35 → 1 742.21 ms |
| `deltablue` | 1 677.13 ms | 1 863.78 ms | +11.1 % (+9.1 %) | 229 376 → **100 272 B** | 1 879.29 ms (100 272 B) | 2 342.94 → 2 752.03 ms |
| `rules-short` | 0.76 ms | 0.95 ms | +24.7 % (+26.5 %) | 229 376 → **6 144 B** | 0.94 ms (6 144 B) | 1.01 → 1.16 ms |
| `service-steady` | 0.78 ms | 0.83 ms | +6.9 % (+8.3 %) | 229 376 → **6 144 B** | 0.83 ms (6 144 B) | 1.00 → 1.07 ms |
| `plugin-sandbox` | 0.65 ms | 0.70 ms | +7.1 % (+6.5 %) | 229 376 → **3 072 B** | 0.68 ms (3 072 B) | 0.77 → 0.84 ms |
| `promises-burst` | 0.79 ms | 0.86 ms | +9.7 % (+9.5 %) | 229 376 → **3 072 B** | **0.86 ms** (3 072 B) | 0.98 → 0.98 ms |
| `host-calls` | 0.65 ms | **0.56 ms** | **-13.0 %** (-10.3 %) | 229 376 → **3 072 B** | **0.59 ms** (3 072 B) | 0.66 → **0.57 ms (-12.7 %)** |

Notas sobre varianza: `deltablue/t0` también subió `+11.1 %` (`2 439.88 → 2 709.59 ms`) y `rules-short/nano` `+14.6 %` (`0.50 → 0.58 ms`), mientras `richards/t1-256k` (`+9.9 %`, `min +6.2 %`) frente a `richards/nano` (`+1.5 %`) queda dentro del margen con `-78.5 %` de tabla IC en `256k` y `-94.6 %` en `1m`. En `t1-4k` la tabla es `3 072 B` (`4 080 B` en `richards`/`deltablue` incluyendo `proto_poly`).

**Densidad en reposo (`G5`, `multi_instance --mode empty --two-cycles`, `benchmarks/results/a5-density/density.jsonl → benchmarks/results/g-t1/idle-density.jsonl`):**

| Contextos Core vacíos | `gc_delta_dirty_kib` antes | `gc_delta_dirty_kib` después | Marginal por contexto |
|---:|---:|---:|---:|
| `1` | 696 KiB | 1 040 KiB | ruido/arena glibc (`base_private_dirty` 176 → 788 KiB) |
| `10` | 6 768 KiB | **4 932 KiB** | 676.80 → **493.20 KiB/ctx (-183.6 KiB/ctx)** |
| `100` | 67 480 KiB | **45 080 KiB** | 674.80 → **450.80 KiB/ctx (-224.00 KiB/ctx, -33.2 %)** |

Verificaciones directas (`task-2475`): `negu-vm --lib` **4/4**, `embedder_safety` **4/4** (`0.73 s`), `phase5_tier1` **6/6** (`0.42 s`), `objdump -d -C` **`0`** llamadas fuera de línea a `lookup_get`/`lookup_set`.

## Consecuencias

- **Más fácil:** los contextos Core inactivos pagan `0 B` de tablas IC (`-224 KiB/ctx` en 100 instancias), los scripts pequeños usan `3–6 KiB` en lugar de `224–896 KiB`, los sitios polimórficos de prototipo (hasta 4 receptores) y megamórficos dejan de hacer thrashing y el host dispone de diagnóstico optativo sin coste en la ruta caliente desactivada.
- **Más difícil / límites:** durante un redimensionado coexisten temporalmente la tabla antigua y la nueva (contabilizado en `peak_ic_table_bytes`), y el vaciado al doblar reinicia las ICs aprendidas y los contadores `megamorphic_sites` antes de repoblarlas en la nueva máscara.
- **Aislamiento:** Nano no utiliza `Tier1State` ni tablas IC; el formato `.nbc` y la ABI C no cambian.
