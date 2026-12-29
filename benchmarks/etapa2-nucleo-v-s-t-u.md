# Etapa 2 — Núcleo compartido (`V`, `S`, `T`, `U`), `W3` y `AC3` (lote 1)

Informe consolidado de la Etapa 2 sobre el commit base
`1b7803e770a8dd80b6177818c1710d81f7c6f3ea` (árbol con cambios locales sin
publicar los planes maestros ni `README.md`/`docs/README.md`).

## 1. Procedencia y restricciones

- **Hardware / SO:** AMD Ryzen 7 7730U with Radeon Graphics (16 hilos lógicos),
  GNU/Linux, kernel `7.0.0-56-generic`.
- **Toolchain:** `rustc 1.97.1 (8bab26f4f 2026-07-14)`, LLVM `22.1.6`.
- **Cuota de ejecución:** una sola carga pesada a la vez bajo
  `run-limited.sh` (sin bus de usuario systemd en el entorno aislado: 1
  trabajador, `nice 15`, vigilancia de RAM/CPU), `sleep 2` entre corridas
  consecutivas de `negu-lab`.
- **Protocolo emparejado consolidado:** `negu-lab paired --mode bytecode --suite base --pairs 30 --startup-pairs 100 --seed 0x4e45475552320002` (`warmup 1`,
  `bootstrap 10000`, `bonferroni_m 10`, `margin 0.05`, `reg_margin 0.03`).
  **0 pares inválidos y 0 errores de salida** en las 7 corridas listadas en
  [dirs.tsv](results/stage2-final/dirs.tsv).
- **Cargas reservadas AF1:** `rules-short`, `service-steady`, `host-calls` y
  `promises-burst` permanecen selladas y no se cronometran ni reportan aquí.

## 2. Resumen de intervenciones (`V`, `S`, `T`, `U`, `W3`, `AC3 lote 1`)

