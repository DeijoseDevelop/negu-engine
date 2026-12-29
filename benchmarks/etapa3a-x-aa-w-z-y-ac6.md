# Etapa 3A — Paquetes X, AA, W, Z, Y y AC6

Informe consolidado de la Etapa 3A del [plan maestro](../docs/plan-maestro-negu-rendimiento-y-madurez.md)
sobre la base `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` (Linux x86-64,
AMD Ryzen 7 7730U, `rustc 1.97.1`, `scripts/limit-load.sh`/equivalente
`run-limited.sh` de 75 % de un núcleo, nice 15, sin swap y 1 trabajador).

Las cuatro cargas reservadas de `AF1` permanecen selladas y no aparecen en
ninguna tabla ni resumen de este documento.

| Campo | Contenido |
|---|---|
| Identidad | Etapa 3A (`X`, `AA`, `W1–W2`, `Z`, `Y`, `AC6`), base `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` (`dirty=true`), binarios `benchmarks/results/stage3-bins/stage3a-final/{negu,nano,negu-full}`, ADRs propuestos `ADR-0102`..`ADR-0106`. |
| Pregunta | Reducir costes de arrays/ordenación/cadenas (`X`), transiciones IC en `overflow` y paridad Core/Full (`AA`), recorte de tamaño y separación Nano/`FixedNano` (`W`), peephole de `codegen` (`Z`), memoria privada multi-instancia y estabilidad `await` (`Y`), y medir `json-roundtrip`/`plugin-sandbox` (`AC6`) sin regresiones frente a R1 ni Etapa 2. |
| Reproducción | 8 campañas emparejadas `AB/BA` `negu-lab paired --mode bytecode --suite base --pairs 30 --startup-pairs 100 --seed 0x4e45475552330003` (`benchmarks/results/stage3a-final/dirs.tsv`), 3 campañas `AC6` `15` pares semilla `0x4e45475541433601` (`ac6-dirs.tsv`), `profile-sizes.py` (`stage3a-final/profile-sizes.json`) y `check-nano-symbols.sh`. |
| Resultado | Frente a R1 (`30/100`): **Nano `10/10 < 1,0` (`9/10` simultáneas + `startup 0,942×`)**, **Core `10/10` simultáneas**, **Full `10/10` simultáneas**. Frente a Etapa 2 Core: **`8/10 < 1,0`, `4/10` simultáneas, `0` regresiones**. Frente a referencias: **Nano `2/10`** (`string-build 0,008×`, `array-ops 0,632×`), **Core `2/10`** (`array-ops 0,799×`, `object-shapes 0,829×`), **Full `3/10`** (`startup 0,463×`, `array-ops 0,374×`, `app-bundle 0,804×`) y **`10/10` en RSS**. `multi_instance` `100` contextos Core: **`-44,9 %` (`464,60 → 256,20 KiB/ctx`)**. `AC6` Full vs. Hermes: **`2/2` simultáneas**. |
| Corrección | Verificaciones `clippy`, `wasm32-unknown-unknown`, `aot-hooks`, `backends/negu-jit --offline`, `check-nano-symbols.sh` (salida `0`), `1 000 000` suspensiones `await` sin fugas (`71 031 B` idénticos en 4 ventanas), `audit_au1`..`audit_au3`, `embedder_safety`, `gc_rooting_zeal`, `fixed_handles`, `profiles`, `verifier_fuzz`, `compiler_opt_differential` y `AC5` `19/19` UTC en T0/T1. |
| Decisión | Conservar `X`, `AA`, `W1–W2`, `Z`, `Y` (con `AtomTable::flags` O(1) y política de GC predeterminada) y `AC6`; abrir revisión **#3A** antes de iniciar la Etapa 3B (`AC3–AC5`, Test262 y 50 bibliotecas). |

---

## 1. Resumen por paquete y ADRs

- **[ADR-0102](../docs/adr/0102-optimizacion-arrays-ordenacion-y-cadenas.md) (`X`):**
  `Heap::replace_array_from_sorted`, vías rápidas densas `GET_ELEM`/`SET_ELEM`
  habilitadas en Nano T0, concatenación directa de strings en `slow_add`,
  `TimSort` estable con fusión por el lado más corto y dos correcciones de bugs
  preexistentes (`sequence_put` en arrays congelados y `proxy_has` para índices
  canónicos). `array-ops` cayó `~0,55–0,57×` y `-5,8 MiB` de RSS en los tres perfiles.
