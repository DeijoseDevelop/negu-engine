# ADR-0116: Compactar memoria por instancia, ropes en bloque y umbral de GC

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, etapa AI del plan maestro AG–AQ
- **Especificación v4.0:** §§14, 15, 19 y 21

## Contexto

La [línea base AG](../../benchmarks/ag-linea-base.md) y su atribución AG7
detectaron tres fuentes evitables de presión de memoria y coste en cadenas:

1. En concatenaciones repetidas de fragmentos cortos Latin-1 (`string-build`
   y `e5_rope_concat_only`), `StringEntry::Cons` reservaba un nodo rope por
   concatenación (`8 098 KiB` RSS en Core `string-build`, `6 730 KiB` en Nano).
2. En `crates/negu-builtins/src/string.rs`, `slice` y `index_of` invocaban
   `heap.get_string(s)?`, re-materializando y descartando el rope completo en
   cada llamada (`e5_slice_compare`: `14 473–14 713 ns/op`, ~`290 ms` totales).
   Además, `trim` convertía cadenas no ASCII vía `to_utf8_lossy()`, perdiendo
   sustitutos aislados (`\uD800`).
3. `HeapConfig::default().initial_gc_threshold` (`1 024 KiB`) permitía
   acumular basura temporal hasta `1 MiB` en los programas persistentes AG4
   (`dev-json-batch.js`: `1 048 562 B`, `dev-plugin-events.js`: `904 853 B`).
   En `json.rs`, `Parser::parse_string` reservaba un `String` temporal por
   cada cadena y clave de objeto.

## Opciones consideradas

### Opción A: Mantener nodos `Cons` y umbral de `1 MiB`

- Evita cambios en `heap.rs` y `string.rs`, pero retiene `8,1 MiB` en
  `string-build`, ~`290 ms` en `e5_slice_compare` y picos de `~1 MiB` en
  programas persistentes.

### Opción B: `StringEntry::Tail`, aplanado en sitio, buffer JSON reutilizable y umbral `384 KiB`

- Añadir `StringEntry::Tail { left, bytes: [u8; 10], used: u8, len: usize }`
  en `crates/negu-gc/src/heap.rs` (sin ampliar el tamaño de `StringEntry`,
  verificado `<= 32 B`), aplanado iterativo de derecha a izquierda en
  `materialize_cons`, soporte de `Tail` en `flatten_string` y trazado GC.
- En `crates/negu-builtins/src/string.rs`: aplanar en sitio con
  `heap.flatten_string` en `slice`, `index_of` (`&mut Heap`), `repeat` (sin
  clonar `src`, atajo `count == 1`) y `trim` (recorrido directo Latin-1 y
  UTF-16 con la tabla de espacios ECMAScript, preservando sustitutos aislados
  y devolviendo `s` sin asignar si no hay recorte).
- En `crates/negu-builtins/src/json.rs`: reutilizar `Parser::str_buf` al
  leer cadenas y claves de objeto.
- Barrer `HeapConfig::default().initial_gc_threshold` en `{1024, 512, 384, 256} KiB`
  y adoptar el menor valor que recorte `>= 20 %` en al menos `3/4` programas
  `dev-*` sin regresión de pared en cargas base ni persistentes.

### Opción C: Umbral `256 KiB` o `512 KiB`

- `512 KiB` sólo reduce `dev-rules-batch.js` en `-7,1 %` (Nano) y `-13,8 %`
  (Core), incumpliendo la meta de `>= 20 %` en `3/4` programas.
- `256 KiB` ralentiza `string-build` (`+13,5 %`), `core dev-json-batch.js`
  (`+6,4 %`) y `nano dev-plugin-events.js` (`+4,5 %`).

## Decisión

Se adopta la **Opción B** con `initial_gc_threshold = 384 * 1024` (`384 KiB`).
Se descartan `512 KiB` (insuficiente en `dev-rules-batch.js`) y `256 KiB`
(sobrecarga de colección en `string-build` y `dev-json-batch.js`).

## Evidencia