| Paquete | Hipótesis | Métrica | Antes | Después | Veredicto |
|---|---|---|---|---|---|
| `V` ([ADR-0098](../docs/adr/0098-cache-global-por-modulo-y-sondeo-ic.md)) | El acceso a globales sin caché en T0/hashing en T1 y los fallos de IC por colisión dominaban `arithmetic-loop`, `richards` y `deltablue`. | Fallos IC `vm_work_profile` (Core T1) y emparejado `r1-base → after-v` (15/50 pares) | `richards`: `~2,65 M` get / `~1,22 M` set; `deltablue`: `2 104 118` get / `492 130` set | `richards`: `643` (`-99,98 %`) / `2 638` (`-99,78 %`); `deltablue`: `1 592` (`-99,92 %`) / `132 778` (`-73,0 %`); Nano `arith 0,302×`, Core `arith 0,871×`, `shapes 0,893×`, `richards 0,946×` | **Adoptado** (regresiones T1/Full por presión de registros corregidas en `S`) |
| `S` ([ADR-0099](../docs/adr/0099-optimizacion-bucle-despacho-t0.md)) | `dispatch_until` sufría derrames de registros, `70` `drop_glue::<VmError>` y `40` copias de recarga de marco. | `objdump` y emparejado `after-v → after-s` (Core T1, 15/50 pares) | `24 699 B` Core / `25 306 B` Full, `70` `drop_vmerr`, `1 140–1 195` `(%rsp)` | `21 937 B` Core / `21 941 B` Full / `17 729 B` Nano, `0` `drop_vmerr`, `873`/`640` `(%rsp)`; Core T1 `8/8` pesadas `confirmed_simultaneous` (`0,602×–0,865×`) | **Confirmado** (paridad estructural Core/Full restaurada a `4 B`) |
| `T` ([ADR-0100](../docs/adr/0100-marcos-ligeros-y-ruta-rapida-llamada-retorno.md)) | `CallFrame` de `120 B` con `Drop` y doble extensión de `regs` encarecían cada llamada ordinaria y la pila nativa. | `objdump`, micro de llamada y emparejado `after-s → after-t` (15/50 pares) | `CallFrame 120 B`, pila `dispatch_until` `0xda8` (`negu`/`full`) y `0xcd8` (`nano`) | `CallFrame` `Copy <= 48 B`, pila `0x1b8` (`-87 %`) / `0xe8` (`-93 %`); `0` regresiones en 30 combos; Core `fib 0,800×`, `deltablue 0,890×`, `closures 0,904×`, `richards 0,912×`; `call_simple` Core T1 `94,6 → 73,8 ms` | **Confirmado** |
| `U` ([ADR-0101](../docs/adr/0101-rutas-rapidas-aritmetica-y-fronteras-ieee754.md)) | Rutas rápidas flotantes en línea vs. enteros en línea + `as_number()` en `slow_*`. | `objdump`, IEEE 754 y emparejado `after-t → after-u` (15/50 pares) | Opción A (descartada): `+1 869 B` (`21 578 B` Core), Full `arith 1,068×` (`confirmed_regression`) | Opción B (adoptada): `+31 B` (`19 740 B` Core / `19 735 B` Full / `15 439 B` Nano), `0` regresiones en 30 combos, Core `9/10` `< 1,0` (inconcluyentes), test IEEE 754 pasando | **Adoptado (recortado)** |
| `W3` | Mantener integridad de `FixedNano`, cero asignaciones globales y aislamiento de símbolos de Nano. | Suites `fixed_*`, `profiles` y `check-nano-symbols.sh` | Línea base Etapa 1 | `fixed_handles` 5/5, `fixed_nano_runtime` 3/3, `fixed_nano_zero_alloc` 4/4, `profiles` 8/8, `check-nano-symbols.sh stage2-final/nano` OK (salida 0) | **Confirmado** |
| `AC3 (lote 1)` | Tres reglas tempranas compartidas de coste nulo en VM (sentencia única con `let // ASI`, octales/no-octales estrictos y BigInt con cero inicial, `default:` duplicado y redeclaraciones léxicas en bloque/switch). | Test262 congelado (`3bdf15a6e251`) | Nano `13 358/16 224` (`82,33 %`); Core y Full `27 952/37 148` (`75,24 %`) | Nano **`13 515/16 224` (`83,30 %`, `+157`)**; Core y Full **`28 251/37 148` (`76,05 %`, `+299`)**; `0` cierres, `0` pérdidas vs passlists y AC1 | **Confirmado** |

## 3. Auditoría consolidada `r1-base → stage2-final` (30 pares / 100 `startup`)

### 3.1 Nano T0 — [paired_report.md](results/20261229T180948Z_paired_r2-nano-before-after-bc/paired_report.md)

Descriptivo (`< 1,0`): **9/10** · Confirmadas IC 95%: **8/10** · Confirmadas simultáneas (IC 99,5%): **8/10** · Regresiones: **0** · Inválidas: **0**.

| Carga | Base med. | Cand med. | Ratio | IC 99,5% | RSS base → cand | Veredicto |
|---|---:|---:|---:|---|---|---|
| `startup` | 1.41 ms | 1.41 ms | 0.998× | [0.945, 1.056] | 2.91 → 2.92 MiB | `inconclusive` |
| `fibonacci` | 91.81 ms | 48.85 ms | **0.532×** | [0.523, 0.543] | 2.95 → 2.91 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 1.973 s | 407.05 ms | **0.206×** | [0.198, 0.212] | 2.93 → 2.91 MiB | `confirmed_simultaneous` |
| `string-build` | 28.14 ms | 11.83 ms | **0.420×** | [0.401, 0.460] | 6.61 → 6.65 MiB | `confirmed_simultaneous` |
| `array-ops` | 752.10 ms | 448.66 ms | **0.597×** | [0.584, 0.618] | 16.32 → 16.34 MiB | `confirmed_simultaneous` |
| `object-shapes` | 223.58 ms | 115.50 ms | **0.517×** | [0.507, 0.522] | 20.54 → 20.53 MiB | `confirmed_simultaneous` |
| `closures` | 197.95 ms | 72.40 ms | **0.366×** | [0.354, 0.373] | 3.37 → 3.41 MiB | `confirmed_simultaneous` |
| `app-bundle` | 3.43 ms | 3.49 ms | 1.015× | [0.927, 1.091] | 3.50 → 3.53 MiB | `inconclusive` |
| `richards` | 1.208 s | 899.15 ms | **0.744×** | [0.734, 0.755] | 3.26 → 3.28 MiB | `confirmed_simultaneous` |
| `deltablue` | 1.671 s | 1.337 s | **0.800×** | [0.783, 0.810] | 4.35 → 4.39 MiB | `confirmed_simultaneous` |

