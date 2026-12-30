# Certificación comparativa por perfil (`AF1`–`AF4`)

Informe final de la Etapa 5 del [plan maestro](../docs/plan-maestro-negu-rendimiento-y-madurez.md)
sobre el candidato congelado `e6958cc29220149aec1be1d8b21db835611dc97b` (`dirty=true` únicamente por los 4 documentos excluidos de Git),
sin modificaciones de código fuente desde `e6958cc` (`ADR-0112`).

| Campo | Contenido |
|---|---|
| Identidad | Etapa 5 (`AF1`–`AF4`), commit congelado `e6958cc29220149aec1be1d8b21db835611dc97b`, manifiesto `benchmarks/results/stage5-af/manifest.json`, `ADR-0113` (propuesto). |
| Pregunta | Validar los perfiles Nano, Core, Full y Performance con las 4 cargas reservadas de `AF1`, dos sesiones emparejadas sobre las 10 cargas base y el conjunto de uso embebido/AOT (`AF3`), emitiendo un dictamen reproducible por perfil y plataforma (`AF4`). |
| Reproducción | `negu-lab paired` AB/BA (`benchmarks/results/stage5-af/dirs.tsv`, 24 corridas), `profile-sizes.py` (`NEGU_SKIP_OPT=1`), `check-nano-symbols.sh`, `phase_bench`, `multi_instance`, ABI C 1.2 + heredada 1.0/1.1, SDKs C/C++17/Python 3/Go, `verify-package.sh`, pruebas release de seguridad/herramientas y `negu-aot` LLVM vs. Cranelift (`benchmarks/results/stage5-af/af3/`). |
| Resultado | **vs. R1 (10 base, S1):** Nano `10/10` sim., Core `10/10` sim., Full `10/10` IC 95 % (`9/10` sim.). **vs. referencias (ambas sesiones S1∧S2 sim.):** Nano/mquickjs `2/10` base y `0/3` reservadas; Core/QuickJS-ng `2/10` base (`bc` y `src`) y `0/4` reservadas; Core/Boa `10/10` (`src`); Full/Static Hermes `3/10` base (`bc` y `src`) y `4/4` reservadas (`10/10` y `4/4` RSS menores). **AOT:** `8/8` cargas `100 %` nativas (`fallback=0`, paridad exacta). |
| Corrección | `0` pares inválidos en las 23 corridas válidas (`af-nano-xs-src` registra `0/10` válidas porque Nano no incluye compilador de fuente); rechazo limpio de Nano en `promises-burst.js` (`ReferenceError: Promise is not defined`); `check-nano-symbols.sh` salida `0`; ABI/SDKs/paquete/seguridad/AOT `100 %` en verde. |
| Decisión | Mantener Nano/Core/Full con `has_jit = false`, conservar Performance experimental y restringido (`AB5` no superada), mantener *mark-and-sweep* y aplazar Fase 8 (`ADR-0112`); macOS ARM64/x86-64 permanece **aplazado**. |

## Entorno, referencias y artefactos congelados

- **Fecha UTC del manifiesto:** `20261230T010820.602783Z` · **Zona horaria:** `-05 -0500`
- **Host:** `Linux-7.0.0-56-generic-x86_64-with-glibc2.43` · **CPU:** `AMD Ryzen 7 7730U with Radeon Graphics` (`16` hilos lógicos)
- **Toolchains:** `rustc 1.97.1 (8bab26f4f 2026-07-14)` · `clang version 21.0.0 (https://github.com/swiftlang/llvm-project.git 903b9faaae5c43ecc9b7e33f8db9c94c7429374a)` · `gcc (Ubuntu 15.2.0-16ubuntu1) 15.2.0` · `go version go1.26.6 linux/amd64` · `Python 3.14.4`
- **Cuota de ejecución:** `userspace run-limited.sh (CARGO_BUILD_JOBS=1, RUST_TEST_THREADS=1, RAYON_NUM_THREADS=1, MAKEFLAGS=-j1, NEGU_LAB_JOBS=1, nice -n 15, flock, RAM>=4GiB & >=20%, 2x3s CPU<=70%)` (equivalente en espacio de usuario de `scripts/limit-load.sh`; no comparar tiempos brutos con otras cuotas).
- **Revisiones fijadas (`benchmarks/engines.toml`):** `quickjs-ng v0.19.0`, `hermes 2d3084618ed93f82db11d22562c094a76ca9f007` (Static Hermes, `HERMES_ENABLE_INTL=OFF`), `mquickjs 7dbcb772e3370951dda120de9ce38a749b5ca6eb` (`--memory-limit 64M`), `boa v0.22`, `xs 5ecb509b60e88d3313044f8f2c725e4d14c06b88`.

| Artefacto (`target/release` congelado) | Bytes | SHA-256 |
|---|---:|---|
| `benchmarks/results/stage5-bins/af-final/negu` | 3 336 504 | `e41797c93535001c076fbf27e53d862418cb8b273b957df628299c6eaf172b4e` |
| `benchmarks/results/stage5-bins/af-final/nano` | 1 314 464 | `0dfd80c0a3bca2043cebbc1c65d28b18f7da50af30d490d28a3ff15a2b17f81b` |
| `benchmarks/results/stage5-bins/af-final/negu-full` | 3 458 816 | `d54b74bcf955f0d364df41606996c151b53c1cdb49b67194d8318ed857b65a44` |
| `target/release/libnegu.so` | 3 144 384 | `6d0a06394569d71ab9822ea45bfc78adb5eb1e59626ab32ebbb72b80dbf5bf2e` |
| `target/release/libnegu.a` | 28 456 464 | `21a67336bc8f0fb6607c6db342b74a0b852f3f70df728c7d5a1a1f3a759c97bb` |

- `bash benchmarks/experiments/check-nano-symbols.sh benchmarks/results/stage5-bins/af-final/nano`: **salida `0`** (binario `--release` sin `strip`).

## 1. Validación con cargas reservadas (`AF1`)

Las cuatro cargas `rules-short`, `service-steady`, `host-calls` y `promises-burst` se mantuvieron selladas desde `R1` hasta congelar `e6958cc`.
En Nano (`promises-burst.js`) se registró el rechazo explícito esperado (fuera del denominador de Nano, sin acreditar):
- `Error: "Error al ejecutar en Nano: UncaughtException { name: \"ReferenceError\", message: \"Promise is not defined\", stack: \"  at <script> (:4:5)\\n\" }" | EXIT_CODE=1` (`benchmarks/results/stage5-af/nano-promises-burst.log`).

### Sesión 1 (`0x4e45475541460301`, 30 pares AB/BA)

**`af-held-s1-nano-mquickjs-bc`** — `benchmarks/results/20261230T013243Z_paired_af-held-s1-nano-mquickjs-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 1.08 ms | 1.87 ms | 1.733× | [1.620, 1.819] | [1.581, 1.845] | 139.8 µs · 1.30 ms · 1.33 ms | 209.8 µs · 2.23 ms · 2.54 ms | 1.93 MiB / 2.91 MiB | `confirmed_regression` |
| `host-calls` | 30/0 | 936.2 µs | 1.53 ms | 1.639× | [1.517, 1.755] | [1.466, 1.810] | 171.1 µs · 1.16 ms · 1.18 ms | 217.7 µs · 1.74 ms · 1.93 ms | 1.93 MiB / 2.90 MiB | `confirmed_regression` |
| `service-steady` | 30/0 | 1.13 ms | 1.70 ms | 1.505× | [1.401, 1.596] | [1.364, 1.638] | 194.3 µs · 1.42 ms · 1.51 ms | 191.3 µs · 2.00 ms · 2.19 ms | 1.93 MiB / 2.90 MiB | `confirmed_regression` |

**`af-held-s1-nano-vs-r1-bc`** — `benchmarks/results/20261230T013252Z_paired_af-held-s1-nano-vs-r1-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 1.94 ms | 1.51 ms | 0.779× | [0.712, 0.896] | [0.672, 0.955] | 398.9 µs · 2.80 ms · 3.05 ms | 381.4 µs · 2.33 ms · 2.59 ms | 3.07 MiB / 2.92 MiB | `confirmed_simultaneous` |
| `host-calls` | 30/0 | 1.70 ms | 1.55 ms | 0.908× | [0.787, 0.992] | [0.763, 1.036] | 298.1 µs · 2.37 ms · 2.56 ms | 397.8 µs · 2.01 ms · 2.07 ms | 2.95 MiB / 2.90 MiB | `confirmed_improvement` |
| `service-steady` | 30/0 | 2.36 ms | 1.76 ms | 0.748× | [0.658, 0.855] | [0.620, 0.903] | 578.2 µs · 3.14 ms · 3.50 ms | 569.6 µs · 2.47 ms · 2.56 ms | 3.09 MiB / 2.91 MiB | `confirmed_simultaneous` |

**`af-held-s1-core-qjs-bc`** — `benchmarks/results/20261230T013300Z_paired_af-held-s1-core-qjs-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 1.61 ms | 2.50 ms | 1.554× | [1.353, 1.729] | [1.255, 1.800] | 557.8 µs · 2.27 ms · 3.07 ms | 581.3 µs · 3.79 ms · 4.00 ms | 3.17 MiB / 4.40 MiB | `confirmed_regression` |
| `host-calls` | 30/0 | 1.77 ms | 2.91 ms | 1.644× | [1.526, 1.793] | [1.450, 1.849] | 463.4 µs · 2.57 ms · 3.09 ms | 614.8 µs · 4.23 ms · 4.62 ms | 3.17 MiB / 4.27 MiB | `confirmed_regression` |
| `promises-burst` | 30/0 | 1.66 ms | 2.58 ms | 1.553× | [1.479, 1.689] | [1.425, 1.721] | 218.9 µs · 2.26 ms · 2.43 ms | 480.4 µs · 3.26 ms · 3.68 ms | 3.29 MiB / 4.58 MiB | `confirmed_regression` |
| `service-steady` | 30/0 | 1.32 ms | 2.12 ms | 1.601× | [1.500, 1.693] | [1.464, 1.728] | 136.4 µs · 1.66 ms · 1.76 ms | 270.0 µs · 2.77 ms · 2.94 ms | 3.16 MiB / 4.43 MiB | `confirmed_regression` |

**`af-held-s1-core-vs-r1-bc`** — `benchmarks/results/20261230T013309Z_paired_af-held-s1-core-vs-r1-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 2.96 ms | 2.64 ms | 0.893× | [0.796, 1.029] | [0.766, 1.088] | 627.5 µs · 3.76 ms · 4.12 ms | 674.1 µs · 3.80 ms · 5.08 ms | 4.74 MiB / 4.33 MiB | `inconclusive` |
| `host-calls` | 30/0 | 2.53 ms | 2.32 ms | 0.920× | [0.802, 1.052] | [0.768, 1.127] | 611.8 µs · 4.49 ms · 8.10 ms | 782.7 µs · 3.33 ms · 7.91 ms | 4.61 MiB / 4.28 MiB | `inconclusive` |
| `promises-burst` | 30/0 | 3.03 ms | 2.65 ms | 0.874× | [0.792, 1.018] | [0.763, 1.068] | 529.7 µs · 4.24 ms · 4.39 ms | 838.4 µs · 3.67 ms · 4.04 ms | 4.83 MiB / 4.59 MiB | `inconclusive` |
| `service-steady` | 30/0 | 3.16 ms | 2.60 ms | 0.823× | [0.754, 0.907] | [0.723, 0.947] | 749.3 µs · 3.98 ms · 4.64 ms | 408.1 µs · 3.30 ms · 3.90 ms | 4.74 MiB / 4.41 MiB | `confirmed_simultaneous` |