Mediciones en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`,
`scripts/limit-load.sh`) frente a los binarios congelados de AG. Datos en
`benchmarks/results/ai-sweep/sweep.json` y
`benchmarks/results/ai-verify/summary.json`.

### Barrido de `initial_gc_threshold` (mediana de 5 corridas `dev-*`, 7 base)

| Umbral | `nano` rules (B / µs) | `nano` json (B / µs) | `nano` plugin (B / µs) | `core` rules (B / µs) | `core` json (B / µs) | `core` plugin (B / µs) | `deltablue` (ms / KiB) | `object-shapes` (ms / KiB) | `string-build` (ms / KiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `1024 KiB` | 564 440 / 632,4 | 1 048 581 / 940,5 | 861 487 / 279,4 | 607 806 / 588,2 | 1 048 562 / 1 059,8 | 904 853 / 223,8 | 1 311,6 / 5 936 | 118,8 / 22 296 | 10,03 / 5 548 |
| `512 KiB` | 524 228 / 636,5 | 524 282 / 862,9 | 524 255 / 269,0 | 524 230 / 590,8 | 524 279 / 1 070,1 | 524 281 / 224,0 | 1 297,1 / 5 068 | 117,5 / 22 316 | 10,34 / 5 680 |
| **`384 KiB`** | **393 176 / 600,4** | **393 212 / 891,7** | **393 195 / 268,5** | **393 212 / 581,3** | **393 205 / 1 070,2** | **393 206 / 212,9** | **1 334,4 / 5 004** | **116,8 / 22 028** | **10,07 / 5 604** |
| `256 KiB` | 262 142 / 635,4 | 262 139 / 890,8 | 262 088 / 292,0 | 262 144 / 550,6 | 262 140 / 1 127,5 | 262 096 / 206,1 | 1 299,6 / 4 904 | 116,2 / 22 340 | 11,38 / 5 716 |

Microbenchmark `e5_slice_compare` (20 000 cortes + comparación, mediana de 5
corridas): **`7,211 ms` totales** (salida `20000`, frente a ~`290 ms` previos
en AG7).

### Corridas emparejadas S1/S2 (`negu-lab paired` frente a AG)

`n = 30` pares en cargas base, `n = 50` en `startup` (IC 99,5 % Bonferroni):

| Perfil | Carga | Sesión | Ratio pared (IC 99,5 %) | Veredicto pared | RSS AG → AI (KiB) | Ratio RSS (IC 99,5 %) | Veredicto RSS |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Core | `string-build` | S1 | `0,830×` `[0,714, 0,884]` | `confirmed_simultaneous` | 8 098 → 5 614 | `0,693×` `[0,686, 0,702]` | `confirmed_simultaneous` |
| Core | `string-build` | S2 | `0,812×` `[0,781, 0,868]` | `confirmed_simultaneous` | 8 094 → 5 464 | `0,675×` `[0,664, 0,686]` | `confirmed_simultaneous` |
| Core | `deltablue` | S1 | `0,975×` `[0,957, 0,997]` | `inconclusive` | 5 768 → 4 838 | `0,839×` `[0,823, 0,851]` | `confirmed_simultaneous` |
| Core | `deltablue` | S2 | `0,970×` `[0,957, 0,987]` | `inconclusive` | 5 832 → 4 818 | `0,826×` `[0,803, 0,840]` | `confirmed_simultaneous` |
| Core | `object-shapes` | S1 | `0,967×` `[0,941, 1,074]` | `inconclusive` | 22 300 → 22 148 | `0,993×` `[0,989, 0,999]` | `inconclusive` |
| Core | `object-shapes` | S2 | `0,957×` `[0,935, 0,995]` | `inconclusive` | 22 230 → 21 972 | `0,988×` `[0,982, 0,992]` | `inconclusive` |
| Core | `startup` | S1 | `0,723×` `[0,638, 0,852]` | `confirmed_simultaneous` | 4 290 → 4 358 | `1,016×` `[1,002, 1,030]` | `inconclusive` |
| Core | `startup` | S2 | `0,748×` `[0,624, 0,858]` | `confirmed_simultaneous` | 4 228 → 4 176 | `0,988×` `[0,971, 1,010]` | `inconclusive` |
| Nano | `string-build` | S1 | `0,891×` `[0,840, 0,928]` | `confirmed_simultaneous` | 6 730 → 3 992 | `0,593×` `[0,571, 0,598]` | `confirmed_simultaneous` |
| Nano | `string-build` | S2 | `0,902×` `[0,813, 0,944]` | `confirmed_simultaneous` | 6 756 → 4 000 | `0,592×` `[0,585, 0,602]` | `confirmed_simultaneous` |
| Nano | `startup` | S1 | `0,952×` `[0,859, 1,043]` | `inconclusive` | 3 002 → 2 872 | `0,957×` `[0,921, 0,963]` | `inconclusive` |
| Nano | `startup` | S2 | `0,889×` `[0,782, 0,985]` | `confirmed_simultaneous` | 3 012 → 2 868 | `0,952×` `[0,920, 0,961]` | `inconclusive` |
| Full | `string-build` | S1 | `0,882×` `[0,809, 0,962]` | `confirmed_simultaneous` | 8 060 → 5 468 | `0,678×` `[0,668, 0,687]` | `confirmed_simultaneous` |
| Full | `string-build` | S2 | `0,817×` `[0,756, 0,890]` | `confirmed_simultaneous` | 8 062 → 5 470 | `0,678×` `[0,666, 0,686]` | `confirmed_simultaneous` |
| Full | `startup` | S1 | `0,801×` `[0,684, 0,935]` | `confirmed_simultaneous` | 4 332 → 4 256 | `0,982×` `[0,968, 1,001]` | `inconclusive` |
| Full | `startup` | S2 | `0,765×` `[0,649, 0,849]` | `confirmed_simultaneous` | 4 372 → 4 232 | `0,968×` `[0,955, 0,983]` | `inconclusive` |

### `multi_instance` (`n = 100`, `empty`, `--two-cycles`)

- Nano: `61,92 KiB/ctx` (ciclo 2: `62,20 KiB/ctx`, `8,092 ms`).
- Core: `155,48 KiB/ctx` (ciclo 2: `160,40 KiB/ctx`, `22,000 ms`, cumple `<= 200 KiB/ctx`).
- Full: `155,44 KiB/ctx` (ciclo 2: `160,32 KiB/ctx`, `19,259 ms`).

### Programas persistentes AG4 (`persistent_bench`, mediana de 7 corridas vs. AG)

| Programa | Perfil | Pico AG → AI (B) | Ratio pico | Lote AG → AI (µs) | Ratio lote |
| --- | --- | ---: | ---: | ---: | ---: |
| `dev-rules-batch.js` | Nano | 564 440 → 393 176 | `0,697×` (`−30,3 %`) | 598,5 → 592,4 | `0,990×` |
| `dev-rules-batch.js` | Core | 607 806 → 393 212 | `0,647×` (`−35,3 %`) | 563,7 → 524,6 | `0,931×` |
| `dev-rules-batch.js` | Full | 607 806 → 393 212 | `0,647×` (`−35,3 %`) | 573,5 → 569,7 | `0,993×` |
| `dev-json-batch.js` | Nano | 1 048 581 → 393 212 | `0,375×` (`−62,5 %`) | 940,9 → 859,8 | `0,914×` |
| `dev-json-batch.js` | Core | 1 048 562 → 393 205 | `0,375×` (`−62,5 %`) | 1 124,8 → 1 066,3 | `0,948×` |
| `dev-json-batch.js` | Full | 1 048 562 → 393 205 | `0,375×` (`−62,5 %`) | 1 079,2 → 1 058,3 | `0,981×` |
| `dev-plugin-events.js` | Nano | 861 487 → 393 195 | `0,456×` (`−54,4 %`) | 302,8 → 262,8 | `0,868×` |
| `dev-plugin-events.js` | Core | 904 853 → 393 206 | `0,435×` (`−56,5 %`) | 229,9 → 209,4 | `0,911×` |
| `dev-plugin-events.js` | Full | 904 853 → 393 206 | `0,435×` (`−56,5 %`) | 240,0 → 219,0 | `0,913×` |
| `dev-host-bridge.js` | Nano | 32 827 → 32 827 | `1,000×` | 318,0 → 279,9 | `0,880×` |
| `dev-host-bridge.js` | Core | 76 193 → 76 193 | `1,000×` | 337,3 → 297,7 | `0,883×` |
| `dev-host-bridge.js` | Full | 76 193 → 76 193 | `1,000×` | 309,3 → 317,7 | `1,027×` |

### Estabilidad de suspensiones `await` (`audit_au2::ai4_await_four_windows`, release)

4 ventanas × 250 000 `await` (1 000 000 total, límite `64 MiB`):
`live = 71 646 B`, `peak_cumulative = 393 158 B`, `objects = 500`,
`strings = 330` en las cuatro ventanas (`0,00 %` de crecimiento, `0` raíces
huérfanas; `pause_us`: `102 221`, `56 367`, `31 955`, `31 351`).

## Consecuencias

- Se cumplen todas las compuertas AI: `string-build` Core RSS `0,675×–0,693×`
  (`<= 0,75×`), `multi_instance` Core `155,48 KiB/ctx` (`<= 200 KiB/ctx`),
  recorte de pico `>= 30 %` en `3/4` programas `dev-*` en los tres perfiles,
  estabilidad exacta `0,00 %` en `ai4_await_four_windows` y corrección de
  sustitutos aislados en `String.prototype.trim`.
- Se conservan ABI C `1.2.0`, formato `.nbc` v1.2, cero dependencias externas,
  `unsafe_code = "deny"` y núcleo `no_std`.
- Las pruebas `packed_tails_preserve_shared_prefixes_and_utf16_after_gc` y
  `rope_builtins_flatten_once_and_preserve_utf16_surrogates` protegen las
  invariantes de ropes y UTF-16.