### 3.2 Core T1 — [paired_report.md](results/20261229T181450Z_paired_r2-core-before-after-bc/paired_report.md)

Descriptivo (`< 1,0`): **9/10** · Confirmadas IC 95%: **9/10** · Confirmadas simultáneas (IC 99,5%): **8/10** · Regresiones: **0** · Inválidas: **0**.

| Carga | Base med. | Cand med. | Ratio | IC 99,5% | RSS base → cand | Veredicto |
|---|---:|---:|---:|---|---|---|
| `startup` | 2.23 ms | 2.31 ms | 1.035× | [0.969, 1.074] | 4.46 → 4.42 MiB | `inconclusive` |
| `fibonacci` | 87.55 ms | 52.79 ms | **0.603×** | [0.597, 0.610] | 4.43 → 4.43 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 861.62 ms | 439.60 ms | **0.510×** | [0.500, 0.521] | 4.42 → 4.43 MiB | `confirmed_simultaneous` |
| `string-build` | 16.36 ms | 12.71 ms | **0.777×** | [0.735, 0.830] | 8.20 → 8.17 MiB | `confirmed_simultaneous` |
| `array-ops` | 584.17 ms | 452.74 ms | **0.775×** | [0.768, 0.781] | 17.90 → 17.93 MiB | `confirmed_simultaneous` |
| `object-shapes` | 119.42 ms | 83.61 ms | **0.700×** | [0.696, 0.706] | 22.08 → 22.14 MiB | `confirmed_simultaneous` |
| `closures` | 99.06 ms | 60.73 ms | **0.613×** | [0.604, 0.622] | 4.94 → 4.88 MiB | `confirmed_simultaneous` |
| `app-bundle` | 4.17 ms | 3.85 ms | **0.924×** | [0.853, 1.038] | 5.18 → 5.15 MiB | `confirmed_improvement` (IC 95% `[0.868, 0.995]`) |
| `richards` | 930.97 ms | 577.03 ms | **0.620×** | [0.608, 0.632] | 4.77 → 4.87 MiB | `confirmed_simultaneous` |
| `deltablue` | 1.425 s | 988.57 ms | **0.694×** | [0.683, 0.712] | 5.95 → 6.02 MiB | `confirmed_simultaneous` |

### 3.3 Full T1 — [paired_report.md](results/20261229T181826Z_paired_r2-full-before-after-bc/paired_report.md)

Descriptivo (`< 1,0`): **9/10** · Confirmadas IC 95%: **8/10** · Confirmadas simultáneas (IC 99,5%): **8/10** · Regresiones: **0** · Inválidas: **0**.

