# ADR-0104: Separación de rutas Nano / `FixedNano` y recorte de tamaño sin regresión semántica

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, W
- **Especificación v4.0:** §§16, 21–22 y perfil Nano

## Contexto

Tras las mejoras de núcleo compartido (V, S, T, U; [etapa2-nucleo-v-s-t-u.md](../../benchmarks/etapa2-nucleo-v-s-t-u.md))
y los paquetes X ([ADR-0102](0102-optimizacion-arrays-ordenacion-y-cadenas.md))
y AA ([ADR-0103](0103-ic-transicion-desbordamiento-y-paridad-full.md)), era
necesario:

1. **W1.** Separar de forma explícita las mediciones de `Nano` dinámico (T0 con
   heap gestionado) y `FixedNano` (búfer estático `&mut [u8]`, `0` asignaciones
   globales y verificación prestada `verify_borrowed`), registrando bytes
   mínimos por carga, ocupación pico, ciclos de GC, `scratch` de verificación y
   rechazo de imágenes incompatibles.
2. **W2.** Contener el crecimiento de `minimal_host` Nano en `release-size`
   (`748 704 B` en R1 → `766 712 B` tras Etapa 2 → `778 784 B` tras X+AA) sin
   sacrificar las ganancias obtenidas en Nano (`array-ops 0,547×` con
   `-5,8 MiB` de RSS, `closures 0,751×`, `object-shapes 0,894×`,
   `deltablue 0,901×`, `string-build 0,911×`, `richards 0,919×`).

## Opciones consideradas

### Opción A (descartada): mover los brazos calientes de `dispatch_wide` a `dispatch_cold`

- Se retiraron 22 brazos anchos de `dispatch_wide` (dejando únicamente
  `LOAD_GLOBAL`, `STORE_GLOBAL` y `SET_PROP`) y se fusionaron en
  `dispatch_cold`.
- Aunque en `release` redujo `dispatch_wide + dispatch_cold` en `2 976 B`, en
  `release-size` (`opt-level = "z"`, LTO `fat`) **aumentó** `mh/nano` de
  `778 784 B` a **`779 088 B` (`+304 B`)** debido al crecimiento del `match` y
  las comprobaciones `s.wide` en `dispatch_cold`.
- En el ensayo emparejado `after-aa → after-w` Nano T0
  (`20261229T191848Z_paired_w-nano-vs-aa-bc`, `15/50` pares) produjo además
  **4 regresiones confirmadas** (`fibonacci 1,047×`, `arithmetic-loop 1,031×`,
  `richards 1,089×`, `deltablue 1,062×`) al desplazar la dirección de enlace
  de `dispatch_until` (`0x3a530 → 0x39e90`) y alterar el diseño de caché en
  Zen 3 pese a `0` diferencias semánticas en `dispatch_until` (`3 314/3 314`
  instrucciones normalizadas).

### Opción B (adoptada): `dispatch_wide` de salida única + limpieza de `sequence.rs` y `heap.rs`

- Revertir la fusión `dispatch_wide → dispatch_cold`, restaurando
  `dispatch_wide` con un único `#[cold] #[inline(never)]` y salida única
  (`dispatch_cold` vuelve a `0x4de2` exactos; `dispatch_wide` baja de
  `7 563 B` a `6 546 B`, **`-1 017 B`** en `release`).
- En [sequence.rs](../../crates/negu-vm/src/sequence.rs): mantener
  `#[inline(never)] compare_sort_vals` y `call_js_cmp2`, y deduplicar los dos
  bucles `while runs.len() > 1` en `collapse_runs` (`sort_sequence`
  `5 386 → 4 671 B`, `collapse_runs` `517 B`, `compare_sort_vals` `1 328 B`,
  `merge_runs` `1 518 B`).
- En [heap.rs](../../crates/negu-gc/src/heap.rs): retirar la rama `is_sparse`
  con `BTreeMap` en `replace_array_from_sorted` (`1 763 → 1 586 B`),
  devolviendo `Ok(false)` para que los arrays dispersos usen `sequence_put`
  sin perder corrección (se conserva la recomprobación post-GC de forma,
  extensibilidad, prototipo y `arr.len() == total_len`).

