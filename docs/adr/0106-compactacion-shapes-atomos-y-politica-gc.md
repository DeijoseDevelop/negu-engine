# ADR-0106: Compactación de `Shape` / `AtomTable` con `flags` O(1) y evaluación de política GC

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, Y
- **Especificación v4.0:** §§15, 21–22 y entrada a AD

## Contexto

La línea base `Y1` (`benchmarks/results/stage3-y/before/multi_instance.jsonl`)
mostró que cada contexto Core vacío consumía **`464,60 KiB/ctx`** de
`Private_Dirty` incremental (`49 456 KiB` RSS en `100` contextos) pese a que
el heap lógico asignado era solo `70 426 B` (`68,8 KiB`). Cerca de
`400 KiB/ctx` provenían de metadatos de Rust y nodos `BTreeMap` por entrada:

- `Shape` incluía `transitions: BTreeMap<...>`, `free_slots: Vec<u32>` y
  `dict_index: Option<BTreeMap<...>>` incluso en formas con `0` o `1`
  transición y sin modo diccionario.
- `AtomTable` mantenía `by_hash: BTreeMap<u64, Vec<AtomId>>` y
  `atom_symbol: Vec<Option<SymbolId>>`.

Además, `Y2` debía comparar la política de GC vigente frente a la adaptativa
opt-in, y `Y3` debía validar estabilidad tras `1 000 000` suspensiones `await`
bajo presupuesto y límite de `64 MiB`.

## Opciones consideradas

### Opción A (descartada): sustituir `atom_symbol` por `atom_to_symbol: BTreeMap`

- Al probar el primer prototipo de `Y2`, `multi_instance` bajó de `464,60` a
  `255,72 KiB/ctx`, pero `y-core-vs-z-bc` (`20261229T201753Z_paired_y-core-vs-z-bc`)
  sufrió regresiones severas en Core y Full (`richards 1,546×`, `deltablue
  1,392×`, `object-shapes 1,150×`).
- La inspección `objdump` de `Runner::dispatch_until` reveló que cada vía
  rápida `GET_PROP`/`SET_PROP` invocaba `is_private_atom → is_symbol_atom`,
  convirtiendo una lectura en un salto fuera de línea a `BTreeMap::get` en
  Core/Full (donde existen los 12 símbolos conocidos).

### Opción B (adoptada): `ShapeTransitions` + `DictState` + `AtomTable` abierto con `flags: Vec<u8>`

- En [shape.rs](../../crates/negu-runtime/src/shape.rs) (y `heap.rs`):
  - `ShapeTransitions { Empty, One((AtomId, PropertyAttrs), ShapeId), Many(Box<BTreeMap<...>>) }`
    evita reservar `BTreeMap` en formas con `0` o `1` transición.
  - `dict: Option<Box<DictState>>` agrupa `free_slots` e `index` únicamente en
    formas diccionario (`Shape::push_free_slot`).
  - `ShapeTable::transition_add` reserva capacidad exacta
    (`Vec::with_capacity(base.properties.len() + 1)`).
- En [atom.rs](../../crates/negu-runtime/src/atom.rs):
  - Tabla abierta plana de potencia de 2 (`slots: Vec<u32>`, `hashes: Vec<u64>`,
    factor de carga `< 0,7`, mínimo `32` slots) en sustitución de
    `BTreeMap<u64, Vec<AtomId>>`. Los átomos de símbolo guardan hash `0` y nunca
    se insertan en `slots`.
  - Byte `flags: Vec<u8>` por átomo (`ATOM_FLAG_SYMBOL`, `ATOM_FLAG_PRIVATE`)
    calculado al internar, y mapas fríos en `Option<Box<AtomSymbolMaps>>`.
    Tanto `is_symbol_atom` como `is_private_atom` quedan en una lectura de 1
    byte y máscara de bits (`O(1)` sin `BTreeMap` ni indirección a `entries`).

## Decisión

Adoptar la Opción B y **conservar la política de GC predeterminada** tras la
comparación `default` vs. `adaptive 256 300`, manteniendo `set_adaptive_policy`
como ajuste opt-in documentado para `AD`.

## Evidencia

### Densidad multi-instancia Core (`benchmarks/results/stage3-y/{before,after}/multi_instance.jsonl`)

| Modo (`N = 100`) | `Private_Dirty/ctx` antes | Después | Δ | RSS antes → después | Tiempo arranque antes → después |
|---|---:|---:|---:|---:|---:|
| `empty` | `464,60 KiB` | **`256,20 KiB`** | **`-44,9 %`** | `49 456 → 29 048 KiB` (`-20,4 MiB`) | `84,78 → 55,05 ms` (`-35,1 %`) |
| `shared` (`startup.js`) | `467,64 KiB` | **`263,12 KiB`** | **`-43,7 %`** | `51 208 → 30 704 KiB` (`-20,5 MiB`) | `84,13 → 54,22 ms` (`-35,6 %`) |