- **[ADR-0103](../docs/adr/0103-ic-transicion-desbordamiento-y-paridad-full.md) (`AA`):**
  `Heap::set_slot_transition` atómico e `inline_store_overflow_transition`
  redujeron `set_misses` en `deltablue` (`132 778 → 22 080`, `-83,4 %`) y
  `richards` (`2 638 → 466`, `-82,3 %`); `debug_state: Option<Box<DebugContextState>>`
  al final de `VmContext` alineó Core y Full y revirtió la regresión
  `object-shapes 1,048×` de Etapa 2.
- **[ADR-0104](../docs/adr/0104-recorte-tamano-nano-y-ruta-fija.md) (`W1–W2`):**
  Separación de `Nano` dinámico (`stage3-w/nano-phases.jsonl`) y `FixedNano`
  (`stage3-w/fixed_nano_sweep.txt`, 8 cargas no-AF1). Rechazada la fusión
  `dispatch_wide → dispatch_cold` (`+304 B` en `release-size` y `4` regresiones
  por desplazamiento en Zen 3); adoptada la limpieza `dispatch_wide` salida única
  + `compare_sort_vals`/`collapse_runs` + retirada de rama dispersa en
  `replace_array_from_sorted`. Equivalencia `objdump` verificada (`0` diffs en
  `dispatch_until`, `push_call_with_new_target` y `finish_ret_slow`).
- **[ADR-0105](../docs/adr/0105-peephole-codegen-y-auditoria-bytecode.md) (`Z`):**
  Peephole sensible a destinos de salto en `FnBuilder` (`STA/LDA`,
  `STORE_UPVAL/LOAD_UPVAL`, `STORE_CELL/LOAD_CELL` y epílogos muertos
  `LD_UNDEF; RET`, preservando siempre `STORE_GLOBAL; LOAD_GLOBAL` e
  invalidando en `pc()`, `patch_jump()` y `push_exception()`). `verify.rs`
  auditado sin cambios (ya zero-copy sobre `Arc<[u8]>`). `app-bundle` redujo
  `-1 444` instrucciones (`-8,75 %`), `-1 608 B` (`-2,35 %`), `-20,0 %`
  `verify_ns` y `-14,8 %` `install_ns`; en AB/BA sobre runtime fijo `after-z`,
  `deltablue` mejoró `0,971×` Nano / `0,974×` Core y `richards` `0,980×` Nano /
  `0,985×` Core.
- **[ADR-0106](../docs/adr/0106-compactacion-shapes-atomos-y-politica-gc.md) (`Y`):**
  `ShapeTransitions` (`Empty | One | Many`), `DictState` opcional en caja,
  capacidad exacta en `transition_add` y `AtomTable` abierto plano con
  `flags: Vec<u8>` O(1) (tras detectar y corregir con `objdump` el coste de
  `BTreeMap::get` en `is_private_atom`). `multi_instance` (`100` Core):
  `empty` `464,60 → 256,20 KiB/ctx` (`-44,9 %`, arranque `-35,1 %`) y `shared`
  `467,64 → 263,12 KiB/ctx` (`-43,7 %`, arranque `-35,6 %`). Se conserva la
  política GC predeterminada tras comparar contra `adaptive 256 300`.
  `1 000 000` suspensiones `await` (`stage3-y/await_1m.txt`): `71 031 B`,
  `497` objetos, `325` strings y `167` colecciones idénticas en cada ventana de
  `250 000`.

---

## 2. Auditoría emparejada consolidada (`30/100` pares, `bytecode`, `0` inválidos)

### 2.1 Evolución interna frente a `r1-base` y `stage2-final`

