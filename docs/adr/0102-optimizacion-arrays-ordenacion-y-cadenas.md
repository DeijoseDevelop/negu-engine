# ADR-0102: Optimización de arrays, ordenación estable y cadenas

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, X
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

Tras el cierre de la Etapa 2 ([etapa2-nucleo-v-s-t-u.md](../../benchmarks/etapa2-nucleo-v-s-t-u.md)),
`array-ops` (`500 000` inserciones `push`, `500 000` lecturas `a[j]` y
`a.sort(cmp)`) seguía detrás de MicroQuickJS (`1,192×`) y QuickJS-ng
(`1,469×`), y `string-build` (`100 000` concatenaciones `s += "ab"`) seguía
pasando por coerción `ToPrimitive` en `slow_add`. Además:

- `op::GET_ELEM` y `op::SET_ELEM` restringían la ruta densa de
  `ArrayStorage` a `tier1_on`, bloqueándola en Nano T0 pese a no usar ningún
  estado de T1.
- `sort_sequence` ejecutaba `i.to_string()` y búsqueda de átomos por cada uno
  de los `500 000` elementos, empujaba enteros `UnboxedI32` a `ctx.roots`,
  usaba merge sort de ancho fijo en lugar de rachas naturales e invocaba el
  comparador mediante `invoke_callback` + `coerce_number`.
- Las pruebas de guarda revelaron dos fallos semánticos previos: `sequence_put`
  mutaba arrays congelados sin comprobar `is_extensible()`/`array_base_shape`,
  y `proxy_has` omitía índices canónicos en `ArrayStorage` (`0 in new Proxy([3,1,2], {})`
  devolvía `false`, dejando `p.sort(...)` sin ordenar).

## Opciones consideradas

### Opción A: optimizar únicamente `sort_sequence` manteniendo el `tier1_on` y `slow_add` intactos

- Deja a Nano T0 sin acceso rápido a `ArrayStorage` en `closures`,
  `object-shapes`, `array-ops`, `richards` y `deltablue`.
- Mantiene la ruta larga de `slow_add` para pares `string + string`.

### Opción B: acceso denso en Nano + `TimSort` con lectura/escritura densa y `call_js_cmp2` + atajo `string+string`

- Retira la guarda `tier1_on &&` de `op::GET_ELEM` y `op::SET_ELEM` en
  `crates/negu-vm/src/lib.rs` (siguen verificando `array_base_shape` y
  `ObjectKind::Array`).
- Añade en `slow_add` un atajo directo `(lhs.as_string(), rhs.as_string())`
  hacia `Heap::concat_strings` tras el atajo numérico.
- En `crates/negu-gc/src/heap.rs`, añade `Heap::replace_array_from_sorted`
  (solo si `shape == base_shape && is_extensible() && !is_proto() && arr.len() == total_len`),
  actualizando `**arr` in-place preservando `UnboxedI32`/`Compact64`/`Sparse`
  y la contabilidad exacta de `allocated_bytes`.
- En `crates/negu-vm/src/sequence.rs`, añade `RootScope` local, lectura densa
  sin `i.to_string()` ni enraizamiento de `UnboxedI32`, `TimSort` estable con
  rachas naturales ascendentes/estrictamente descendentes (`MIN_RUN = 16`),
  `call_js_cmp2` para comparadores bytecode ordinarios (desactivado si
  `aot_dispatcher` está activo) y corrección de `sequence_put` para arrays
  congelados o con descriptores propios.
- En `crates/negu-vm/src/stdlib2.rs`, añade comprobación de índices canónicos
  en `ArrayStorage` dentro de `proxy_has` reutilizando
  `crate::parse_canonical_index`.

## Decisión

Adoptar la Opción B y cubrir los bordes con
`semantics_regression::array_sort_and_string_concat_edges_across_tiers`.

## Evidencia

### Tamaño de `dispatch_until` (`nm -C --size-sort`, `benchmarks/results/stage3-x/asm-audit.txt`)

| Binario | `stage2-final` | `after-x` | Delta |
|---|---:|---:|---:|
| `nano` | `15 439 B` | `16 191 B` | `+752 B` (por desbloquear `GET_ELEM`/`SET_ELEM`) |
| `negu` | `19 740 B` | `19 689 B` | `-51 B` |
| `negu-full` | `19 735 B` | `19 684 B` | `-51 B` |

### Medición emparejada `stage2-final → after-x` (`bytecode`, `15` pares / `50` `startup`, semilla `0x4e45475558300001`, `0` inválidos)

- **Nano T0** (`20261229T185214Z_paired_x-nano-vs-s2-bc`): `10/10` `< 1,0`,
  `6/10` `confirmed_simultaneous`, **`0` regresiones**:
  - `array-ops`: `446,74 → 244,29 ms` (**`0,547×`**, RSS **`16,34 → 10,54 MiB`**).
  - `closures`: `71,13 → 53,39 ms` (**`0,751×`**).
  - `object-shapes`: `115,52 → 103,22 ms` (**`0,894×`**).
  - `deltablue`: `1,360 → 1,226 s` (**`0,901×`**).
  - `string-build`: `10,88 → 9,91 ms` (**`0,911×`**).
  - `richards`: `905,02 → 831,43 ms` (**`0,919×`**).
- **Core T1** (`20261229T185358Z_paired_x-core-vs-s2-bc`):
  - `array-ops`: `459,67 → 260,41 ms` (**`0,567×`**, RSS **`17,91 → 12,07 MiB`**, `confirmed_simultaneous`).
  - `string-build`: `11,62 → 10,82 ms` (**`0,931×`**, `confirmed_simultaneous`).
  - Nota transparente: `object-shapes` registró `84,83 → 87,71 ms` (`1,034×`,
    IC 99,5% `[1,001, 1,047]`) y `app-bundle` `3,20 → 3,36 ms` (`1,050×`,
    IC 99,5% `[0,985, 1,115]`). En `negu-full` (mismo código caliente)
    `object-shapes` bajó a `87,06 ms` (`0,984×`) y `app-bundle` a `3,29 ms`
    (`0,992×`), indicando sensibilidad de alineación de `VmContext`/binario que
    se aborda en `AA`.
- **Full T1** (`20261229T185525Z_paired_x-full-vs-s2-bc`): `8/10` `< 1,0`,
  **`0` regresiones**:
  - `array-ops`: `462,94 → 264,55 ms` (**`0,571×`**, RSS **`18,02 → 12,30 MiB`**, `confirmed_simultaneous`).
  - `string-build`: `11,82 → 11,21 ms` (**`0,949×`**, `confirmed_improvement`).

### Verificación semántica y de GC

- `clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
- `audit_au1` (3/3), `gc_rooting_zeal` (12/12), `phase5_stdlib_modern` (15/15),
  `runtime_stdlib_h` (7/7, incl. mutación `arr.push(0)` durante `sort`) y
  `semantics_regression::array_sort_and_string_concat_edges_across_tiers` en
  verde en Core T0/T1 y Nano T0.

## Consecuencias

- Reduce `array-ops` en un `43–45 %` y su RSS en `~5,8 MiB` en los tres
  perfiles, situando proyectadamente a Nano por debajo de MicroQuickJS y a Core
  por debajo de QuickJS-ng en dicha carga (a confirmar en el ensayo consolidado
  de 30/100 pares).
- Acelera sustancialmente `closures`, `object-shapes`, `deltablue`, `richards`
  y `string-build` en Nano T0 sin introducir tablas T1.
- Corrige dos fallos reales de conformidad (`Object.freeze` en `sequence_put` y
  `0 in Proxy(array)` en `proxy_has`).

