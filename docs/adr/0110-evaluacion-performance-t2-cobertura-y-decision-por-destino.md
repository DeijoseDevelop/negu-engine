# ADR-0110: Evaluación de Performance (T2), cobertura útil y decisión por destino

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Contexto del plan:** Etapa 4 (`AB1`–`AB5`) sobre `f42b540` (post-Etapa 3B y `ADR-0109`)
- **Especificación v4.0:** §§05, 07, 10, 11, 13, 19, 21–23

## 1. Contexto

Tras las mejoras del intérprete y T1 en las Etapas 2–3B (`ADR-0098`..`ADR-0108`), la conformidad Test262 (`13 706/16 225` Nano, `29 506/37 148` Core/Full), el corpus de 50 bibliotecas (`AC5`) y las colecciones ordenadas (`ADR-0109`), corresponde reevaluar el piloto experimental T2 (`backends/negu-jit/`, `ADR-0080`..`ADR-0088`) en Linux x86-64 y decidir por destino si procede habilitar una integración opcional de Performance para aplicaciones (`AB5`).

Las cuatro cargas reservadas de `AF1` (`rules-short`, `service-steady`, `host-calls`, `promises-burst`) permanecen selladas y no participan en ninguna medición de este ADR.

## 2. Opciones consideradas

1. **Activar T2 (`Performance`) de forma opcional para aplicaciones en Linux x86-64:** aprovecharía el ahorro medido en hojas aritméticas repetitivas (`77–89 %`), pero no cumple el criterio `AB5` (`>= 15 %` en dos programas repetitivos distintos incluyendo al menos una aplicación real) y dejaría `0 %` de cobertura en `AC6` (`json-roundtrip`, `plugin-sandbox`), `richards`, `fibonacci`, `closures` y `arithmetic-loop`.
2. **Mantener T2 experimental y restringido (`has_jit = false` en Nano, Core y Full), documentando la cobertura real y priorizando las extensiones del emisor/runtime por ahorro potencial:** conserva el aislamiento (`0` deps en `Cargo.lock` raíz, único `unsafe` en `wx_mem.rs`), evita penalizar aplicaciones sin cobertura y fija requisitos verificables para reabrir la puerta `AB5`.
3. **Abandonar definitivamente el piloto T2:** descartaría la infraestructura ya validada (`W^X`, mapas de pila, transición atómica con cuota exacta y ganancias de `64–89 %` en bucles aritméticos repetitivos y multifunción).

## 3. Decisión

Se adopta la **opción 2**:

- **Performance / T2 permanece experimental y desactivado por defecto** (`has_jit = false` en Nano, Core y Full) en los seis destinos.
- No se habilita activación para aplicaciones en Linux x86-64 porque ninguna carga real (`AC6` ni las 10 cargas base no reservadas) alcanza el umbral de `AB5`.
- Se priorizan las extensiones de T2 en el orden cuantificado en la sección 4 (retirada por función y manejo de desbordamiento `i32 → f64` antes de `| 0`, llamadas/recursión, ICs de propiedades/arrays, upvalues/closures y, solo si persiste necesidad medida, evaluación de OSR).
- Las mediciones de Linux x86-64 **no** habilitan ni extrapolan a Linux ARM64, Windows x86-64, Windows ARM64 ni macOS.

## 4. Evidencia

### 4.1 `AB1` y `AB4` — Controles de promoción y amortización (`p-cost-20261229T222947.974917Z`)

Reproducción: `python3 -B benchmarks/experiments/p-cost.py` bajo `run-limited.sh` (75 % de 1 núcleo, nice 15, sin swap, 1 trabajador, `AMD Ryzen 7 7730U`, `rustc 1.97.1`, `30` procesos/modo en `cold-call`, `12` en el resto, `0` divergencias de cuota/salida) y barrido `ab1-promotion-sweep.tsv` (`20` combinaciones, `cold`/`tiny`/`sum`/`mixed` × umbrales `1/8/32/128/512`).

| Carga | Modo | Ahorro % | IC 95 % | Prevista | Cruce confirmado | Cumple criterio |
|---|---|---:|---|---:|---:|---|
| `cold-call` | `off` / `forced` / `auto` | `21,32` / `-1790,32` / `-0,25` | `[11,93, 32,50]` / `[-2271,21, -1494,76]` / `[-48,46, 20,00]` | — | — | no |
| `tiny-calls` | `off` / `forced` / `auto` | `-16,01` / `4,24` / `2,65` | `[-41,12, 7,44]` / `[-15,31, 7,93]` / `[-13,39, 12,13]` | — | — | no |
| `type-switch` | `off` / `forced` / `auto` | `0,39` / `-10,00` / `-2,32` | `[-8,50, 13,81]` / `[-28,48, 16,24]` / `[-12,27, 24,17]` | — | — | no |
| `arithmetic-calls` | `off` | `3,45` | `[-8,95, 13,11]` | — | — | no |
| `arithmetic-calls` | **`forced`** | **`89,43`** | **`[87,99, 90,03]`** | `1` | `1` | **sí** |
| `arithmetic-calls` | **`auto`** | **`77,18`** | **`[73,46, 79,24]`** | `33` | `34` | **sí** |
| `fibonacci` | `off` / `forced` / `auto` | `2,87` / `-7,92` / `-3,35` | `[-19,34, 18,59]` / `[-31,08, 15,79]` / `[-11,57, 3,54]` | — | — | no |
| `app-bundle` | `off` / `forced` / `auto` | `-6,61` / `-1,74` / `-3,09` | `[-21,89, 2,54]` / `[-7,21, -0,14]` / `[-23,31, 3,33]` | — | — | no |
| `arithmetic-loop` | `off` / `forced` / `auto` | `-2,32` / `1,21` / `0,37` | `[-11,40, 4,73]` / `[-5,13, 5,07]` / `[-2,95, 4,75]` | — | — | no |