| Carga | Nano vs. R1 (`r3a-nano-vs-r1-bc`) | Core vs. R1 (`r3a-core-vs-r1-bc`) | Full vs. R1 (`r3a-full-vs-r1-bc`) | Core vs. S2 (`r3a-core-vs-s2-bc`) |
|---|---:|---:|---:|---:|
| `startup` | `0,942×` (`confirmed_improvement`) | `0,904×` (`confirmed_simultaneous`) | `0,876×` (`confirmed_simultaneous`) | `0,874×` (`confirmed_simultaneous`) |
| `fibonacci` | `0,510×` (`confirmed_simultaneous`) | `0,603×` (`confirmed_simultaneous`) | `0,633×` (`confirmed_simultaneous`) | `1,000×` (`inconclusive`) |
| `arithmetic-loop` | `0,209×` (`confirmed_simultaneous`) | `0,506×` (`confirmed_simultaneous`) | `0,569×` (`confirmed_simultaneous`) | `0,995×` (`inconclusive`) |
| `string-build` | `0,365×` (`confirmed_simultaneous`) | `0,710×` (`confirmed_simultaneous`) | `0,712×` (`confirmed_simultaneous`) | `0,925×` (`confirmed_simultaneous`) |
| `array-ops` | `0,318×` (`confirmed_simultaneous`) | `0,425×` (`confirmed_simultaneous`) | `0,428×` (`confirmed_simultaneous`) | `0,546×` (`confirmed_simultaneous`) |
| `object-shapes` | `0,454×` (`confirmed_simultaneous`) | `0,693×` (`confirmed_simultaneous`) | `0,785×` (`confirmed_simultaneous`) | `0,992×` (`inconclusive`) |
| `closures` | `0,265×` (`confirmed_simultaneous`) | `0,623×` (`confirmed_simultaneous`) | `0,617×` (`confirmed_simultaneous`) | `1,019×` (`inconclusive`) |
| `app-bundle` | `0,865×` (`confirmed_simultaneous`) | `0,922×` (`confirmed_simultaneous`) | `0,922×` (`confirmed_simultaneous`) | `0,918×` (`confirmed_simultaneous`) |
| `richards` | `0,687×` (`confirmed_simultaneous`) | `0,587×` (`confirmed_simultaneous`) | `0,735×` (`confirmed_simultaneous`) | `0,968×` (`inconclusive`) |
| `deltablue` | `0,727×` (`confirmed_simultaneous`) | `0,638×` (`confirmed_simultaneous`) | `0,680×` (`confirmed_simultaneous`) | `0,966×` (`inconclusive`) |
| **Resumen** | **`10/10 < 1,0` · `0` reg.** | **`10/10` sim. · `0` reg.** | **`10/10` sim. · `0` reg.** | **`8/10 < 1,0` · `4` sim. · `0` reg.** |

### 2.2 Comparativa frente a referencias y paridad Full vs. Core

| Carga | Nano / MicroQuickJS | Core / QuickJS-ng | Full / Static Hermes | Full / Core (`r3a-core-vs-full-bc`) |
|---|---:|---:|---:|---:|
| `startup` | `1,550×` (`1,12` vs `0,723 ms`) | `1,549×` (`1,71` vs `1,10 ms`) | **`0,463×`** (`1,98` vs `4,27 ms`, sim.) | `1,011×` (`inconclusive`) |
| `fibonacci` | `2,007×` (`48,12` vs `23,97 ms`) | `1,736×` (`54,80` vs `31,56 ms`) | `2,224×` (`55,36` vs `24,90 ms`) | `0,983×` (`inconclusive`) |
| `arithmetic-loop` | `1,639×` (`403,68` vs `246,37 ms`) | `1,906×` (`443,52` vs `232,68 ms`) | `1,226×` (`472,60` vs `385,33 ms`) | `1,050×` (`confirmed_regression`, en el margen de 5 %) |
| `string-build` | **`0,008×`** (`9,69 ms` vs `1,247 s`, sim.) | `1,415×` (`11,65` vs `8,23 ms`) | `1,225×` (`12,24` vs `9,99 ms`) | `0,955×` (`inconclusive`) |
| `array-ops` | **`0,632×`** (`239,64` vs `379,35 ms`, sim.) | **`0,799×`** (`251,97` vs `315,30 ms`, sim.) | **`0,374×`** (`258,99` vs `692,06 ms`, sim.) | `0,984×` (`inconclusive`) |
| `object-shapes` | `2,125×` (`103,08` vs `48,51 ms`) | **`0,829×`** (`85,63` vs `103,25 ms`, sim.) | `1,916×` (`88,93` vs `46,42 ms`) | `0,994×` (`inconclusive`) |
| `closures` | `2,311×` (`52,79` vs `22,84 ms`) | `2,096×` (`61,42` vs `29,30 ms`) | `1,927×` (`60,26` vs `31,27 ms`) | **`0,950×`** (`confirmed_simultaneous`) |
| `app-bundle` | `2,112×` (`2,42` vs `1,15 ms`) | `1,670×` (`3,07` vs `1,84 ms`) | **`0,804×`** (`3,83` vs `4,77 ms`, sim.) | `1,038×` (`inconclusive`) |
| `richards` | `3,417×` (`849,06` vs `248,51 ms`) | `1,342×` (`581,25` vs `433,14 ms`) | `3,278×` (`597,76` vs `182,35 ms`) | `1,040×` (`confirmed_regression`, `< 5 %`) |
| `deltablue` | `2,580×` (`1,198 s` vs `464,36 ms`) | `1,164×` (`992,35` vs `852,58 ms`) | `2,676×` (`962,86` vs `359,82 ms`) | `0,988×` (`inconclusive`) |
| **Victorias confirmadas (IC 99,5 %)** | **`2/10`** (`4/10` RSS) | **`2/10`** (`2/10` RSS) | **`3/10`** (**`10/10` RSS**) | `6/10 < 1,0` (`1` sim., `2` ≤ 5 %) |