| Carga | Base med. | Cand med. | Ratio | IC 99,5% | RSS base → cand | Veredicto |
|---|---:|---:|---:|---|---|---|
| `startup` | 2.25 ms | 2.30 ms | 1.021× | [0.965, 1.088] | 4.62 → 4.56 MiB | `inconclusive` |
| `fibonacci` | 81.92 ms | 53.83 ms | **0.657×** | [0.646, 0.665] | 4.58 → 4.59 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 797.24 ms | 447.12 ms | **0.561×** | [0.549, 0.567] | 4.58 → 4.50 MiB | `confirmed_simultaneous` |
| `string-build` | 16.29 ms | 12.91 ms | **0.793×** | [0.755, 0.821] | 8.31 → 8.20 MiB | `confirmed_simultaneous` |
| `array-ops` | 576.66 ms | 459.91 ms | **0.798×** | [0.793, 0.807] | 18.05 → 17.99 MiB | `confirmed_simultaneous` |
| `object-shapes` | 109.55 ms | 88.70 ms | **0.810×** | [0.796, 0.824] | 22.22 → 22.23 MiB | `confirmed_simultaneous` |
| `closures` | 94.92 ms | 61.99 ms | **0.653×** | [0.645, 0.666] | 5.04 → 5.10 MiB | `confirmed_simultaneous` |
| `app-bundle` | 4.04 ms | 3.86 ms | 0.955× | [0.846, 1.079] | 5.30 → 5.22 MiB | `inconclusive` |
| `richards` | 808.58 ms | 587.00 ms | **0.726×** | [0.715, 0.739] | 4.96 → 4.96 MiB | `confirmed_simultaneous` |
| `deltablue` | 1.317 s | 1.008 s | **0.765×** | [0.749, 0.777] | 6.08 → 6.10 MiB | `confirmed_simultaneous` |

## 4. Posición competitiva y paridad Core vs. Full (`bytecode`, 30/100 pares)

| Carga | Nano / MicroQuickJS ([report](results/20261229T182153Z_paired_r2-nano-mquickjs-bc/paired_report.md)) | Core T1 / QuickJS-ng ([report](results/20261229T182508Z_paired_r2-core-qjs-bc/paired_report.md)) | Full T1 / Static Hermes ([report](results/20261229T182737Z_paired_r2-full-hermes-bc/paired_report.md)) | Full T1 / Core T1 ([report](results/20261229T182957Z_paired_r2-core-vs-full-bc/paired_report.md)) |
|---|---:|---:|---:|---:|
| `startup` | 1.667× (1.21 ms vs 725.9 µs) | 1.777× (2.14 vs 1.20 ms) | **0.580×** (1.92 vs 3.31 ms) | 0.998× (`inconclusive`) |
| `fibonacci` | 2.030× (49.30 vs 24.29 ms) | 1.757× (54.38 vs 30.95 ms) | 2.276× (53.98 vs 23.72 ms) | 1.022× (`inconclusive`) |
| `arithmetic-loop` | 1.682× (417.14 vs 248.07 ms) | 1.992× (451.85 vs 226.85 ms) | 1.258× (453.96 vs 360.91 ms) | 1.018× (`inconclusive`) |
| `string-build` | **0.009×** (10.97 ms vs 1.171 s) | 1.599× (12.17 vs 7.61 ms) | 1.400× (11.76 vs 8.40 ms) | 0.999× (`inconclusive`) |
| `array-ops` | 1.192× (451.40 vs 378.78 ms) | 1.469× (459.85 vs 313.11 ms) | **0.704×** (465.00 vs 660.77 ms) | 1.010× (`inconclusive`) |
| `object-shapes` | 2.358× (114.90 vs 48.73 ms) | **0.870×** (84.17 vs 96.78 ms) | 2.052× (88.84 vs 43.29 ms) | `1.048×` (`confirmed_regression`) |
| `closures` | 3.248× (71.08 vs 21.89 ms) | 2.124× (61.38 vs 28.90 ms) | 2.134× (61.81 vs 28.96 ms) | 1.011× (`inconclusive`) |
| `app-bundle` | 2.200× (2.66 vs 1.21 ms) | 1.890× (3.41 vs 1.81 ms) | **0.893×** (3.38 vs 3.79 ms) | 0.985× (`inconclusive`) |
| `richards` | 3.672× (904.78 vs 246.42 ms) | 1.380× (585.32 vs 424.14 ms) | 3.438× (598.11 vs 173.98 ms) | 1.027× (`inconclusive`) |
| `deltablue` | 2.930× (1.359 s vs 463.69 ms) | 1.261× (1.006 s vs 797.79 ms) | 2.919× (1.010 s vs 346.11 ms) | 1.004× (`inconclusive`) |