El heap lógico asignado por contexto permanece idéntico (`70 426 B` Core,
`27 339 B` Nano).

### Política GC (`benchmarks/results/stage3-y/gc-policy.txt`, Core `--with-ac6`)

| Caso | `default` ciclos · p95 (ns) · pico (B) · total (µs) | `adaptive 256 300` ciclos · p95 (ns) · pico (B) · total (µs) |
|---|---|---|
| `object-shapes` | `5 · 2 424 968 · 17 670 868 · 79 127` | `4 · 2 350 538 · 17 670 868 · 78 751` |
| `array-ops` | `1 · 41 868 · 2 071 285 · 247 155` | `1 · 60 494 · 2 071 285 · 245 098` |
| `deltablue` | `26 · 312 465 · 1 048 721 · 996 870` | `26 · 283 911 · 1 048 721 · 939 876` |
| `gc-transient` | `5 · 243 756 · 1 048 567 · 15 652` | `5 · 258 403 · 1 048 567 · 15 525` |
| `gc-retained` | `8 · 373 749 · 2 092 175 · 20 767` | `7 · 474 037 · 2 372 006 · 20 146` |
| `json-roundtrip` | `0 · NA · 121 725 · 428` | `0 · NA · 121 725 · 420` |
| `plugin-sandbox` | `0 · NA · 79 757 · 184` | `0 · NA · 79 757 · 178` |

`adaptive 256 300` reduce p95 en `object-shapes` y `deltablue`, pero eleva p95
(`374 → 474 µs`) y pico (`2,09 → 2,37 MiB`) en `gc-retained` y p95 en
`gc-transient` y `array-ops`; por ello se conserva la política predeterminada.

### `1 000 000` suspensiones `await` (`benchmarks/results/stage3-y/await_1m.txt`, `release`, límite `64 MiB`)

- 4 ventanas de `250 000` suspensiones completadas en `0,93 s`:
  `allocated = 71 031 B`, `peak = 1 048 559 B`, `live_objs = 497`,
  `live_strs = 325` y `167` colecciones exactas por ventana (`167 → 334 → 501 → 668`).
  Cero fugas y cero trabajos residuales.

### Emparejados `after-z → stage3a-final` (`15/50` pares, semilla `0x4e45475559300001`, `0` regresiones, `0` inválidos)

- **Nano T0** (`20261229T202638Z_paired_y-nano-vs-z-bc`): **`8/10 < 1,0`**,
  `startup 0,869×` (`confirmed_simultaneous`), `fibonacci 0,952×`,
  `deltablue 0,958×`, `string-build 0,960×`, `closures 0,965×`, RSS `-0,13 MiB`.
- **Core T1** (`20261229T202824Z_paired_y-core-vs-z-bc`): **`10/10 < 1,0`**,
  `app-bundle 0,886×` (`confirmed_simultaneous`), `richards 0,945×`
  (`confirmed_simultaneous`, recuperado desde `901,15 ms` a `558,72 ms`),
  `startup 0,901×`, `arithmetic-loop 0,957×`, `deltablue 0,959×`,
  `closures 0,977×`, `object-shapes 0,980×`, RSS `-0,13` a `-0,34 MiB` en las 10 cargas.

### Verificación

- `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
- `negu-runtime` (`20/20`, incl. `rehashes_open_table_and_isolates_symbols` y
  `flags_classify_private_and_symbol_atoms`), `wasm32-unknown-unknown`,
  `audit_au2` (`4/4`), `gc_rooting_zeal` (`12/12`), `fixed_handles` (`5/5`),
  `profiles` (`8/8`) y `semantics_regression` en verde.

## Consecuencias

- Se supera holgadamente la hipótesis de `Y` (`-44,9 %` frente al objetivo de
  `-20 %` de memoria privada incremental en contextos inactivos) y se acelera
  en `~35 %` el arranque de `100` contextos Core.
- `is_symbol_atom`/`is_private_atom` son ahora más rápidos que antes de Y2,
  mejorando `10/10` cargas Core T1 y `8/10` Nano T0 sin dependencias ni `unsafe`.
- Los datos residuales de `gc-retained` (`p95 374 µs`, `2,09 MiB`) y
  `deltablue` (`26` ciclos, `p95 312 µs`) quedan archivados como entrada para
  la evaluación `AD` sobre recolección generacional.