---

## 3. `AC6` — `json-roundtrip` y `plugin-sandbox` (`15` pares, `0` inválidos)

| Pareja | `json-roundtrip` (ratio, RSS) | `plugin-sandbox` (ratio, RSS) | Veredicto |
|---|---|---|---|
| `ac6-nano-mquickjs-bc` (`nano` / `mquickjs`) | `1,377×` (`1,90` vs `1,38 ms`, `3,02` vs `2,06 MiB`) | `1,611×` (`1,49` vs `0,928 ms`, `2,91` vs `1,97 MiB`) | `0/2` |
| `ac6-core-qjs-bc` (`core` / `quickjs-ng`) | `1,497×` (`2,17` vs `1,45 ms`, `4,41` vs `3,39 MiB`) | `1,637×` (`2,06` vs `1,26 ms`, `4,40` vs `3,27 MiB`) | `0/2` |
| `ac6-full-hermes-bc` (`full` / `hermes`) | **`0,604×`** (`2,28` vs `3,77 ms`, `4,48` vs `9,45 MiB`) | **`0,520×`** (`2,03` vs `3,89 ms`, `4,41` vs `9,31 MiB`) | **`2/2 confirmed_simultaneous`** |

Memoria sostenida Core (`memory_gc --with-ac6`, `0` ciclos GC): `json-roundtrip`
`121 725 B` pico (`428 µs`), `plugin-sandbox` `79 757 B` pico (`184 µs`).

---

## 4. Tamaños `release-size` (`benchmarks/results/stage3a-final/profile-sizes.json`)

| Artefacto | R1 (B) | Etapa 2 (B) | Etapa 3A (B) | Δ vs. R1 |
|---|---:|---:|---:|---:|
| `mh/nano` | 748 704 | 766 712 | **777 912** | `+29 208` (`+3,90 %`) |
| `mh/nano-fixed-handles` | — | 766 584 | **777 888** | — |
| `mh/runtime-only` | 1 202 824 | 1 229 008 | **1 240 784** | `+37 960` (`+3,16 %`) |
| `mh/core` | 1 624 208 | 1 660 232 | **1 672 288** | `+48 080` (`+2,96 %`) |
| `mh/full` | 1 626 336 | 1 662 472 | **1 674 688** | `+48 352` (`+2,97 %`) |
| `mh/core-intl` | — | 1 686 632 | **1 698 896** | — |
| `mh/full-intl` | — | 1 688 792 | **1 701 264** | — |
| `mh/core-aot-hooks` | 1 662 280 | 1 700 736 | **1 713 864** | `+51 584` (`+3,10 %`) |
| CLI `negu` (`release-size`) | — | — | **1 821 648** | — |
| CLI `negu-full` (`release-size`) | — | — | **1 875 952** | — |
| `libnegu.so` | — | — | **1 921 024** | — |
| `libnegu.a` | — | — | **33 449 214** | — |

`check-nano-symbols.sh benchmarks/results/stage3-bins/stage3a-final/nano`:
salida `0` (sin símbolos adaptativos ni modernos).

---

## 5. Alcance pendiente y siguiente etapa

- **Metas competitivas aún abiertas:** Nano `2/10` (meta `≥ 6/10`), Core
  `2/10` (meta `≥ 6/10`), Full `3/10` (meta `≥ 7/10`). La ganancia acumulada
  desde R1 (`2×–4,8×` en Nano y `1,4×–2,3×` en Core/Full) acerca la mayoría de
  cargas al rango `1,2×–2,1×`, mientras `richards` y `deltablue` frente a
  MicroQuickJS/Hermes y `AC3–AC5` Test262/bibliotecas quedan para la Etapa 3B
  y la evaluación `AB`/`Performance` (T2) en Etapa 4.
- **Plataformas:** macOS (`Q2`/`Q3`) y validación conjunta de los 6 destinos
  siguen aplazados por disponibilidad de ejecutores.