**Hitos destacados:**
- **Core T1 supera por primera vez a QuickJS-ng** en `object-shapes`: **`0.870×`** (`84.17` vs `96.78 ms`, RSS `22.06` vs `32.44 MiB`, `confirmed_simultaneous`).
- **Full T1 mantiene `3/10` victorias simultáneas** frente a Static Hermes (`startup 0.580×`, `array-ops 0.704×`, `app-bundle 0.893×`) con menor RSS en las diez cargas (`4.57–22.17 MiB` vs `9.29–31.37 MiB`).
- **Nano T0 mantiene `1/10` victoria simultánea** frente a MicroQuickJS (`string-build 0.009×`, RSS `6.66` vs `65.79 MiB`) y recorta drásticamente las brechas (`arithmetic-loop` `~9.3× → 1.682×`, `closures` `~11.6× → 3.248×`).
- **Paridad Core vs. Full:** `9/10` inconcluyentes (`0.985×–1.027×`); queda una única regresión confirmada en `object-shapes` (`1.048×`, `84.67 → 88.75 ms`), anotada para investigar en la Etapa 3 (`Y`/`AA`).

## 5. Tamaño binario (`release-size`, [profile-sizes.json](results/stage2-final/profile-sizes.json))

| Artefacto | R1 (`r1-baseline`) | Etapa 2 (`stage2-final`) | Variación |
|---|---:|---:|---:|
| `minimal_host` `runtime-only` | `1 202 824 B` | `1 229 008 B` | `+26 184 B` (`+2.18 %`) |
| `minimal_host` `nano` | `748 704 B` | `766 712 B` | **`+18 008 B` (`+2.41 %`)** |
| `minimal_host` `nano-fixed-handles` | `748 560 B` | `766 584 B` | `+18 024 B` (`+2.41 %`) |
| `minimal_host` `core` | `1 624 208 B` | `1 660 232 B` | `+36 024 B` (`+2.22 %`) |
| `minimal_host` `core-intl` | `1 650 320 B` | `1 686 632 B` | `+36 312 B` (`+2.20 %`) |
| `minimal_host` `full` | `1 626 336 B` | `1 662 472 B` | `+36 136 B` (`+2.22 %`) |
| `minimal_host` `full-intl` | `1 652 416 B` | `1 688 792 B` | `+36 376 B` (`+2.20 %`) |
| `minimal_host` `core-aot-hooks` | `1 662 280 B` | `1 700 736 B` | `+38 456 B` (`+2.31 %`) |
| CLI `negu` (Core) | `1 774 776 B` | `1 809 256 B` | `+34 480 B` (`+1.94 %`) |
| CLI `negu` (Full) | `1 831 344 B` | `1 863 848 B` | `+32 504 B` (`+1.77 %`) |
| Ejemplo `nano` | `748 688 B` | `766 728 B` | `+18 040 B` (`+2.41 %`) |
| `libnegu.so` | `1 874 416 B` | `1 913 392 B` | `+38 976 B` (`+2.08 %`) |
| `libnegu.a` | `33 110 192 B` | `33 381 920 B` | `+271 728 B` (`+0.82 %`) |