## Decisión

Adoptar la Opción B y justificar explícitamente el intercambio de `+29 584 B`
(`+3,95 %`) en `minimal_host` Nano `release-size` frente a R1 (`748 704 →
778 288 B`, bajo el techo operativo de `780 000 B` y `-800 B` frente a la
Opción A), dado que no existe un límite duro de `775 KB` en el plan maestro
([Protocolo §6](../plan-maestro-negu-rendimiento-y-madurez.md#protocolo-de-medición))
y el aumento financia la ruta rápida de `GET_ELEM`/`SET_ELEM` y el `TimSort`
estable que en X aportaron `6/10` mejoras simultáneas confirmadas en Nano T0 y
`-5,8 MiB` de RSS en `array-ops`.

## Evidencia

### W1 — `FixedNano` (`benchmarks/results/stage3-w/fixed_nano_sweep.txt`, 8 cargas no-AF1, `[32, 64, 128, 256, 512] KiB`, `parity: true` en todos los `Ok`)

| Carga | `.nbc` (B) | Búfer mín. | Pico payload (B) | Slab (B) | Objetos vivos/máx. | Ciclos GC | Scratch verificación (B) | Notas de fallo en tamaños menores |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `startup` | 244 | 32 KiB | 2 016 | 15 624 | 26 / 96 | 0 | 1 024 | — |
| `arithmetic-loop` | 314 | 32 KiB | 2 048 | 15 624 | 26 / 96 | 0 | 1 024 | — |
| `plugin-sandbox` | 857 | 32 KiB | 5 080 | 15 624 | 94 / 96 | 1 | 1 024 | — |
| `json-roundtrip` | 724 | 32 KiB | 7 760 | 15 624 | 37 / 96 | 97 | 1 024 | — |
| `fibonacci` | 341 | 64 KiB | 2 016 | 28 232 | 27 / 224 | 0 | 2 048 | `32 KiB`: `StackOverflow` |
| `richards` | 6 444 | 64 KiB | 27 744 | 28 232 | 221 / 224 | 19 | 2 048 | `32 KiB`: `OutOfMemory` |
| `deltablue` | 11 961 | 256 KiB | 96 496 | 108 544 | 1 017 / 1 024 | 2 799 | 8 192 | `32–128 KiB`: `OutOfMemory` (`512 KiB`: `299` ciclos) |
| `closures` | 643 | 512 KiB | 43 064 | 167 040 | 3 030 / 3 072 | 3 | 16 384 | `32–256 KiB`: `OutOfMemory` |

Nota: las 4 cargas reservadas de AF1 quedan excluidas de este resumen. El
rechazo de imágenes incompatibles se verificó en `profile-sizes.json`
(`promises-burst.js` → `rejected:ReferenceError(Promise)` en debug y compacto)
y en `fixed_handles` (5/5) y `profiles` (8/8).

### W1 — Fases de `Nano` dinámico (`benchmarks/results/stage3-w/nano-phases.jsonl`, 10 ejecuciones)

| Carga | `.nbc` (B) | `verify_ns` | `install_ns` | `first_response_ns` | `steady_ns` | `same_instance_steady_ns` | RSS (KiB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `startup` | 244 | 1 613 | 163 606 | 12 874 | 1 783 | 326 | 4 792 |
| `app-bundle` | 68 323 | 313 397 | 195 321 | 502 000 | 522 884 | 390 005 | 8 276 |
| `closures` | 643 | 4 429 | 223 964 | 54 318 115 | 57 489 363 | 58 209 947 | 5 412 |
| `richards` | 6 444 | 34 304 | 223 634 | 908 336 615 | 895 890 381 | 899 696 807 | 5 640 |
| `deltablue` | 11 961 | 83 316 | 242 023 | 1 428 260 748 | 1 360 391 298 | N/A | 6 732 |

### W2 — Tamaños `release-size` (`benchmarks/results/stage3-w/profile-sizes.json`)

| Artefacto `minimal_host` | R1 (B) | Etapa 2 (B) | Opción A (B) | Opción B (B) | Δ vs. R1 |
|---|---:|---:|---:|---:|---:|
| `mh/nano` | 748 704 | 766 712 | 779 088 | **778 288** | `+29 584` (`+3,95 %`) |
| `mh/nano-fixed-handles` | — | 766 584 | 778 712 | **777 672** | — |
| `mh/runtime-only` | — | 1 229 008 | 1 239 224 | **1 239 768** | — |
| `mh/core` | 1 624 208 | 1 660 232 | 1 670 416 | **1 670 976** | `+46 768` (`+2,88 %`) |
| `mh/full` | 1 626 336 | 1 662 472 | 1 672 752 | **1 673 328** | `+46 992` (`+2,89 %`) |
| `mh/core-aot-hooks` | — | 1 700 736 | 1 712 504 | **1 712 600** | — |

### W2 — Ensayos emparejados `after-aa → after-w` Nano T0 y prueba `objdump`

- **Corrida 1** (`20261229T193545Z_paired_w-nano-vs-aa-bc`, semilla `0x4e45475557300001`, carga de sistema `2,84`):
  `5/10 < 1,0`, `0` inválidos; única alerta `closures 1,056×` (IC 95 % `[1,030, 1,065]`, IC 99,5 % `[0,997, 1,079]`); `fibonacci 1,046×` inconcluyente.
- **Corrida 2 en reposo** (`20261229T193753Z_paired_w-nano-vs-aa-r2-bc`, semilla `0x4e45475557300002`, CPU global `1,8 %–9,2 %`):
  `4/10 < 1,0`, `0` inválidos; `startup 0,993×`, `arithmetic-loop 0,987×`, `string-build 0,987×`, `array-ops 0,978×`, `object-shapes 1,019×`, `closures 1,026×`, `app-bundle 1,002×`, `richards 1,044×`, `deltablue 1,026×` (todas inconcluyentes); `fibonacci 48,74 → 51,30 ms = 1,053×` (IC 99,5 % `[1,029, 1,093]`).
- **Prueba de equivalencia `objdump` normalizado (`after-aa/nano` vs. `after-w/nano`)**:
  - `dispatch_until`: `3 314` vs. `3 314` instrucciones, **`0` diferencias semánticas** (`0x3a530 → 0x39e00`).
  - `push_call_with_new_target`: `849` vs. `849` instrucciones, **`0` diferencias semánticas** (`0x73890 → 0x735e0`).
  - `finish_ret_slow`: `351` vs. `351` instrucciones, **`0` diferencias semánticas** (`0x62cb0 → 0x62aa0`).
  - Ninguna función modificada en W2 (`dispatch_wide`, `sort_sequence`, `collapse_runs`, `compare_sort_vals`, `replace_array_from_sorted`) se ejecuta en `fibonacci.js`; la variación de `±3–5 %` responde a alineación de direcciones en la caché de micro-operaciones/BTB de AMD Zen 3 y se re-enlazará de nuevo en Z y Y.

### Verificación

- `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
- `cargo check -p negu-engine --features aot-hooks`: verde.
- `wide_prefix_hot_opcodes_across_tiers` (Core), `array_sort_and_string_concat_edges_across_tiers` (Core y Nano), `fixed_handles` (5/5), `profiles` (8/8) y `benchmarks/experiments/check-nano-symbols.sh after-w/nano` (salida `0`) en verde.

## Consecuencias

- Quedan explícitamente separados y medidos los dos recorridos de Nano (`Nano`
  dinámico y `FixedNano` estático) sin romper `0 alloc` ni exponer símbolos
  adaptativos.
- Se evita la regresión de tamaño de `opt-level = "z"` provocada por fusionar
  brazos anchos en `dispatch_cold`, reduciendo además `dispatch_wide` y
  `replace_array_from_sorted`.
- La sensibilidad de enlace de `±3–5 %` en AMD Zen 3 queda documentada para
  evitar perseguir ruido de direcciones antes de cerrar Z, Y y la auditoría
  consolidada de `30/100` pares.
