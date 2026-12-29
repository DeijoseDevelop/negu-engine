# ADR-0103: IC de transición en slots de desbordamiento y paridad de `VmContext`

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, AA
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

Tras el Paquete V ([ADR-0098](0098-cache-global-por-modulo-y-sondeo-ic.md)) y
el Paquete X ([ADR-0102](0102-optimizacion-arrays-ordenacion-y-cadenas.md)),
persistían dos oportunidades claras en T1 y en la paridad Core/Full:

1. `deltablue` mantenía `132 778` `set_misses` en `vm_work_profile` porque
   `write_prop_inner` e `inline_store` solo grababan y aplicaban transiciones
   IC cuando `slot < INLINE_SLOTS` (`4`), enviando a la ruta lenta toda
   escritura que transicionara a slots de desbordamiento (`overflow`).
2. En `VmContext` ([context.rs](../../crates/negu-vm/src/context.rs)), los
   campos `#[cfg(feature = "debug")]` (`source_maps`, `debug_locals`) estaban
   colocados al inicio de la estructura, desplazando los offsets de todos los
   campos calientes (`heap`, `atoms`, `intrinsics`, `roots`, `modules`, `tier1`)
   entre Core y Full y provocando la regresión `object-shapes 1,048×` en
   `r2-core-vs-full-bc`.

## Opciones consideradas

### Opción A: ampliar `INLINE_SLOTS` de 4 a 8

- Duplica el tamaño en memoria de todos los objetos ordinarios del heap (incluidos
  los de Nano y objetos pequeños con 1–3 propiedades).

### Opción B: transición IC sobre `overflow` fuera de línea + `debug_state` al final de `VmContext`

- Añade `Heap::set_slot_transition(handle, to_shape, slot, value, roots)` en
  `crates/negu-gc/src/heap.rs`, que cobra los bytes de crecimiento de `overflow`
  **antes** de mutar `obj.shape` (reversión atómica si falla `try_reserve`),
  registra `AllocCategory::Overflow` y llama a `write_barrier`.
- En `crates/negu-vm/src/lib.rs`, `write_prop_inner` registra
  `SetIcHit::Transition` también para `slot >= INLINE_SLOTS` cuando
  `!after_shape.is_dictionary`; `inline_store` mantiene `slot < INLINE_SLOTS`
  en línea y delega `slot >= INLINE_SLOTS` en
  `#[cold] #[inline(never)] fn inline_store_overflow_transition`.
- En `crates/negu-vm/src/context.rs`, agrupa `source_maps`, `debug_locals` y
  `debug_hook` en `Option<Box<DebugContextState>>` al **final** de `VmContext`
  (tras `base_proto_epoch`), igualando los offsets calientes entre Core y Full
  y evitando asignar dos `BTreeMap` cuando la depuración está inactiva.

## Decisión

Adoptar la Opción B, protegida por
`phase5_tier1::overflow_slot_transition_ic_and_invalidation` (cobertura de
`p0..p11`, `Object.keys`, `Object.preventExtensions`, invalidación por setter
en prototipo vía `proto_epoch` y OOM durante crecimiento de `overflow`).

## Evidencia

### Fallos IC de escritura (`vm_work_profile`, Core T1, `benchmarks/results/stage3-aa/`)

| Carga | `set_misses` antes (`stage2-v`) | `set_misses` después (`after-aa`) | Reducción |
|---|---:|---:|---:|
| `deltablue` | `132 778` | **`22 080`** | **`-83,4 %`** (`-95,5 %` vs. R1 `492 130`) |
| `richards` | `2 638` | **`466`** | **`-82,3 %`** (`-99,96 %` vs. R1 `~1,22 M`) |

### Medición emparejada (`bytecode`, `15` pares / `50` `startup`, semilla `0x4e45475541410001`, `0` inválidos, `0` regresiones)

- **Core T1 `after-x → after-aa`** (`20261229T190024Z_paired_aa-core-vs-x-bc`):
  `10/10` inconcluyentes (`0,976×–1,011×`), `0` regresiones.
- **Full T1 `after-x → after-aa`** (`20261229T190148Z_paired_aa-full-vs-x-bc`):
  `9/10` `< 1,0` (`fibonacci 0,950×`, `arithmetic-loop 0,955×`, `string-build 0,967×`,
  `object-shapes 0,976×`, `closures 0,982×`, `deltablue 0,988×`), `0` regresiones.
- **Paridad Full vs. Core en `after-aa`** (`20261229T190312Z_paired_aa-core-vs-full-bc`):
  `8/10` `< 1,0` (`fibonacci 0,946×`, `arithmetic-loop 0,929×`,
  `object-shapes 0,957×`, `closures 0,951×`, `richards 0,971×`, `deltablue 0,958×`),
  `0` regresiones (revertida la regresión `object-shapes 1,048×` de `r2-core-vs-full-bc`).

### Verificación

- `clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
- `phase5_tier1` (7/7), `deopt_contract` (5/5), `full_tools_j` (4/4),
  `debug` (4/4) y `cargo check -p negu-engine --features aot-hooks` en verde.

## Consecuencias

- Elimina `~83 %` de los `set_misses` residuales en `deltablue` y `richards`
  sin aumentar el tamaño de `HeapObject` ni `PropIcSlot`.
- Mantiene intacta la atomicidad ante OOM y la invalidación por `proto_epoch`
  en transiciones sobre `overflow`.
- Alinea los offsets de `VmContext` entre Core y Full y evita reservas de
  mapas de depuración en contextos Full inactivos.