**Atribución del crecimiento de `nano` (`+18 008 B`, `+2.41 %` sobre R1, por encima del umbral orientativo de `+1 %`):**
Comparación `nm -C --size-sort` entre `r1-base/nano` y `stage2-final/nano` (`release`):
- Crecimiento: `dispatch_wide` (`+7 563 B`, extraído fuera de `dispatch_until`),
  `write_prop_inner` (`+2 559 B`, reemplaza `write_prop_cached` `-1 388 B`, neto `+1 171 B`),
  `finish_ret_slow` (`+1 518 B`), `load_global_cached_or_slow` (`+1 462 B`, reemplaza `load_global_cached` `-1 205 B`, neto `+257 B`),
  `store_global_slow` (`+966 B`), `call_native_base` (`+858 B`), `unwind` (`+632 B`), `on_periodic_check` (`+591 B`),
  `record_global_slot` (`+393 B`), `frame_extra_mut` (`+337 B`), `slow_add` (`+304 B`), `slow_cmp` (`+301 B`).
- Reducciones parciales: `dispatch_until` (`-4 251 B`), `dispatch_cold` (`-3 162 B`), `coerce_primitive` (`-459 B`), `drop_glue::<Vec<CallFrame>>` (`-408 B`).
- **Decisión:** no tocar `negu-vm` al cierre de la Etapa 2 para preservar la
  auditoría congelada de 30/100 pares; el recorte de tamaño de Nano (`dispatch_wide`
  y auxiliares fríos) queda asignado a **Etapa 3 (`W2`)**.

Adicionalmente, `profile-sizes.py` detectó y permitió corregir un fallo de
compilación bajo `--features aot-hooks` en `crates/negu-vm/src/aot.rs`
(`StepCtx` seguía referenciando `code_start`/`code_end` en lugar de `fn_idx`).
La comprobación `cargo check -p negu-engine --features aot-hooks` queda
incorporada a la verificación final.

## 6. Conformidad (`AC3 lote 1`), seguridad de pila (`AC2`) y bibliotecas (`AC5`)

- **Test262 (`3bdf15a6e251`, `benchmarks/results/stage2-ac3-batch1/`):**
  - **Nano (17 directorios):** `13 358 → 13 515 / 16 224` (**`83,30 %`**, `+157` altas, `2 709` fallidas, `15 038` omitidas, `0` cierres, `0` pérdidas vs. `nano_passlist.txt` y AC1).
    Mayores ganancias: `block-scope/syntax +39`, `literals/numeric +23`, `statements/switch +23`, `statements/if +21`, `statements/let +13`.
    Categorías residuales principales: `uncaught:Error (855)`, `uncaught:ReferenceError (776)`, `uncaught:TypeError (520)`, `syntax_error (307)`, `wrong_negative_error (209)`.
  - **Core y Full (31 directorios):** `27 952 → 28 251 / 37 148` (**`76,05 %`**, `+299` altas, `8 897` fallidas, `1 052` omitidas, `0` cierres, `0` pérdidas vs. `regression_passlist.txt` y AC1).
    Mayores ganancias: `block-scope/syntax +90`, `statements/switch +62`, `statements/if +33`, `literals/numeric +23`, `literals/bigint +19`, `statements/let +13`.
    Categorías residuales principales: `uncaught:Error (4 598)`, `async_rejected (969)`, `uncaught:TypeError (920)`, `wrong_negative_error (776)`, `uncaught:SyntaxError (618)`, `syntax_error (529)`, `uncaught:ReferenceError (365)`.
- **AC2 (`--release`, pila de 1 MiB):** `audit_au3` `17/17` y `embedder_safety` `4/4` en verde.
- **AC5 (`TZ=UTC`, `tests/libraries/run_libraries.py`):** **`19/19` en T0** y **`19/19` en T1** coincidiendo con `quickjs-ng v0.19.0` ([libs-utc-t0.json](results/stage2-final/libs-utc-t0.json), [libs-utc-t1.json](results/stage2-final/libs-utc-t1.json)).
- **W3:** `fixed_handles` `5/5`, `fixed_nano_runtime` `3/3`, `fixed_nano_zero_alloc` `4/4`, `profiles` `8/8` y `check-nano-symbols.sh` en salida `0` sobre `stage2-final/nano`.