Comparación con el T1 anterior a Etapas 2–3B (`benchmarks/q-linux-x64.md`, `03ae3cc`): el tiempo total mediano de T1 cayó de `17 253,6 µs` a `11 403,5 µs` (`-33,9 %`) en `arithmetic-calls` y de `1 127,2 ms` a `487,3 ms` (`-56,8 %`) en `arithmetic-loop`. En `arithmetic-calls`, el modo `forced` bajó a `1 230,5 µs` y `auto` a `2 593,4 µs` con `5 104 B` contabilizados (`0` salidas). Ninguna otra carga del conjunto `p-cost` acreditó amortización.

### 4.2 `AB2` — Elegibilidad MIR, cuota útil y ensayo multifunción (`ab2-coverage.txt`)

Reproducción: `cargo run --release --offline --manifest-path backends/negu-jit/Cargo.toml --example ab2_coverage`.

| Grupo | Carga | Fns elegibles / total | % estático | Cuota entrada host (%) | Motivos de exclusión principales |
|---|---|---:|---:|---:|---|
| `AC6` | `json-roundtrip` | `0 / 1` | `0,0 %` | `0,0 %` | `DECL_GLOBAL (0x4b):1` |
| `AC6` | `plugin-sandbox` | `0 / 3` | `0,0 %` | `0,0 %` | `has_exception_handlers:1`, `has_upvalues:1`, `MAKE_CELL (0x50):1` |
| base | `startup` | `0 / 1` | `0,0 %` | `0,0 %` | `DECL_GLOBAL:1` |
| base | `fibonacci` | `0 / 2` | `0,0 %` | `0,0 %` | `LOAD_GLOBAL (0x0e):1`, `DECL_GLOBAL:1` |
| base | `arithmetic-loop` | `0 / 1` | `0,0 %` | `0,0 %` | `DECL_GLOBAL:1` |
| base | `string-build` | `0 / 1` | `0,0 %` | `0,0 %` | `DECL_GLOBAL:1` |
| base | `array-ops` | `1 / 2` | `50,0 %` | `0,0 %` | `DECL_GLOBAL:1` (hoja invocada desde JS, no desde host) |
| base | `object-shapes` | `0 / 1` | `0,0 %` | `0,0 %` | `DECL_GLOBAL:1` |
| base | `closures` | `0 / 3` | `0,0 %` | `0,0 %` | `has_upvalues:1`, `DECL_GLOBAL:1`, `MAKE_CELL:1` |
| base | `app-bundle` | `80 / 641` | `12,5 %` | `0,0 %` | `has_upvalues:400`, `GET_PROP (0x32):80`, `MAKE_CELL:80`, `DECL_GLOBAL:1` |
| base | `richards` | `0 / 39` | `0,0 %` | `0,0 %` | `LD_THIS (0x0a):30`, `unsupported_constant:6`, `LOAD_GLOBAL:1`, `GET_PROP:1`, `DECL_GLOBAL:1` |
| base | `deltablue` | `7 / 76` | `9,2 %` | `0,0 %` | `LD_THIS:47`, `LOAD_GLOBAL:15`, `GET_PROP:4`, `SET_PROP (0x33):1`, `MAKE_CLOSURE (0x60):1`, `DECL_GLOBAL:1` |
| promoción | `cold-call` / `tiny-calls` / `arithmetic-calls` | `1 / 2` | `50,0 %` | `100,0 %` | `DECL_GLOBAL:1` |
| promoción | `type-switch` | `1 / 2` | `50,0 %` | `62,5 %` | `DECL_GLOBAL:1` (`480/768` llamadas numéricas) |

**Ensayo multifunción bajo presupuestos `ADR-0080`** (`256` fns, `2 MiB` código, `4 MiB` metadatos; `15` rondas emparejadas, `128` llamadas por función, `0` divergencias de `checksum` y cuota):