**`af-held-s1-full-hermes-bc`** — `benchmarks/results/20261230T013319Z_paired_af-held-s1-full-hermes-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 4.15 ms | 2.33 ms | 0.560× | [0.544, 0.577] | [0.535, 0.588] | 430.5 µs · 4.91 ms · 5.12 ms | 263.4 µs · 2.75 ms · 2.80 ms | 9.46 MiB / 4.46 MiB | `confirmed_simultaneous` |
| `host-calls` | 30/0 | 4.22 ms | 2.18 ms | 0.516× | [0.479, 0.551] | [0.455, 0.567] | 464.0 µs · 4.65 ms · 4.70 ms | 330.7 µs · 2.52 ms · 2.96 ms | 9.42 MiB / 4.37 MiB | `confirmed_simultaneous` |
| `promises-burst` | 30/0 | 4.24 ms | 2.50 ms | 0.591× | [0.549, 0.633] | [0.526, 0.650] | 634.5 µs · 5.20 ms · 5.42 ms | 405.9 µs · 3.19 ms · 3.46 ms | 9.54 MiB / 4.71 MiB | `confirmed_simultaneous` |
| `service-steady` | 30/0 | 4.21 ms | 2.23 ms | 0.529× | [0.491, 0.570] | [0.479, 0.620] | 656.4 µs · 5.01 ms · 5.14 ms | 458.5 µs · 2.90 ms · 3.05 ms | 9.42 MiB / 4.52 MiB | `confirmed_simultaneous` |

**`af-held-s1-core-vs-full-bc`** — `benchmarks/results/20261230T013328Z_paired_af-held-s1-core-vs-full-bc` (semilla `0x4e45475541460301`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 2.19 ms | 2.20 ms | 1.003× | [0.937, 1.072] | [0.906, 1.107] | 260.7 µs · 2.40 ms · 2.44 ms | 277.9 µs · 2.47 ms · 2.61 ms | 4.40 MiB / 4.51 MiB | `inconclusive` |
| `host-calls` | 30/0 | 2.13 ms | 2.01 ms | 0.943× | [0.881, 1.042] | [0.867, 1.103] | 351.2 µs · 3.08 ms · 10.56 ms | 392.4 µs · 2.57 ms · 2.77 ms | 4.31 MiB / 4.37 MiB | `inconclusive` |
| `promises-burst` | 30/0 | 2.67 ms | 2.64 ms | 0.987× | [0.928, 1.060] | [0.892, 1.101] | 414.0 µs · 3.19 ms · 3.22 ms | 387.4 µs · 3.35 ms · 3.63 ms | 4.62 MiB / 4.67 MiB | `inconclusive` |
| `service-steady` | 30/0 | 2.42 ms | 2.35 ms | 0.970× | [0.918, 1.046] | [0.899, 1.072] | 415.3 µs · 3.27 ms · 3.43 ms | 157.0 µs · 2.77 ms · 2.84 ms | 4.37 MiB / 4.46 MiB | `inconclusive` |

### Sesión 2 — confirmación (`0x4e45475541460302`, 30 pares AB/BA)

**`af-held-s2-nano-mquickjs-bc`** — `benchmarks/results/20261230T015752Z_paired_af-held-s2-nano-mquickjs-bc` (semilla `0x4e45475541460302`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 1.13 ms | 1.91 ms | 1.695× | [1.450, 1.909] | [1.323, 1.981] | 411.0 µs · 1.49 ms · 1.50 ms | 484.0 µs · 2.54 ms · 2.79 ms | 1.96 MiB / 2.95 MiB | `confirmed_regression` |
| `host-calls` | 30/0 | 1.00 ms | 1.56 ms | 1.557× | [1.403, 1.750] | [1.305, 1.853] | 245.7 µs · 1.37 ms · 1.45 ms | 385.0 µs · 2.32 ms · 2.42 ms | 1.96 MiB / 2.95 MiB | `confirmed_regression` |
| `service-steady` | 30/0 | 1.24 ms | 1.81 ms | 1.457× | [1.343, 1.626] | [1.296, 1.714] | 334.6 µs · 1.68 ms · 1.74 ms | 312.9 µs · 2.29 ms · 2.40 ms | 1.96 MiB / 2.94 MiB | `confirmed_regression` |

**`af-held-s2-core-qjs-bc`** — `benchmarks/results/20261230T015800Z_paired_af-held-s2-core-qjs-bc` (semilla `0x4e45475541460302`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 1.57 ms | 2.43 ms | 1.544× | [1.433, 1.674] | [1.365, 1.738] | 402.9 µs · 1.88 ms · 2.03 ms | 485.8 µs · 3.05 ms · 3.36 ms | 3.23 MiB / 4.47 MiB | `confirmed_regression` |
| `host-calls` | 30/0 | 1.43 ms | 2.42 ms | 1.695× | [1.550, 1.847] | [1.493, 1.909] | 177.1 µs · 1.76 ms · 1.93 ms | 450.1 µs · 2.98 ms · 3.06 ms | 3.25 MiB / 4.40 MiB | `confirmed_regression` |
| `promises-burst` | 30/0 | 1.85 ms | 2.59 ms | 1.395× | [1.289, 1.510] | [1.234, 1.568] | 389.7 µs · 2.24 ms · 2.29 ms | 557.8 µs · 3.14 ms · 3.28 ms | 3.38 MiB / 4.66 MiB | `confirmed_regression` |
| `service-steady` | 30/0 | 1.65 ms | 2.74 ms | 1.668× | [1.459, 1.813] | [1.375, 1.859] | 337.6 µs · 2.07 ms · 2.12 ms | 479.8 µs · 3.30 ms · 3.49 ms | 3.26 MiB / 4.43 MiB | `confirmed_regression` |

**`af-held-s2-full-hermes-bc`** — `benchmarks/results/20261230T015809Z_paired_af-held-s2-full-hermes-bc` (semilla `0x4e45475541460302`, modo `bytecode`, suite `extended`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `rules-short` | 30/0 | 4.90 ms | 2.55 ms | 0.521× | [0.478, 0.562] | [0.460, 0.576] | 613.7 µs · 6.18 ms · 6.30 ms | 416.9 µs · 3.08 ms · 3.33 ms | 9.55 MiB / 4.58 MiB | `confirmed_simultaneous` |
| `host-calls` | 30/0 | 4.66 ms | 2.44 ms | 0.523× | [0.495, 0.554] | [0.472, 0.566] | 400.0 µs · 5.14 ms · 5.66 ms | 439.9 µs · 2.79 ms · 2.97 ms | 9.52 MiB / 4.46 MiB | `confirmed_simultaneous` |
| `promises-burst` | 30/0 | 4.81 ms | 2.75 ms | 0.571× | [0.550, 0.593] | [0.538, 0.603] | 362.3 µs · 5.45 ms · 5.87 ms | 277.5 µs · 3.16 ms · 3.34 ms | 9.62 MiB / 4.75 MiB | `confirmed_simultaneous` |
| `service-steady` | 30/0 | 4.91 ms | 2.63 ms | 0.535× | [0.515, 0.554] | [0.507, 0.564] | 552.2 µs · 5.54 ms · 5.83 ms | 198.2 µs · 3.06 ms · 3.22 ms | 9.49 MiB / 4.57 MiB | `confirmed_simultaneous` |

## 2. Auditoría comparativa por perfil (`AF2`)

### 2.1 Resumen de victorias descriptivas y confirmadas en ambas sesiones (S1 ∧ S2)

| Comparación (bytecode) | Descriptivas (ratio < 1 en S1 ∧ S2) | Confirmadas simultáneas S1 ∧ S2 (IC 99,5 %) | Regresiones confirmadas S1 ∧ S2 | Peor cociente (S1 / S2) |
|---|---:|---|---|---|
| Nano vs. MicroQuickJS (10 base) | 2/10 | **2/10** (`string-build`, `array-ops`) | 8/10 (`startup`, `fibonacci`, `arithmetic-loop`, `object-shapes`, `closures`, `app-bundle`, `richards`, `deltablue`) | `richards` 3.259× / `richards` 3.281× |
| Core vs. QuickJS-ng (10 base) | 2/10 | **2/10** (`array-ops`, `object-shapes`) | 8/10 (`startup`, `fibonacci`, `arithmetic-loop`, `string-build`, `closures`, `app-bundle`, `richards`, `deltablue`) | `closures` 2.287× / `closures` 2.303× |
| Full vs. Static Hermes (10 base) | 3/10 | **3/10** (`startup`, `array-ops`, `app-bundle`) | 7/10 (`fibonacci`, `arithmetic-loop`, `string-build`, `object-shapes`, `closures`, `richards`, `deltablue`) | `richards` 3.578× / `richards` 3.693× |
| Full vs. Core (10 base) | 4/10 | **1/10** (`closures`) | 1/10 (`richards`) | `richards` 1.069× / `richards` 1.054× |
| Nano vs. MicroQuickJS (3 reservadas) | 0/3 | **0/3** (ninguna) | 3/3 (`rules-short`, `host-calls`, `service-steady`) | `rules-short` 1.733× / `rules-short` 1.695× |
| Core vs. QuickJS-ng (4 reservadas) | 0/4 | **0/4** (ninguna) | 4/4 (`rules-short`, `host-calls`, `promises-burst`, `service-steady`) | `host-calls` 1.644× / `host-calls` 1.695× |
| Full vs. Static Hermes (4 reservadas) | 4/4 | **4/4** (`rules-short`, `host-calls`, `promises-burst`, `service-steady`) | 0/4 (ninguna) | `promises-burst` 0.591× / `promises-burst` 0.571× |

### 2.2 Las 10 cargas base precompiladas — Sesión 1 (`0x4e45475541460101`) y Sesión 2 (`0x4e45475541460201`)

**`af-s1-nano-mquickjs-bc`** — `benchmarks/results/20261230T010841Z_paired_af-s1-nano-mquickjs-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 747.6 µs | 1.14 ms | 1.527× | [1.485, 1.581] | [1.429, 1.601] | 87.5 µs · 1.01 ms · 1.12 ms | 232.8 µs · 1.49 ms · 1.69 ms | 1.93 MiB / 2.91 MiB | `confirmed_regression` |
| `fibonacci` | 30/0 | 24.41 ms | 49.15 ms | 2.014× | [1.980, 2.054] | [1.960, 2.068] | 1.47 ms · 28.29 ms · 30.55 ms | 1.26 ms · 51.39 ms · 51.46 ms | 1.89 MiB / 2.91 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 247.83 ms | 401.78 ms | 1.621× | [1.595, 1.643] | [1.580, 1.650] | 9.32 ms · 269.56 ms · 273.29 ms | 17.54 ms · 428.87 ms · 482.76 ms | 1.93 MiB / 2.91 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 1.282 s | 9.70 ms | 0.008× | [0.007, 0.008] | [0.007, 0.008] | 32.62 ms · 1.340 s · 1.372 s | 631.0 µs · 11.06 ms · 11.29 ms | 65.72 MiB / 6.63 MiB | `confirmed_simultaneous` |
| `array-ops` | 30/0 | 373.05 ms | 233.73 ms | 0.627× | [0.619, 0.633] | [0.618, 0.637] | 10.08 ms · 379.22 ms · 381.11 ms | 4.43 ms · 243.10 ms · 273.31 ms | 25.43 MiB / 10.49 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 49.53 ms | 101.58 ms | 2.051× | [2.029, 2.085] | [2.010, 2.103] | 2.51 ms · 52.75 ms · 53.84 ms | 1.60 ms · 104.58 ms · 105.58 ms | 32.55 MiB / 20.40 MiB | `confirmed_regression` |
| `closures` | 30/0 | 22.22 ms | 53.38 ms | 2.402× | [2.348, 2.473] | [2.333, 2.486] | 1.34 ms · 23.75 ms · 24.59 ms | 1.29 ms · 55.71 ms · 56.35 ms | 2.05 MiB / 3.28 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 1.19 ms | 2.36 ms | 1.981× | [1.888, 2.101] | [1.853, 2.153] | 144.5 µs · 1.43 ms · 1.48 ms | 168.9 µs · 2.69 ms · 2.80 ms | 2.16 MiB / 3.38 MiB | `confirmed_regression` |
| `richards` | 30/0 | 246.21 ms | 802.45 ms | 3.259× | [3.233, 3.328] | [3.218, 3.351] | 2.29 ms · 247.49 ms · 248.75 ms | 32.65 ms · 844.15 ms · 851.78 ms | 2.79 MiB / 3.15 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 460.42 ms | 1.181 s | 2.565× | [2.524, 2.595] | [2.506, 2.604] | 10.75 ms · 528.33 ms · 558.11 ms | 42.36 ms · 1.289 s · 1.336 s | 50.96 MiB / 4.17 MiB | `confirmed_regression` |