- **`stable-i32` (`sumRange + xorMix` acotado con `& 65535`):** `t1` `16 484,3 µs`, `off` `15 337,5 µs` (`+0,41 %`, IC 95 % `[-3,99 %, +6,34 %]`), **`forced`** `2 204,2 µs` (**`+85,59 %` `[+85,23 %, +86,73 %]`**, `256` entradas, `0` deopts, `2` fns, `8 192 B` código, `1 824 B` metadatos, `65,6 µs` publicación), **`auto`** `5 515,3 µs` (**`+64,29 %` `[+63,72 %, +67,83 %]`**, `192` entradas, `0` deopts, `2` fns, `79,7 µs` publicación).
- **`overflow-retire-all` (`sumRange + mixHash` con `((h << 5) - h + i) | 0`):** `t1` `15 528,9 µs`, `off` `15 718,7 µs` (`-0,51 %`), **`forced`** `15 651,1 µs` (`-1,01 %`, `4` entradas, `2` deopts, `0` fns activas), **`auto`** `15 619,6 µs` (`-0,44 %`, `4` entradas, `2` deopts, `0` fns activas). Hallazgo: el desbordamiento `i32` previo a `| 0` dispara `jo -> Deopt` y `JitEngine::retire_all()` arrastra y retira también a `sumRange`, eliminando todo el ahorro multifunción.

### 4.3 `AB3` — Transiciones y aislamiento sobre `f42b540`

- `backends/negu-jit`: `fmt`, `clippy --all-targets --offline -D warnings`, pruebas unitarias (`4/4`), `pilot_m` (`9/9`, incluyendo el nuevo `multi_function_promotion_respects_budgets_deopt_gc_and_retirement`), `platform` (`1/1`), `negu-jit-mir` (`3/3`), `promotion` (`3/3`).
- `transition -- --include-ignored` (`benchmarks/results/stage4-ab/ab3-transition-f42b540.log`, `benchmarks/results/o5-1798588851340692122/`): **`7/7` OK**, incluidas las `11` imágenes diferenciales con salida, efectos y cuota idénticos entre T0, T1, T2 forzado, AOT LLVM y AOT Cranelift.

### 4.4 Ranking de extensiones T2 por ahorro potencial

1. **Retirada por función y manejo de desbordamiento `i32` / `| 0` en el baseline:** evita que una función inestable anule el ahorro de hojas vecinas sanas (diferencia observada: `+64,29 %` vs. `-0,44 %`).
2. **Despacho JS → T2 y llamadas/recursión (`LOAD_GLOBAL` + `CALL`):** hoy `array-ops` (`50 %` estático), `app-bundle` (`12,5 %`) y `deltablue` (`9,2 %`) obtienen `0,0 %` de ejecución nativa desde el nivel superior JS; además desbloquea `fibonacci`.
3. **ICs de propiedades/arrays (`LD_THIS`, `GET_PROP`, `SET_PROP`):** concentra la exclusión de `richards` (`30` `LD_THIS`) y `deltablue` (`47` `LD_THIS`, `15` `LOAD_GLOBAL`, `4` `GET_PROP`, `1` `SET_PROP`).
4. **Closures/upvalues (`has_upvalues`, `MAKE_CELL`, `MAKE_CLOSURE`):** desbloquea `400/641` funciones en `app-bundle` y `plugin-sandbox`.
5. **OSR / bucles de nivel superior (`DECL_GLOBAL`):** necesario únicamente para bucles únicos largos como `arithmetic-loop`, `object-shapes` y `string-build` (evaluado aparte en `ADR-0112`).

### 4.5 `AB5` — Decisión por destino

| Destino | Evidencia | Estado `AB5` |
|---|---|---|
| Linux x86-64 | Fresca post-3B (`f42b540`/`98ec1e7`): `p-cost-20261229T222947.974917Z`, `ab2-coverage.txt`, `ab3-transition-f42b540.log` | **Restringido/experimental** (`has_jit = false` en Nano/Core/Full; solo hojas aritméticas acreditadas) |
| Linux ARM64 | Ficha histórica `benchmarks/q-linux-arm64.md` / `docs/performance.md` (`ee074c3`: `arithmetic-calls auto +69,85 %`, `tiny-calls +8,66 %`) | **Restringido/experimental** (sin re-ejecutar post-3B en hardware ARM64) |
| Windows x86-64 | Ficha histórica `benchmarks/q-windows-x64.md` / `docs/performance.md` (`387edf6`: `arithmetic-calls auto +81,35 %`, `type-switch +6,50 %` regresión) | **Restringido/experimental** (sin re-ejecutar post-3B en hardware MSVC) |
| Windows ARM64 | Ficha histórica `benchmarks/q-windows-arm64.md` / `docs/performance.md` (`387edf6`: `arithmetic-calls auto +73,25 %`) | **Restringido/experimental** (sin re-ejecutar post-3B en hardware ARM64) |
| macOS ARM64 | Sin ejecutor nativo verificado | **Aplazado** |
| macOS x86-64 | Sin ejecutor nativo verificado | **Aplazado** |

## 5. Consecuencias

- **Conservación de invariantes:** Nano, Core y Full mantienen `has_jit = false`, cero dependencias externas en el `Cargo.lock` raíz y cero cambios de `.nbc`/ABI C.
- **Hoja de ruta clara:** antes de reabrir `AB5` para aplicaciones en un destino concreto deberán existir retirada selectiva por función, invocación JS→T2 (o cobertura de `GET_PROP`/`LD_THIS`/closures) y `>= 15 %` de ahorro mediano total confirmado en al menos dos programas repetitivos distintos incluyendo una aplicación real.