**`af-s2-nano-mquickjs-bc`** — `benchmarks/results/20261230T014635Z_paired_af-s2-nano-mquickjs-bc` (semilla `0x4e45475541460201`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 898.6 µs | 1.32 ms | 1.474× | [1.418, 1.553] | [1.395, 1.579] | 154.8 µs · 1.22 ms · 1.38 ms | 281.3 µs · 1.85 ms · 1.94 ms | 1.96 MiB / 2.94 MiB | `confirmed_regression` |
| `fibonacci` | 30/0 | 24.38 ms | 48.55 ms | 1.991× | [1.941, 2.032] | [1.925, 2.049] | 1.51 ms · 26.48 ms · 28.15 ms | 1.31 ms · 51.89 ms · 56.57 ms | 1.96 MiB / 2.95 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 259.95 ms | 414.46 ms | 1.594× | [1.556, 1.646] | [1.535, 1.683] | 24.78 ms · 293.99 ms · 311.47 ms | 32.70 ms · 450.35 ms · 455.27 ms | 1.96 MiB / 2.94 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 1.420 s | 10.23 ms | 0.007× | [0.007, 0.007] | [0.007, 0.007] | 49.73 ms · 1.500 s · 1.528 s | 757.1 µs · 11.13 ms · 11.45 ms | 65.83 MiB / 6.66 MiB | `confirmed_simultaneous` |
| `array-ops` | 30/0 | 419.48 ms | 239.72 ms | 0.571× | [0.560, 0.590] | [0.552, 0.599] | 32.06 ms · 498.59 ms · 530.70 ms | 10.96 ms · 265.44 ms · 269.42 ms | 25.58 MiB / 10.45 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 58.74 ms | 110.93 ms | 1.889× | [1.763, 1.953] | [1.717, 1.996] | 7.86 ms · 67.45 ms · 69.74 ms | 16.70 ms · 165.31 ms · 181.34 ms | 32.58 MiB / 20.43 MiB | `confirmed_regression` |
| `closures` | 30/0 | 23.83 ms | 57.61 ms | 2.417× | [2.322, 2.522] | [2.274, 2.581] | 2.03 ms · 26.19 ms · 26.49 ms | 6.61 ms · 65.90 ms · 67.08 ms | 2.08 MiB / 3.30 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 1.53 ms | 3.09 ms | 2.026× | [1.903, 2.153] | [1.836, 2.200] | 280.0 µs · 1.87 ms · 2.02 ms | 413.2 µs · 3.85 ms · 4.20 ms | 2.21 MiB / 3.43 MiB | `confirmed_regression` |
| `richards` | 30/0 | 254.95 ms | 836.43 ms | 3.281× | [3.186, 3.383] | [3.168, 3.464] | 10.50 ms · 289.37 ms · 306.94 ms | 75.56 ms · 914.30 ms · 924.24 ms | 2.83 MiB / 3.20 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 480.84 ms | 1.229 s | 2.557× | [2.499, 2.604] | [2.479, 2.633] | 31.69 ms · 515.54 ms · 520.13 ms | 75.26 ms · 1.353 s · 1.376 s | 51.08 MiB / 4.23 MiB | `confirmed_regression` |

**`af-s1-core-qjs-bc`** — `benchmarks/results/20261230T011144Z_paired_af-s1-core-qjs-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 1.16 ms | 1.85 ms | 1.597× | [1.546, 1.686] | [1.519, 1.709] | 300.5 µs · 1.66 ms · 1.83 ms | 378.3 µs · 2.58 ms · 2.81 ms | 3.14 MiB / 4.22 MiB | `confirmed_regression` |
| `fibonacci` | 30/0 | 31.65 ms | 58.65 ms | 1.853× | [1.800, 1.907] | [1.780, 1.953] | 1.81 ms · 43.04 ms · 46.59 ms | 5.43 ms · 66.90 ms · 72.30 ms | 3.06 MiB / 4.19 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 232.84 ms | 476.43 ms | 2.046× | [2.007, 2.088] | [1.990, 2.116] | 14.88 ms · 243.97 ms · 248.34 ms | 5.80 ms · 516.00 ms · 564.18 ms | 3.13 MiB / 4.16 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 7.55 ms | 11.26 ms | 1.491× | [1.461, 1.509] | [1.446, 1.521] | 371.3 µs · 8.45 ms · 9.15 ms | 566.0 µs · 12.24 ms · 13.02 ms | 3.64 MiB / 7.87 MiB | `confirmed_regression` |
| `array-ops` | 30/0 | 324.05 ms | 265.39 ms | 0.819× | [0.797, 0.841] | [0.781, 0.851] | 21.80 ms · 368.73 ms · 381.84 ms | 16.64 ms · 304.00 ms · 329.36 ms | 25.98 MiB / 11.78 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 105.19 ms | 91.94 ms | 0.874× | [0.858, 0.905] | [0.849, 0.923] | 9.32 ms · 130.12 ms · 137.15 ms | 3.99 ms · 104.95 ms · 123.94 ms | 32.34 MiB / 21.78 MiB | `confirmed_simultaneous` |
| `closures` | 30/0 | 29.07 ms | 66.49 ms | 2.287× | [2.245, 2.322] | [2.223, 2.338] | 1.43 ms · 31.52 ms · 40.19 ms | 2.35 ms · 69.92 ms · 87.31 ms | 3.40 MiB / 4.64 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 1.75 ms | 3.01 ms | 1.717× | [1.618, 1.779] | [1.578, 1.816] | 239.0 µs · 2.17 ms · 2.26 ms | 229.1 µs · 3.33 ms · 3.46 ms | 3.54 MiB / 4.88 MiB | `confirmed_regression` |
| `richards` | 30/0 | 430.78 ms | 590.37 ms | 1.370× | [1.341, 1.390] | [1.333, 1.405] | 6.96 ms · 472.78 ms · 493.01 ms | 29.88 ms · 677.03 ms · 705.12 ms | 3.26 MiB / 4.69 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 894.72 ms | 1.071 s | 1.197× | [1.177, 1.221] | [1.169, 1.241] | 25.02 ms · 968.17 ms · 1.044 s | 70.22 ms · 1.217 s · 1.234 s | 3.48 MiB / 5.76 MiB | `confirmed_regression` |

**`af-s2-core-qjs-bc`** — `benchmarks/results/20261230T014949Z_paired_af-s2-core-qjs-bc` (semilla `0x4e45475541460201`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 1.27 ms | 2.00 ms | 1.573× | [1.492, 1.668] | [1.454, 1.701] | 223.6 µs · 1.62 ms · 1.72 ms | 475.0 µs · 2.64 ms · 2.86 ms | 3.27 MiB / 4.26 MiB | `confirmed_regression` |
| `fibonacci` | 30/0 | 31.77 ms | 58.39 ms | 1.838× | [1.799, 1.884] | [1.781, 1.906] | 1.83 ms · 33.92 ms · 34.16 ms | 3.09 ms · 62.90 ms · 65.28 ms | 3.15 MiB / 4.27 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 227.54 ms | 480.93 ms | 2.114× | [2.082, 2.161] | [2.065, 2.178] | 11.12 ms · 239.71 ms · 244.30 ms | 12.25 ms · 499.47 ms · 545.22 ms | 3.25 MiB / 4.22 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 8.35 ms | 12.65 ms | 1.514× | [1.384, 1.579] | [1.348, 1.609] | 1.14 ms · 9.93 ms · 10.19 ms | 1.38 ms · 14.14 ms · 14.24 ms | 3.66 MiB / 7.90 MiB | `confirmed_regression` |
| `array-ops` | 30/0 | 317.50 ms | 260.53 ms | 0.821× | [0.814, 0.827] | [0.812, 0.831] | 4.73 ms · 331.00 ms · 333.79 ms | 4.53 ms · 270.96 ms · 274.20 ms | 26.06 MiB / 11.83 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 108.70 ms | 91.07 ms | 0.838× | [0.810, 0.864] | [0.802, 0.878] | 10.05 ms · 120.26 ms · 120.91 ms | 3.06 ms · 94.42 ms · 139.17 ms | 32.53 MiB / 21.93 MiB | `confirmed_simultaneous` |
| `closures` | 30/0 | 28.79 ms | 66.28 ms | 2.303× | [2.265, 2.344] | [2.247, 2.351] | 1.15 ms · 31.69 ms · 33.34 ms | 1.61 ms · 70.52 ms · 72.08 ms | 3.50 MiB / 4.69 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 2.13 ms | 3.50 ms | 1.643× | [1.512, 1.773] | [1.457, 1.826] | 422.7 µs · 2.70 ms · 2.73 ms | 408.6 µs · 4.28 ms · 4.37 ms | 3.65 MiB / 4.98 MiB | `confirmed_regression` |
| `richards` | 30/0 | 446.54 ms | 598.14 ms | 1.340× | [1.311, 1.388] | [1.299, 1.413] | 25.85 ms · 502.00 ms · 535.27 ms | 41.27 ms · 667.22 ms · 671.59 ms | 3.25 MiB / 4.69 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 890.10 ms | 1.098 s | 1.234× | [1.205, 1.277] | [1.190, 1.297] | 68.75 ms · 942.02 ms · 958.25 ms | 95.87 ms · 1.213 s · 1.224 s | 3.54 MiB / 5.78 MiB | `confirmed_regression` |

**`af-s1-full-hermes-bc`** — `benchmarks/results/20261230T011421Z_paired_af-s1-full-hermes-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 4.23 ms | 2.16 ms | 0.509× | [0.496, 0.523] | [0.491, 0.528] | 502.3 µs · 4.98 ms · 5.28 ms | 215.4 µs · 2.51 ms · 2.54 ms | 10.43 MiB / 4.24 MiB | `confirmed_simultaneous` |
| `fibonacci` | 30/0 | 26.05 ms | 60.32 ms | 2.315× | [2.244, 2.373] | [2.220, 2.437] | 2.00 ms · 27.64 ms · 27.83 ms | 3.08 ms · 66.61 ms · 68.96 ms | 10.42 MiB / 4.26 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 387.79 ms | 508.82 ms | 1.312× | [1.281, 1.374] | [1.270, 1.388] | 10.20 ms · 410.08 ms · 419.92 ms | 42.11 ms · 556.56 ms · 569.59 ms | 10.48 MiB / 4.20 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 9.39 ms | 12.37 ms | 1.317× | [1.269, 1.377] | [1.238, 1.427] | 822.1 µs · 10.33 ms · 10.74 ms | 1.08 ms · 14.37 ms · 14.64 ms | 12.99 MiB / 7.97 MiB | `confirmed_regression` |
| `array-ops` | 30/0 | 727.28 ms | 280.28 ms | 0.385× | [0.376, 0.397] | [0.374, 0.400] | 27.51 ms · 852.27 ms · 858.29 ms | 19.80 ms · 343.14 ms · 368.84 ms | 19.20 MiB / 12.07 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 50.51 ms | 103.72 ms | 2.053× | [1.946, 2.152] | [1.927, 2.188] | 5.33 ms · 68.05 ms · 74.16 ms | 12.74 ms · 126.55 ms · 139.08 ms | 32.49 MiB / 21.89 MiB | `confirmed_regression` |
| `closures` | 30/0 | 38.27 ms | 78.48 ms | 2.051× | [2.008, 2.142] | [1.982, 2.179] | 2.76 ms · 40.93 ms · 58.74 ms | 6.12 ms · 129.08 ms · 152.26 ms | 10.61 MiB / 4.83 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 4.87 ms | 3.99 ms | 0.819× | [0.788, 0.842] | [0.777, 0.852] | 362.2 µs · 5.60 ms · 5.69 ms | 291.7 µs · 4.39 ms · 4.54 ms | 10.47 MiB / 5.03 MiB | `confirmed_simultaneous` |
| `richards` | 30/0 | 188.54 ms | 674.60 ms | 3.578× | [3.417, 3.735] | [3.386, 3.769] | 10.49 ms · 208.89 ms · 222.39 ms | 73.30 ms · 772.93 ms · 860.59 ms | 10.57 MiB / 4.76 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 375.47 ms | 1.086 s | 2.892× | [2.832, 2.962] | [2.776, 3.010] | 23.36 ms · 408.27 ms · 426.98 ms | 61.99 ms · 1.197 s · 1.220 s | 14.76 MiB / 5.87 MiB | `confirmed_regression` |

**`af-s2-full-hermes-bc`** — `benchmarks/results/20261230T015226Z_paired_af-s2-full-hermes-bc` (semilla `0x4e45475541460201`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 4.94 ms | 2.27 ms | 0.459× | [0.443, 0.475] | [0.437, 0.482] | 679.8 µs · 5.90 ms · 6.15 ms | 373.8 µs · 2.77 ms · 2.94 ms | 9.47 MiB / 4.27 MiB | `confirmed_simultaneous` |
| `fibonacci` | 30/0 | 29.36 ms | 67.86 ms | 2.311× | [2.222, 2.433] | [2.197, 2.510] | 2.04 ms · 34.78 ms · 34.96 ms | 8.89 ms · 81.40 ms · 88.24 ms | 9.54 MiB / 4.32 MiB | `confirmed_regression` |
| `arithmetic-loop` | 30/0 | 421.55 ms | 555.36 ms | 1.317× | [1.303, 1.345] | [1.295, 1.366] | 7.97 ms · 431.86 ms · 432.30 ms | 29.44 ms · 599.12 ms · 609.36 ms | 9.53 MiB / 4.20 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 10.88 ms | 13.60 ms | 1.250× | [1.205, 1.300] | [1.191, 1.325] | 1.18 ms · 11.93 ms · 11.95 ms | 1.13 ms · 14.72 ms · 15.21 ms | 12.10 MiB / 8.08 MiB | `confirmed_regression` |
| `array-ops` | 30/0 | 676.69 ms | 261.17 ms | 0.386× | [0.381, 0.392] | [0.379, 0.396] | 21.25 ms · 771.69 ms · 792.20 ms | 11.30 ms · 297.23 ms · 303.25 ms | 18.23 MiB / 12.04 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 56.03 ms | 107.29 ms | 1.915× | [1.851, 2.030] | [1.789, 2.079] | 8.81 ms · 63.64 ms · 67.36 ms | 14.54 ms · 130.91 ms · 136.49 ms | 31.60 MiB / 22.00 MiB | `confirmed_regression` |
| `closures` | 30/0 | 35.08 ms | 70.54 ms | 2.011× | [1.944, 2.060] | [1.909, 2.109] | 2.70 ms · 39.26 ms · 42.36 ms | 4.92 ms · 79.79 ms · 83.62 ms | 9.59 MiB / 4.84 MiB | `confirmed_regression` |
| `app-bundle` | 30/0 | 5.17 ms | 3.76 ms | 0.728× | [0.692, 0.786] | [0.664, 0.809] | 1.17 ms · 6.83 ms · 7.60 ms | 542.7 µs · 4.57 ms · 4.76 ms | 9.52 MiB / 5.12 MiB | `confirmed_simultaneous` |
| `richards` | 30/0 | 172.64 ms | 637.61 ms | 3.693× | [3.547, 3.786] | [3.460, 3.876] | 17.24 ms · 198.27 ms · 199.48 ms | 63.08 ms · 707.33 ms · 720.26 ms | 9.77 MiB / 4.85 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 352.14 ms | 983.36 ms | 2.792× | [2.746, 2.866] | [2.734, 2.894] | 12.52 ms · 362.47 ms · 366.10 ms | 38.33 ms · 1.071 s · 1.190 s | 13.86 MiB / 5.91 MiB | `confirmed_regression` |

**`af-s1-core-vs-full-bc`** — `benchmarks/results/20261230T011658Z_paired_af-s1-core-vs-full-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 2.34 ms | 2.28 ms | 0.973× | [0.955, 0.999] | [0.944, 1.010] | 282.9 µs · 2.63 ms · 3.79 ms | 284.9 µs · 2.67 ms · 2.89 ms | 4.21 MiB / 4.22 MiB | `inconclusive` |
| `fibonacci` | 30/0 | 66.31 ms | 66.33 ms | 1.000× | [0.951, 1.028] | [0.932, 1.043] | 7.74 ms · 77.52 ms · 79.85 ms | 7.17 ms · 75.94 ms · 77.16 ms | 4.22 MiB / 4.25 MiB | `inconclusive` |
| `arithmetic-loop` | 30/0 | 513.98 ms | 533.72 ms | 1.038× | [1.020, 1.054] | [1.013, 1.059] | 12.20 ms · 534.51 ms · 550.05 ms | 19.46 ms · 552.77 ms · 572.70 ms | 4.17 MiB / 4.17 MiB | `confirmed_regression` |
| `string-build` | 30/0 | 13.68 ms | 13.01 ms | 0.951× | [0.929, 1.015] | [0.915, 1.040] | 1.23 ms · 17.91 ms · 18.62 ms | 1.69 ms · 15.83 ms · 20.24 ms | 7.84 MiB / 8.01 MiB | `inconclusive` |
| `array-ops` | 30/0 | 282.51 ms | 279.59 ms | 0.990× | [0.971, 1.004] | [0.963, 1.011] | 11.64 ms · 290.94 ms · 293.82 ms | 14.17 ms · 294.24 ms · 298.21 ms | 11.82 MiB / 12.04 MiB | `inconclusive` |
| `object-shapes` | 30/0 | 102.45 ms | 97.84 ms | 0.955× | [0.936, 0.994] | [0.926, 1.004] | 7.08 ms · 110.22 ms · 114.88 ms | 5.45 ms · 105.66 ms · 110.31 ms | 21.83 MiB / 21.94 MiB | `inconclusive` |
| `closures` | 30/0 | 72.13 ms | 66.44 ms | 0.921× | [0.899, 0.948] | [0.889, 0.957] | 5.87 ms · 79.14 ms · 79.82 ms | 3.72 ms · 74.31 ms · 82.68 ms | 4.65 MiB / 4.79 MiB | `confirmed_simultaneous` |
| `app-bundle` | 30/0 | 4.26 ms | 4.45 ms | 1.043× | [0.943, 1.092] | [0.905, 1.121] | 986.4 µs · 5.41 ms · 5.78 ms | 683.5 µs · 5.42 ms · 5.66 ms | 4.88 MiB / 5.03 MiB | `inconclusive` |
| `richards` | 30/0 | 627.01 ms | 670.21 ms | 1.069× | [1.032, 1.094] | [1.024, 1.111] | 23.37 ms · 698.40 ms · 701.86 ms | 45.32 ms · 733.28 ms · 743.41 ms | 4.62 MiB / 4.86 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 1.073 s | 1.075 s | 1.002× | [0.982, 1.030] | [0.964, 1.044] | 60.29 ms · 1.136 s · 1.154 s | 51.00 ms · 1.153 s · 1.202 s | 5.77 MiB / 5.89 MiB | `inconclusive` |

**`af-s2-core-vs-full-bc`** — `benchmarks/results/20261230T015457Z_paired_af-s2-core-vs-full-bc` (semilla `0x4e45475541460201`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | Base IQR · p95 · p99 | Cand IQR · p95 · p99 | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|---|---|
| `startup` | 100/0 | 1.98 ms | 2.01 ms | 1.014× | [0.987, 1.057] | [0.967, 1.067] | 276.4 µs · 2.59 ms · 2.97 ms | 252.5 µs · 2.56 ms · 3.03 ms | 4.25 MiB / 4.25 MiB | `inconclusive` |
| `fibonacci` | 30/0 | 56.73 ms | 56.35 ms | 0.993× | [0.978, 1.006] | [0.974, 1.014] | 1.68 ms · 66.18 ms · 69.70 ms | 2.37 ms · 66.09 ms · 69.63 ms | 4.31 MiB / 4.32 MiB | `inconclusive` |
| `arithmetic-loop` | 30/0 | 469.42 ms | 478.83 ms | 1.020× | [1.011, 1.056] | [1.009, 1.070] | 4.27 ms · 497.99 ms · 514.70 ms | 29.39 ms · 519.13 ms · 521.97 ms | 4.24 MiB / 4.23 MiB | `inconclusive` |
| `string-build` | 30/0 | 12.48 ms | 12.33 ms | 0.988× | [0.935, 1.033] | [0.915, 1.048] | 1.06 ms · 13.80 ms · 14.17 ms | 1.38 ms · 13.88 ms · 14.84 ms | 7.96 MiB / 8.09 MiB | `inconclusive` |
| `array-ops` | 30/0 | 260.56 ms | 260.06 ms | 0.998× | [0.983, 1.030] | [0.973, 1.048] | 10.89 ms · 295.56 ms · 317.46 ms | 20.57 ms · 314.31 ms · 383.75 ms | 11.80 MiB / 12.12 MiB | `inconclusive` |
| `object-shapes` | 30/0 | 99.04 ms | 98.05 ms | 0.990× | [0.937, 1.029] | [0.929, 1.054] | 7.93 ms · 110.53 ms · 110.88 ms | 8.74 ms · 118.01 ms · 118.78 ms | 21.84 MiB / 21.97 MiB | `inconclusive` |
| `closures` | 30/0 | 70.28 ms | 65.95 ms | 0.938× | [0.883, 0.982] | [0.856, 1.000] | 9.31 ms · 81.04 ms · 87.02 ms | 8.71 ms · 80.54 ms · 82.33 ms | 4.70 MiB / 4.84 MiB | `confirmed_simultaneous` |
| `app-bundle` | 30/0 | 3.72 ms | 3.76 ms | 1.011× | [0.950, 1.043] | [0.914, 1.056] | 530.0 µs · 4.47 ms · 5.08 ms | 361.5 µs · 4.17 ms · 4.45 ms | 4.96 MiB / 5.12 MiB | `inconclusive` |
| `richards` | 30/0 | 619.33 ms | 653.01 ms | 1.054× | [1.031, 1.100] | [1.020, 1.119] | 36.91 ms · 650.38 ms · 680.00 ms | 53.43 ms · 732.62 ms · 785.11 ms | 4.71 MiB / 4.88 MiB | `confirmed_regression` |
| `deltablue` | 30/0 | 991.66 ms | 999.50 ms | 1.008× | [0.982, 1.034] | [0.969, 1.054] | 55.75 ms · 1.110 s · 1.162 s | 87.30 ms · 1.126 s · 1.194 s | 5.73 MiB / 5.92 MiB | `inconclusive` |

### 2.3 Evolución acumulada frente a R1 (`stage2-bins/r1-base`, 10 cargas base, Sesión 1)

**`af-s1-nano-vs-r1-bc`** — `benchmarks/results/20261230T012001Z_paired_af-s1-nano-vs-r1-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 100/0 | 1.55 ms | 1.43 ms | 0.919× | [0.886, 0.953] | [0.872, 0.971] | 2.94 MiB / 2.91 MiB | `confirmed_simultaneous` |
| `fibonacci` | 30/0 | 108.26 ms | 55.26 ms | 0.510× | [0.491, 0.524] | [0.485, 0.532] | 2.94 MiB / 2.92 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 30/0 | 2.253 s | 455.99 ms | 0.202× | [0.187, 0.211] | [0.183, 0.219] | 2.91 MiB / 2.91 MiB | `confirmed_simultaneous` |
| `string-build` | 30/0 | 32.34 ms | 11.46 ms | 0.354× | [0.340, 0.371] | [0.334, 0.383] | 6.66 MiB / 6.58 MiB | `confirmed_simultaneous` |
| `array-ops` | 30/0 | 783.95 ms | 252.40 ms | 0.322× | [0.312, 0.338] | [0.307, 0.343] | 16.28 MiB / 10.45 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 239.40 ms | 109.38 ms | 0.457× | [0.445, 0.463] | [0.440, 0.464] | 20.50 MiB / 20.40 MiB | `confirmed_simultaneous` |
| `closures` | 30/0 | 207.71 ms | 56.93 ms | 0.274× | [0.269, 0.278] | [0.264, 0.281] | 3.39 MiB / 3.27 MiB | `confirmed_simultaneous` |
| `app-bundle` | 30/0 | 3.82 ms | 3.11 ms | 0.813× | [0.751, 0.904] | [0.730, 0.927] | 3.52 MiB / 3.40 MiB | `confirmed_simultaneous` |
| `richards` | 30/0 | 1.236 s | 817.37 ms | 0.662× | [0.642, 0.716] | [0.634, 0.735] | 3.28 MiB / 3.16 MiB | `confirmed_simultaneous` |
| `deltablue` | 30/0 | 1.633 s | 1.167 s | 0.714× | [0.709, 0.731] | [0.707, 0.740] | 4.38 MiB / 4.16 MiB | `confirmed_simultaneous` |

**`af-s1-core-vs-r1-bc`** — `benchmarks/results/20261230T012514Z_paired_af-s1-core-vs-r1-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 100/0 | 2.55 ms | 2.40 ms | 0.940× | [0.890, 0.976] | [0.872, 0.989] | 4.63 MiB / 4.20 MiB | `confirmed_simultaneous` |
| `fibonacci` | 30/0 | 107.83 ms | 67.39 ms | 0.625× | [0.610, 0.647] | [0.601, 0.657] | 4.64 MiB / 4.25 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 30/0 | 866.05 ms | 474.47 ms | 0.548× | [0.544, 0.552] | [0.543, 0.553] | 4.65 MiB / 4.16 MiB | `confirmed_simultaneous` |
| `string-build` | 30/0 | 17.37 ms | 12.49 ms | 0.719× | [0.690, 0.778] | [0.665, 0.801] | 8.33 MiB / 7.88 MiB | `confirmed_simultaneous` |
| `array-ops` | 30/0 | 620.33 ms | 275.89 ms | 0.445× | [0.420, 0.467] | [0.408, 0.477] | 17.96 MiB / 11.80 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 148.94 ms | 114.01 ms | 0.765× | [0.739, 0.782] | [0.728, 0.792] | 22.22 MiB / 21.75 MiB | `confirmed_simultaneous` |
| `closures` | 30/0 | 99.39 ms | 67.17 ms | 0.676× | [0.664, 0.700] | [0.658, 0.718] | 5.12 MiB / 4.64 MiB | `confirmed_simultaneous` |
| `app-bundle` | 30/0 | 3.63 ms | 3.27 ms | 0.900× | [0.803, 0.959] | [0.775, 0.979] | 5.27 MiB / 4.91 MiB | `confirmed_simultaneous` |
| `richards` | 30/0 | 925.65 ms | 579.88 ms | 0.626× | [0.619, 0.639] | [0.617, 0.650] | 5.02 MiB / 4.69 MiB | `confirmed_simultaneous` |
| `deltablue` | 30/0 | 1.493 s | 994.80 ms | 0.666× | [0.650, 0.677] | [0.644, 0.683] | 6.01 MiB / 5.72 MiB | `confirmed_simultaneous` |

**`af-s1-full-vs-r1-bc`** — `benchmarks/results/20261230T012902Z_paired_af-s1-full-vs-r1-bc` (semilla `0x4e45475541460101`, modo `bytecode`, suite `base`, pares `30` / startup `100`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 100/0 | 2.28 ms | 2.04 ms | 0.895× | [0.856, 0.924] | [0.839, 0.945] | 4.83 MiB / 4.16 MiB | `confirmed_simultaneous` |
| `fibonacci` | 30/0 | 83.87 ms | 57.36 ms | 0.684× | [0.674, 0.709] | [0.666, 0.724] | 4.85 MiB / 4.26 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 30/0 | 816.40 ms | 506.36 ms | 0.620× | [0.597, 0.637] | [0.592, 0.656] | 4.85 MiB / 4.23 MiB | `confirmed_simultaneous` |
| `string-build` | 30/0 | 17.56 ms | 13.06 ms | 0.744× | [0.708, 0.777] | [0.683, 0.792] | 8.49 MiB / 7.99 MiB | `confirmed_simultaneous` |
| `array-ops` | 30/0 | 610.86 ms | 275.73 ms | 0.451× | [0.422, 0.473] | [0.410, 0.487] | 18.23 MiB / 11.89 MiB | `confirmed_simultaneous` |
| `object-shapes` | 30/0 | 111.87 ms | 91.53 ms | 0.818× | [0.778, 0.848] | [0.759, 0.855] | 22.46 MiB / 21.91 MiB | `confirmed_simultaneous` |
| `closures` | 30/0 | 98.43 ms | 63.71 ms | 0.647× | [0.632, 0.659] | [0.628, 0.668] | 5.28 MiB / 4.78 MiB | `confirmed_simultaneous` |
| `app-bundle` | 30/0 | 4.21 ms | 3.82 ms | 0.906× | [0.774, 0.984] | [0.739, 1.058] | 5.46 MiB / 5.03 MiB | `confirmed_improvement` |
| `richards` | 30/0 | 830.98 ms | 615.84 ms | 0.741× | [0.700, 0.777] | [0.685, 0.793] | 5.23 MiB / 4.81 MiB | `confirmed_simultaneous` |
| `deltablue` | 30/0 | 1.407 s | 1.031 s | 0.733× | [0.704, 0.746] | [0.698, 0.762] | 6.21 MiB / 5.85 MiB | `confirmed_simultaneous` |

### 2.4 Modo fuente (`0x4e45475541460102`, 15 pares / 50 startup)

Nota: `af-nano-xs-src` registra `0/10` válidas (`cand_failed`) porque el binario Nano ejecuta exclusivamente `.nbc` precompilado sin compilador embebido.

**`af-core-qjs-src`** — `benchmarks/results/20261230T013352Z_paired_af-core-qjs-src` (semilla `0x4e45475541460102`, modo `source`, suite `base`, pares `15` / startup `50`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 50/0 | 1.58 ms | 2.16 ms | 1.365× | [1.275, 1.500] | [1.240, 1.552] | 3.36 MiB / 4.87 MiB | `confirmed_regression` |
| `fibonacci` | 15/0 | 31.12 ms | 55.78 ms | 1.792× | [1.673, 1.881] | [1.670, 1.924] | 3.42 MiB / 4.99 MiB | `confirmed_regression` |
| `arithmetic-loop` | 15/0 | 225.71 ms | 471.43 ms | 2.089× | [2.022, 2.175] | [2.010, 2.183] | 3.38 MiB / 4.94 MiB | `confirmed_regression` |
| `string-build` | 15/0 | 7.88 ms | 12.20 ms | 1.548× | [1.454, 1.564] | [1.446, 1.578] | 3.73 MiB / 8.66 MiB | `confirmed_regression` |
| `array-ops` | 15/0 | 308.41 ms | 255.57 ms | 0.829× | [0.819, 0.841] | [0.813, 0.848] | 26.18 MiB / 12.50 MiB | `confirmed_simultaneous` |
| `object-shapes` | 15/0 | 111.10 ms | 93.07 ms | 0.838× | [0.820, 0.872] | [0.805, 0.886] | 32.54 MiB / 22.54 MiB | `confirmed_simultaneous` |
| `closures` | 15/0 | 30.96 ms | 68.63 ms | 2.217× | [2.135, 2.258] | [2.100, 2.296] | 3.64 MiB / 5.36 MiB | `confirmed_regression` |
| `app-bundle` | 15/0 | 7.45 ms | 10.00 ms | 1.343× | [1.226, 1.410] | [1.171, 1.420] | 4.11 MiB / 8.52 MiB | `confirmed_regression` |
| `richards` | 15/0 | 417.50 ms | 572.03 ms | 1.370× | [1.352, 1.387] | [1.332, 1.416] | 3.49 MiB / 5.67 MiB | `confirmed_regression` |
| `deltablue` | 15/0 | 793.26 ms | 978.36 ms | 1.233× | [1.216, 1.244] | [1.213, 1.246] | 3.76 MiB / 6.57 MiB | `confirmed_regression` |

**`af-core-boa-src`** — `benchmarks/results/20261230T013513Z_paired_af-core-boa-src` (semilla `0x4e45475541460102`, modo `source`, suite `base`, pares `15` / startup `50`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 50/0 | 5.12 ms | 2.14 ms | 0.419× | [0.402, 0.434] | [0.395, 0.443] | 19.38 MiB / 4.88 MiB | `confirmed_simultaneous` |
| `fibonacci` | 15/0 | 174.50 ms | 56.44 ms | 0.323× | [0.313, 0.329] | [0.309, 0.330] | 19.27 MiB / 4.93 MiB | `confirmed_simultaneous` |
| `arithmetic-loop` | 15/0 | 7.688 s | 473.94 ms | 0.062× | [0.060, 0.062] | [0.059, 0.062] | 18.88 MiB / 4.93 MiB | `confirmed_simultaneous` |
| `string-build` | 15/0 | 288.66 ms | 12.30 ms | 0.043× | [0.041, 0.043] | [0.041, 0.044] | 19.47 MiB / 8.61 MiB | `confirmed_simultaneous` |
| `array-ops` | 15/0 | 1.495 s | 256.53 ms | 0.172× | [0.170, 0.173] | [0.170, 0.173] | 29.64 MiB / 12.48 MiB | `confirmed_simultaneous` |
| `object-shapes` | 15/0 | 551.66 ms | 90.12 ms | 0.163× | [0.162, 0.166] | [0.161, 0.168] | 52.55 MiB / 22.44 MiB | `confirmed_simultaneous` |
| `closures` | 15/0 | 562.80 ms | 66.34 ms | 0.118× | [0.116, 0.120] | [0.115, 0.121] | 19.46 MiB / 5.38 MiB | `confirmed_simultaneous` |
| `app-bundle` | 15/0 | 20.26 ms | 9.69 ms | 0.478× | [0.462, 0.501] | [0.454, 0.510] | 22.30 MiB / 8.51 MiB | `confirmed_simultaneous` |
| `richards` | 15/0 | 1.661 s | 601.62 ms | 0.362× | [0.343, 0.367] | [0.335, 0.376] | 19.52 MiB / 5.67 MiB | `confirmed_simultaneous` |
| `deltablue` | 15/0 | 3.672 s | 1.005 s | 0.274× | [0.268, 0.277] | [0.266, 0.283] | 20.61 MiB / 6.52 MiB | `confirmed_simultaneous` |

**`af-full-hermes-src`** — `benchmarks/results/20261230T014024Z_paired_af-full-hermes-src` (semilla `0x4e45475541460102`, modo `source`, suite `base`, pares `15` / startup `50`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 50/0 | 5.64 ms | 2.31 ms | 0.410× | [0.371, 0.442] | [0.359, 0.459] | 11.53 MiB / 4.87 MiB | `confirmed_simultaneous` |
| `fibonacci` | 15/0 | 25.29 ms | 55.99 ms | 2.214× | [2.097, 2.271] | [2.056, 2.322] | 11.51 MiB / 4.95 MiB | `confirmed_regression` |
| `arithmetic-loop` | 15/0 | 398.51 ms | 527.86 ms | 1.325× | [1.280, 1.378] | [1.272, 1.398] | 11.70 MiB / 4.93 MiB | `confirmed_regression` |
| `string-build` | 15/0 | 11.74 ms | 13.62 ms | 1.160× | [1.100, 1.216] | [1.046, 1.256] | 14.34 MiB / 8.66 MiB | `confirmed_regression` |
| `array-ops` | 15/0 | 732.08 ms | 282.22 ms | 0.386× | [0.365, 0.398] | [0.361, 0.401] | 20.48 MiB / 12.65 MiB | `confirmed_simultaneous` |
| `object-shapes` | 15/0 | 46.70 ms | 93.17 ms | 1.995× | [1.917, 2.059] | [1.752, 2.118] | 33.76 MiB / 22.61 MiB | `confirmed_regression` |
| `closures` | 15/0 | 33.57 ms | 65.27 ms | 1.944× | [1.910, 2.044] | [1.760, 2.100] | 11.93 MiB / 5.54 MiB | `confirmed_regression` |
| `app-bundle` | 15/0 | 38.68 ms | 10.79 ms | 0.279× | [0.269, 0.289] | [0.263, 0.306] | 17.01 MiB / 8.65 MiB | `confirmed_simultaneous` |
| `richards` | 15/0 | 191.46 ms | 644.53 ms | 3.366× | [3.238, 3.627] | [3.153, 3.785] | 12.34 MiB / 5.72 MiB | `confirmed_regression` |
| `deltablue` | 15/0 | 357.86 ms | 1.022 s | 2.856× | [2.728, 2.976] | [2.651, 3.050] | 16.95 MiB / 6.71 MiB | `confirmed_regression` |

**`af-nano-xs-src`** — `benchmarks/results/20261230T014146Z_paired_af-nano-xs-src` (semilla `0x4e45475541460102`, modo `source`, suite `base`, pares `15` / startup `50`):

| Carga | Vál/Inv | Base med. | Cand med. | Ratio | IC 95 % | IC 99,5 % | RSS base / cand | Veredicto |
|---|---:|---:|---:|---:|---|---|---|---|
| `startup` | 0/50 | — | — | — | — | — | — | `invalid` (cand_failed:50) |
| `fibonacci` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `arithmetic-loop` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `string-build` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `array-ops` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `object-shapes` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `closures` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `app-bundle` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `richards` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |
| `deltablue` | 0/15 | — | — | — | — | — | — | `invalid` (cand_failed:15) |

### 2.5 Trabajo sostenido en proceso vs. proceso frío (`phase_bench`, 10 iteraciones)

Nota: `deltablue` informa `same_instance_ok=false` en los tres perfiles porque re-ejecutar el script en el mismo ámbito global sin reiniciar provoca colisión de estado/declaraciones de nivel superior.

| Carga | Perfil/Tier | Compilar+cod. | Verificar | Instalar | 1.ª resp. | Régimen | `poll_jobs` | Misma inst. | Heap live / peak (B) | RSS / `Private_Dirty` |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `startup` | nano/t0 | 70.6 µs | 2.0 µs | 110.8 µs | 14.1 µs | 1.2 µs | 0 ns | 321 ns | 28 171 / 28 171 | 4.84 MiB / 320 KiB |
| `startup` | core/t1 | 100.5 µs | 1.6 µs | 397.5 µs | 20.5 µs | 2.1 µs | 65 ns | 391 ns | 71 537 / 71 537 | 5.07 MiB / 508 KiB |
| `startup` | full/t1 | 100.5 µs | 1.7 µs | 381.3 µs | 31.9 µs | 2.5 µs | 95 ns | 371 ns | 71 537 / 71 537 | 5.06 MiB / 2888 KiB |
| `closures` | nano/t0 | 172.2 µs | 3.8 µs | 145.7 µs | 50.53 ms | 50.53 ms | 0 ns | 52.28 ms | 436 554 / 436 554 | 5.26 MiB / 804 KiB |
| `closures` | core/t1 | 216.1 µs | 4.0 µs | 418.5 µs | 59.55 ms | 59.33 ms | 385 ns | 61.31 ms | 479 920 / 479 920 | 5.72 MiB / 1004 KiB |
| `closures` | full/t1 | 172.2 µs | 4.0 µs | 427.9 µs | 57.05 ms | 55.87 ms | 711 ns | 56.03 ms | 479 920 / 479 920 | 5.72 MiB / 1008 KiB |
| `richards` | nano/t0 | 765.4 µs | 33.1 µs | 154.7 µs | 765.48 ms | 772.93 ms | 0 ns | 784.71 ms | 354 611 / 354 611 | 5.52 MiB / 984 KiB |
| `richards` | core/t1 | 993.6 µs | 49.2 µs | 493.9 µs | 549.78 ms | 540.29 ms | 1.1 µs | 1.048 s | 397 977 / 397 977 | 5.76 MiB / 1080 KiB |
| `richards` | full/t1 | 785.9 µs | 33.3 µs | 457.7 µs | 547.44 ms | 557.37 ms | 1.1 µs | 1.022 s | 397 977 / 397 977 | 5.78 MiB / 1080 KiB |
| `deltablue` | nano/t0 | 1.23 ms | 62.6 µs | 165.0 µs | 1.132 s | 1.163 s | 0 ns | n/a | 1 007 054 / 1 048 589 | 6.46 MiB / 1888 KiB |
| `deltablue` | core/t1 | 1.43 ms | 72.1 µs | 485.0 µs | 959.82 ms | 978.25 ms | 1.0 µs | n/a | 706 318 / 1 048 886 | 6.98 MiB / 2096 KiB |
| `deltablue` | full/t1 | 1.27 ms | 62.9 µs | 457.9 µs | 914.02 ms | 922.47 ms | 1.0 µs | n/a | 706 318 / 1 048 886 | 6.78 MiB / 2100 KiB |
| `rules-short` | nano/t0 | 227.9 µs | 5.9 µs | 146.7 µs | 270.1 µs | 243.8 µs | 0 ns | 219.5 µs | 61 425 / 61 425 | 5.08 MiB / 440 KiB |
| `rules-short` | core/t1 | 353.3 µs | 6.2 µs | 403.8 µs | 260.6 µs | 210.6 µs | 110 ns | 186.5 µs | 104 791 / 104 791 | 5.32 MiB / 584 KiB |
| `rules-short` | full/t1 | 235.8 µs | 5.9 µs | 372.9 µs | 345.2 µs | 207.7 µs | 100 ns | 192.8 µs | 104 791 / 104 791 | 5.03 MiB / 592 KiB |
| `service-steady` | nano/t0 | 223.3 µs | 5.9 µs | 110.6 µs | 244.7 µs | 174.6 µs | 0 ns | 200.6 µs | 77 893 / 77 893 | 4.90 MiB / 456 KiB |
| `service-steady` | core/t1 | 242.1 µs | 6.4 µs | 413.3 µs | 253.3 µs | 186.1 µs | 110 ns | 189.9 µs | 121 259 / 121 259 | 5.30 MiB / 640 KiB |
| `service-steady` | full/t1 | 252.0 µs | 6.0 µs | 381.4 µs | 343.4 µs | 194.9 µs | 110 ns | 172.0 µs | 121 259 / 121 259 | 5.26 MiB / 648 KiB |
| `host-calls` | nano/t0 | 237.2 µs | 2.7 µs | 113.2 µs | 76.3 µs | 21.3 µs | 0 ns | 24.1 µs | 33 713 / 33 713 | 4.92 MiB / 352 KiB |
| `host-calls` | core/t1 | 153.5 µs | 2.4 µs | 387.0 µs | 55.9 µs | 21.6 µs | 70 ns | 21.3 µs | 77 079 / 77 079 | 5.07 MiB / 532 KiB |
| `host-calls` | full/t1 | 157.2 µs | 2.3 µs | 411.2 µs | 84.5 µs | 26.4 µs | 100 ns | 29.3 µs | 77 079 / 77 079 | 4.98 MiB / 540 KiB |
| `promises-burst` | core/t1 | 237.9 µs | 5.2 µs | 398.4 µs | 406.5 µs | 269.3 µs | 37.9 µs | 317.7 µs | 239 553 / 239 553 | 5.67 MiB / 784 KiB |
| `promises-burst` | full/t1 | 197.1 µs | 3.1 µs | 366.4 µs | 370.4 µs | 262.5 µs | 37.8 µs | 298.1 µs | 239 553 / 239 553 | 5.52 MiB / 788 KiB |

### 2.6 Memoria incremental multi-instancia (`multi_instance`, Core, `--two-cycles`)

| Modo | Instancias | Total (ms) | Alloc / Peak medio (B) | Δ `Private_Dirty` tras GC (KiB) | KiB/ctx inc. | Ciclo 2 (ms) | Ciclo 2 Δ `Private_Dirty` (KiB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `empty-proc` | 0 | — | — | base `832` KiB (`RSS 3072` KiB) | — | — | — |
| `empty` | 1 | 0.964 | 71 401 / 71 401 | 884 | 884.00 | 0.714 | 924 |
| `empty` | 10 | 5.925 | 71 401 / 71 401 | 3 224 | 322.40 | 3.963 | 3 444 |
| `empty` | 100 | 56.132 | 71 401 / 71 401 | 26 936 | 269.36 | 44.783 | 29 488 |
| `shared` | 1 | 1.736 | 315 722 / 315 722 | 5 248 | 5248.00 | 1.168 | 5 248 |
| `shared` | 10 | 13.164 | 315 722 / 315 722 | 7 748 | 774.80 | 11.416 | 8 356 |
| `shared` | 100 | 160.118 | 315 722 / 315 722 | 69 180 | 691.80 | 133.027 | 81 784 |
| `separate` | 1 | 1.656 | 315 722 / 315 722 | 3 560 | 3560.00 | 1.791 | 3 560 |
| `separate` | 10 | 17.422 | 315 722 / 315 722 | 8 976 | 897.60 | 13.584 | 9 636 |
| `separate` | 100 | 199.300 | 315 722 / 315 722 | 81 484 | 814.84 | 164.687 | 94 332 |

Comparado frente a R1 (`empty` `100` Core: `464,60 KiB/ctx`) se mantiene una reducción de **`-42,0 %`** (`269,36 KiB/ctx`, frente a `256,20 KiB/ctx` en `stage3a-final`, `+13,16 KiB/ctx` tras `AC3`/`AC4`/`ADR-0109`). La imagen compartida (`691,80 KiB/ctx`) ahorra `123,04 KiB/ctx` (`-15,1 %`) frente a imágenes separadas (`814,84 KiB/ctx`).

### 2.7 Tamaños `release-size` y artefactos `.nbc`

| Artefacto (`release-size`) | Bytes (`e6958cc`) | Δ vs. Etapa 3B | Δ vs. R1 |
|---|---:|---:|---:|
| `mh/runtime-only` | 1 261 328 | +2680 (+0.21 %) | +58504 (+4.86 %) |
| `mh/nano` | 782 952 | +1456 (+0.19 %) | +34248 (+4.57 %) |
| `mh/nano-fixed-handles` | 782 560 | +1456 (+0.19 %) | — |
| `mh/core` | 1 705 248 | +2680 (+0.16 %) | +81040 (+4.99 %) |
| `mh/core-intl` | 1 733 472 | +3704 (+0.21 %) | — |
| `mh/full` | 1 707 712 | +2792 (+0.16 %) | +81376 (+5.00 %) |
| `mh/full-intl` | 1 735 856 | +3784 (+0.22 %) | — |
| `mh/core-aot-hooks` | 1 746 888 | +4040 (+0.23 %) | +84608 (+5.09 %) |
| `artifact/core` | 1 855 056 | — | — |
| `artifact/full` | 1 909 584 | — | — |
| `artifact/nano` | 782 936 | — | — |
| `ffi/libnegu.so` | 1 954 288 | — | — |
| `ffi/libnegu.a` | 33 713 350 | — | — |

| Carga | Fuente (B) | `.nbc` debug (B) | `.nbc` compact (B) | Estado Nano | `stdout` |
|---|---:|---:|---:|---|---|
| `startup.js` | 25 | 298 | 242 | `ok` | `3` |
| `fibonacci.js` | 93 | 425 | 337 | `ok` | `317811` |
| `arithmetic-loop.js` | 90 | 416 | 312 | `ok` | `20000000` |
| `string-build.js` | 188 | 653 | 485 | `ok` | `200000:201045` |
| `array-ops.js` | 261 | 779 | 579 | `ok` | `62499028:0:250:500000` |
| `object-shapes.js` | 290 | 742 | 558 | `ok` | `997796927:200000` |
| `closures.js` | 367 | 895 | 631 | `ok` | `3001579` |
| `app-bundle.js` | 60280 | 87331 | 66715 | `ok` | `426718` |
| `richards.js` | 16139 | 10360 | 6336 | `ok` | `richards:100:2322:928` |
| `deltablue.js` | 26178 | 17719 | 11583 | `ok` | `deltablue:100:ok` |
| `rules-short.js` | 652 | 1261 | 917 | `ok` | `59,1704` |
| `service-steady.js` | 606 | 1319 | 991 | `ok` | `113,451` |
| `host-calls.js` | 98 | 449 | 345 | `ok` | `h0:0\nh1:1\nh2:3\nh3:6\nh4:10\nh5...` |
| `promises-burst.js` | 269 | 707 | 507 | `rejected:ReferenceError(Promise)` | `20100` |

### 2.8 Evaluación de las hipótesis de la especificación v4.0 §22 (Core vs. QuickJS-ng)

| Hipótesis v4.0 §22 | Medición en `e6958cc` (S1 / S2, bytecode) | Estado |
|---|---|---|
| **−30 % de pico de heap** | RSS no equivale al heap JS. Como aproximación de proceso (`RSS`): solo **`array-ops`** (`-54,7 % / -54,6 %`) y **`object-shapes`** (`-32,7 % / -32,6 %`) bajan > 30 %; las otras 8 cargas tienen RSS `+30,0 %` a `+116,4 %` mayor que QuickJS-ng. No se dispone aún de medición aislada de pico de heap de QuickJS-ng bajo la misma sonda. | **Evidencia insuficiente (heap) / no alcanzada en 8/10 (RSS)** |
| **−25 % de tamaño incremental** | Core `empty` 100 ctx = `269,36 KiB/ctx` (`Private_Dirty`), `shared` = `691,80 KiB/ctx`. Falta una sonda equivalente de 100 contextos en QuickJS-ng con la misma definición de unidad incremental. | **Evidencia insuficiente** |
| **−30 % de arranque precompilado** | `startup` Core vs. QuickJS-ng: **`1,597×` (`+59,7 %`)** en S1 y **`1,573×` (`+57,3 %`)** en S2 (`2,00 ms` vs. `1,27 ms`). | **No alcanzada** |
| **+20 % de trabajo por segundo** | `work/s` ≥ `+20 %` (`ratio ≤ 0,833×`): alcanzada en **`array-ops`** (`+22,1 % / +21,9 %`); `object-shapes` queda en `+14,4 % / +19,4 %`; las otras 8 cargas quedan entre `-16,5 %` y `-56,6 %`. | **No alcanzada (solo 1/10 supera +20 %)** |

## 3. Certificación de uso embebido y AOT (`AF3`)

| Suite / verificación | Artefacto / evidencia | Resultado |
|---|---|---|
| C11 ABI 1.2 (`c_abi.c`), SDK C (`lifecycle.c`) y cliente heredado 1.0/1.1 (`legacy_abi_client.c`) | `benchmarks/results/stage5-af/af3/c-abi-sdk.log` | **OK** (`-Wall -Wextra -Werror`, ABI `1.2.0`) |
| SDK C++17 (`cpp_sdk_test.cpp`, `lifecycle.cpp`) | `benchmarks/results/stage5-af/af3/cpp-sdk.log` | **OK** (`-Wall -Wextra -Werror`) |
| SDK Python 3 (`unittest`, `lifecycle.py`) | `benchmarks/results/stage5-af/af3/python-sdk.log` | **OK** (`4/4` tests + `py_lifecycle`) |
| SDK Go (`go test -v ./...`, `./examples/lifecycle`) | `benchmarks/results/stage5-af/af3/go-sdk.log` | **OK** (`2/2` tests + `go_lifecycle`) |
| Paquete fuera del árbol (`package.sh` + `verify-package.sh`) | `benchmarks/results/stage5-af/af3/package-verify.log` | **OK** (`negu-0.1.0-linux-x86_64.tar.gz`, SHA-256, CLI, `53` símbolos `T`, `pkg-config` dyn/st, CMake C/C++ dyn/st, ABI heredada dyn/st) |
| Seguridad, presupuesto, OOM, cancelación, herramientas Full y `1 MiB` stack | `benchmarks/results/stage5-af/af3/safety-tools.log` | **OK** (`profiles 8/8`, `t0_host_control 3/3`, `gc_rooting_zeal 13/13`, `fixed_handles 5/5`, `fixed_nano_runtime 3/3`, `fixed_nano_zero_alloc 4/4`, `debug 4/4`, `deopt_contract 5/5`, `full_tools_j 4/4`, `audit_au3 17/17`, `embedder_safety 4/4`) |

Nota operativa: en el primer intento de `audit_au3`/`embedder_safety`, pasar `RUST_MIN_STACK=1048576` a `cargo test` redujo la pila del propio `rustc` y produjo `SIGSEGV`; compilar con `--no-run` en pila normal y aplicar `RUST_MIN_STACK=1048576` únicamente a los binarios de prueba completó `17/17` y `4/4` sin incidentes.

### 3.1 Comparativa AOT LLVM vs. Cranelift (`--opt 2`, misma entrada `.nbc`, 10 corridas tras 1 calentamiento)

Reportes JSON individuales en `benchmarks/results/stage5-af/af3/aot-reports/` y tabla en `benchmarks/results/stage5-af/af3/aot-compare.tsv`.

| Carga | Backend | Build+link (ms) | Ejecutable (B) | Objeto (B) | `.nbc` (B) | Nativas / total | Fallback | Paridad `stdout` | Mediana proceso (ms) |
|---|---|---:|---:|---:|---:|---:|---:|---|---:|
| `startup` | `llvm` | 364.37 | 8 492 000 | 3 768 | 298 | 1/1 | 0 | `ok` | 1.955 |
| `startup` | `cranelift` | 250.38 | 8 500 232 | 7 336 | 298 | 1/1 | 0 | `ok` | 1.971 |
| `fibonacci` | `llvm` | 382.81 | 8 496 136 | 7 616 | 425 | 2/2 | 0 | `ok` | 17.877 |
| `fibonacci` | `cranelift` | 201.93 | 8 504 368 | 15 664 | 425 | 2/2 | 0 | `ok` | 28.413 |
| `arithmetic-loop` | `llvm` | 356.63 | 8 496 096 | 7 088 | 416 | 1/1 | 0 | `ok` | 103.071 |
| `arithmetic-loop` | `cranelift` | 253.74 | 8 504 328 | 15 360 | 416 | 1/1 | 0 | `ok` | 172.998 |
| `app-bundle` | `llvm` | 11393.54 | 9 870 712 | 1 976 176 | 87 331 | 641/641 | 0 | `ok` | 3.685 |
| `app-bundle` | `cranelift` | 1450.79 | 13 282 720 | 4 794 096 | 87 331 | 641/641 | 0 | `ok` | 6.218 |
| `rules-short` | `llvm` | 433.17 | 8 508 424 | 26 504 | 1 261 | 2/2 | 0 | `ok` | 2.299 |
| `rules-short` | `cranelift` | 221.40 | 8 549 424 | 61 816 | 1 261 | 2/2 | 0 | `ok` | 2.316 |
| `service-steady` | `llvm` | 416.81 | 8 504 328 | 25 424 | 1 319 | 2/2 | 0 | `ok` | 2.553 |
| `service-steady` | `cranelift` | 226.22 | 8 553 520 | 62 720 | 1 319 | 2/2 | 0 | `ok` | 2.233 |
| `host-calls` | `llvm` | 306.37 | 8 496 096 | 7 912 | 449 | 1/1 | 0 | `ok` | 1.899 |
| `host-calls` | `cranelift` | 201.54 | 8 508 424 | 17 720 | 449 | 1/1 | 0 | `ok` | 1.798 |
| `promises-burst` | `llvm` | 326.63 | 8 496 168 | 11 864 | 707 | 3/3 | 0 | `ok` | 2.228 |
| `promises-burst` | `cranelift` | 212.66 | 8 512 592 | 26 072 | 707 | 3/3 | 0 | `ok` | 2.537 |

Observaciones: **Cranelift** compila y enlaza **`7,85×` más rápido** en `app-bundle` (`1 450,79 ms` vs. `11 393,54 ms`); **LLVM** genera ejecutables más compactos (`9,87 MB` vs. `13,28 MB` en `app-bundle`, `-58,8 %` de objeto) y ejecuta más rápido en cómputo intensivo (`fibonacci` `17,88` vs. `28,41 ms`, `arithmetic-loop` `103,07` vs. `173,00 ms`, `app-bundle` `3,69` vs. `6,22 ms`).

## 4. Dictamen final por perfil (`AF4`)

Conformidad citada de la Etapa 3B (`benchmarks/etapa3b-conformidad-y-corpus.md`, `3bdf15a6e251`): Nano **`13 706 / 16 225` (`84,47 %`)**, Core y Full **`29 506 / 37 148` (`79,43 %`)**, `I6 AggregateError` `21/4/0/0`, `I6 module-code` `116/218/267/0`, corpus `AC5` **`50/50`** en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` por `Date` UTC-0 `#![no_std]`), `AC6` Full vs. Hermes **`2/2`** simultáneas (`json-roundtrip 0,604×`, `plugin-sandbox 0,520×`).

| Perfil | Tiempo vs. meta | Memoria / RSS | Tamaño `release-size` | Compatibilidad / Test262 | Plataformas |
|---|---|---|---|---|---|
| **Nano** (`T0`) | **No alcanzada** (`2/10` vs. meta `≥ 6/10` frente a `mquickjs`; `0/3` reservadas; pero `10/10` sim. vs. R1) | **Parcial / no alcanzada** (`4/10` RSS < `mquickjs`; `FixedNano` `0` allocs globales verificado) | **Meta de contención** (`mh/nano 782 952 B`, `check-nano-symbols.sh` = `0`, `+4,57 %` vs. R1) | **No alcanzada para `95 %`** (`84,47 %`, exclusiones deliberadas `eval`/`Date`/`RegExp`/`TypedArray`; `promises-burst` rechazado limpiamente) | Linux x86-64 verificado; ARM64/Windows históricos; **macOS aplazado** |
| **Core** (`T1`) | **No alcanzada** (`2/10` vs. meta `≥ 6/10` frente a `quickjs-ng` en `bc` y `src`; `0/4` reservadas; `10/10` vs. Boa; `10/10` sim. vs. R1) | **No alcanzada en mayoría** (`2/10` RSS < `quickjs-ng`; `269,36 KiB/ctx` `-42,0 %` vs. R1; heap aislado pendiente) | **Meta de contención** (`mh/core 1 705 248 B`, CLI `1 855 056 B`, `.so` `1 954 288 B`, `+4,99 %` vs. R1) | **No alcanzada para `95 %`** (`79,43 %` Test262; **`AC5` `50/50` UTC alcanzado**; ABI 1.2 + 4 SDKs + paquete OK) | Linux x86-64 verificado; ARM64/Windows históricos; **macOS aplazado** |
| **Full** (`T1`, herramientas apagadas) | **No alcanzada en 10 base** (`3/10` vs. meta `≥ 7/10` frente a Static Hermes en `bc` y `src`), **pero `4/4` en reservadas** y `10/10` sim. / `9/10` sim. vs. R1; sobrecoste vs. Core `≤ 6,9 %` (`richards 1,054×–1,069×`) | **Meta alcanzada en RSS** (`10/10` base y `4/4` reservadas con RSS menor que Static Hermes) | **Meta de contención** (`mh/full 1 707 712 B`, `+2 464 B` sobre Core) | **Misma que Core** (`79,43 %` Test262, `full_tools_j 4/4`, `debug 4/4`, `deopt_contract 5/5`) | Linux x86-64 verificado; ARM64/Windows históricos; **macOS aplazado** |
| **Performance** (`T2` experimental) | **No alcanzada** (`0 %` cobertura real host-invocable en `AC6` y 10 base; solo `arithmetic-calls` amortiza, `ADR-0110`) | **Evidencia insuficiente** para aplicaciones (controlado en piloto: `8 192 B` código / `1 848 B` meta) | Aislado en `backends/negu-jit/` (`has_jit = false` en Nano/Core/Full) | Piloto `pilot_m 9/9` y `transition 7/7` (11 imágenes AOT) | Linux x86-64 restringido/experimental post-3B; Linux ARM64 y Windows x64/ARM64 sin re-ejecución post-3B; **macOS aplazado** |

### Trabajo pendiente priorizado (por tiempo recuperable y fallos Test262)

1. **Rendimiento compartido (`richards`, `deltablue`, `closures`, `arithmetic-loop`, `fibonacci`):** las brechas frente a `mquickjs` (`1,621×–3,281×`), `quickjs-ng` (`1,197×–2,303×`) y Static Hermes (`1,312×–3,693×`) dominan el tiempo total recuperable; atacar despacho de llamadas/métodos, coste por iteración de bucles y asignaciones en `closures`/`await` (sin barreras generacionales, `ADR-0111`).
2. **Arranque frío de proceso (`startup`, `rules-short`, `service-steady`, `host-calls`, `promises-burst`):** reducir los `~1,2–2,0 ms` de inicialización del bootstrap/contexto (`71 401 B` Core, `28 035 B` Nano) para cerrar el `1,457×–1,733×` frente a `mquickjs` y `1,395×–1,695×` frente a `quickjs-ng`.
3. **Test262 Core/Full (`7 642` fallidas hacia `95 %`):** priorizar `Expected a TypeError` (`678`), `wrong_negative_error` (`674`), `Expected a Test262Error` (`577`), propiedades Unicode en `RegExp` (`390`), `el valor no es invocable` (`371`) y `with` (`267`).
4. **Performance / T2 (`AB5` y Fase 7):** implementar transición JS→T2 y retirada granular por función (en lugar de `retire_all()`), re-ejecutar `q-linux-arm64`, `q-windows-x64` y `q-windows-arm64` post-3B y validar **macOS** cuando haya ejecutores nativos.
5. **Sondas comparativas pendientes v4.0 §22:** añadir medición homogénea de pico de heap y de memoria incremental por contexto en QuickJS-ng para cerrar las filas marcadas como `evidencia insuficiente`.

Las conclusiones de este informe quedan estrictamente acotadas a Linux x86-64 (AMD Ryzen 7 7730U), las versiones fijadas en `benchmarks/engines.toml`, `rustc 1.97.1`, los formatos medidos y las cuotas registradas.
