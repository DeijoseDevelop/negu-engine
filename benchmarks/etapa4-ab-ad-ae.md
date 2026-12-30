# Etapa 4 — Evaluación Performance/T2 (`AB`), análisis GC (`AD`) y dictamen Fase 8 (`AE`)

Informe consolidado de la Etapa 4 del [plan maestro](../docs/plan-maestro-negu-rendimiento-y-madurez.md)
sobre `f42b540` (base `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` + Etapas 1–3B
y `ADR-0109`; Linux x86-64, AMD Ryzen 7 7730U, `rustc 1.97.1`, `run-limited.sh`:
75 % de un núcleo, nice 15, sin swap y 1 trabajador).

Las cuatro cargas reservadas de `AF1` (`rules-short`, `service-steady`,
`host-calls`, `promises-burst`) permanecen selladas y no aparecen en ninguna
tabla ni medición de este informe.

| Campo | Contenido |
|---|---|
| Identidad | Etapa 4 (`AB1`–`AB5`, `AD1`–`AD2`, `AE1`–`AE3`), commits dedicados `d8ff5e1` (`ADR-0110`), `60979ad` (`ADR-0111`) y `ADR-0112` (este commit). |
| Pregunta | Determinar si T2 (`Performance`) justifica activación opcional para aplicaciones tras las Etapas 2–3B (`AB`), medir si el *mark-and-sweep* actual justifica un GC generacional (`AD`) y emitir un dictamen verificable por línea sobre Fase 8 (`AE`). |
| Reproducción | `p-cost.py` (`benchmarks/results/p-cost-20261229T222947.974917Z/`), `ab2_coverage` (`benchmarks/results/stage4-ab/ab2-coverage.txt`), `transition -- --include-ignored` sobre `f42b540` (`benchmarks/results/stage4-ab/ab3-transition-f42b540.log`), `ab1-promotion-sweep.tsv` y `gc_cohort_audit` con y sin `--features gc-cohort-stats` (`benchmarks/results/stage4-ad/{baseline,cohort,overhead}.txt`). |
| Resultado | **`AB` (`ADR-0110`):** solo `arithmetic-calls` acredita amortización (`forced +89,43 %`, `auto +77,18 %`); `AC6` y las 10 cargas base no reservadas tienen `0,0 %` de cuota host-invocable. Multifunción `stable-i32`: `forced +85,59 %`, `auto +64,29 %` (`0` deopts); `overflow-retire-all`: `-1,01 %`/`-0,44 %` por `retire_all()`. **`AD` (`ADR-0111`):** GC `0,00 %`–`0,77 %` en todas las cargas reales a `64 MiB` (`p99 ≤ 469 µs`), `object-shapes` `100 %` supervivencia joven, `await-100k` `15,80 %` (`0` `old→young`); `gc-retained@1 MiB` satura (`96,00 %`, *thrashing*). **`AE` (`ADR-0112`):** Fase 7 sigue abierta; T3/OSR/GC generacional aplazados; GC concurrente/compactador rechazados. |
| Corrección | `negu-jit` (`fmt`, `clippy`, `4+9+1+3+3`, `transition 7/7` con 11 imágenes AOT LLVM/Cranelift sobre `f42b540`), raíz (`fmt`, `clippy --workspace`, `clippy --features nano,compiler,gc-cohort-stats`, `cargo test --workspace`, `negu-gc --features gc-cohort-stats`, `wasm32` con y sin `gc-cohort-stats`, `aot-hooks`, `build --workspace`), `check-nano-symbols.sh` salida `0` y `0` símbolos `cohort`/`record_write` en Nano por defecto. |
| Decisión | Mantener T2 experimental (`has_jit = false` en Nano, Core y Full), conservar el *mark-and-sweep* `#![no_std]` (con `gc-cohort-stats` opt-in), aplazar Fase 8 y pasar a Etapa 5 (`AF`) para abrir las cuatro cargas reservadas y certificar por perfil. |

---

## 1. Resumen `AB1`–`AB5` (`ADR-0110`)

- **`AB1`/`AB4` (`p-cost-20261229T222947.974917Z`):** `0` divergencias de salida o cuota en las `7` cargas × `4` modos (`30` procesos/modo en `cold-call`, `12` en las demás):
  - `arithmetic-calls`: `forced` **`+89,43 %`** `[87,99, 90,03]` (cruce `1`), `auto` **`+77,18 %`** `[73,46, 79,24]` (prevista `33`, cruce `34`, `5 104 B`, `0` salidas). T1 mejoró `-33,9 %` frente a `03ae3cc` (`17 253,6 → 11 403,5 µs`).
  - Resto (`cold-call`, `tiny-calls`, `type-switch`, `fibonacci`, `app-bundle`, `arithmetic-loop`): **no cumplen** criterio.
  - `arithmetic-loop` en T1 cayó `-56,8 %` frente a `03ae3cc` (`1 127,2 → 487,3 ms`).
- **`AB2` (`ab2-coverage.txt`, 16 cargas no reservadas):**
  - `AC6`: `json-roundtrip` `0/1` (`0,0 %`), `plugin-sandbox` `0/3` (`0,0 %`).
  - Base (10 cargas): `0,0 %` de ejecución host-invocable (`array-ops` `1/2`, `app-bundle` `80/641`, `deltablue` `7/76` elegibles estáticamente).
  - Multifunción `ADR-0080` (`15` rondas emparejadas, `128` llamadas/fn, `8 192 B` código, `1 824/1 848 B` metadatos): `stable-i32` (`sumRange + xorMix` acotado) logra `forced` **`+85,59 %`** `[85,23, 86,73]` y `auto` **`+64,29 %`** `[63,72, 67,83]` (`0` deopts, `2` fns); `overflow-retire-all` (`sumRange + mixHash`) cae a `-1,01 %` / `-0,44 %` porque 2 desbordamientos `i32` previos a `| 0` disparan `retire_all()` y retiran también a `sumRange`.
- **`AB3` (`ab3-transition-f42b540.log`):** `7/7` en `transition -- --include-ignored` (evidencia `benchmarks/results/o5-1798588851340692122/`), `pilot_m` `9/9` (incluye `multi_function_promotion_respects_budgets_deopt_gc_and_retirement`).
- **`AB5` por destino:** Linux x86-64 **restringido/experimental** (fresco post-3B); Linux ARM64, Windows x86-64 y Windows ARM64 **restringido/experimental** (fichas históricas en `docs/performance.md`, sin re-ejecución post-3B); macOS ARM64 y macOS x86-64 **aplazados**.

---

## 2. Resumen `AD1`–`AD2` (`ADR-0111`)

- Feature aditiva opt-in `gc-cohort-stats` (apagada por defecto: `0` símbolos `cohort`/`record_write` en Nano; `mh/nano` `release-size` `782 952 B` sobre `f42b540`+`ADR-0111`, `+1 456 B` frente a `stage3b-final` `781 496 B` atribuibles a `ADR-0109` en `f42b540`: `saved_return` y `release_collection_bytes`).
- **Límite por defecto (`64 MiB`):**
  - `startup`, `instances-50/100` (vacío y compartido), `app-bundle`, `json-roundtrip`, `plugin-sandbox`, `richards`: `0` ciclos (`0,00 %`).
  - `array-ops`: `1` ciclo (`0,02 %`); `deltablue`: `26` ciclos (`0,77 %`, `p99 469 µs`, sup. joven `5,19 %`, `old→young 0,45 %`).
  - `object-shapes`: `5` ciclos (`6,06 %`, `p99 3 004 µs`, sup. joven `100,00 %`, `old→young 49,65 %`).
  - `gc-transient`: `5` ciclos (`7,29 %`, sup. joven `1,36 %`, `old→young 40,29 %`).
  - `gc-retained`: `8` ciclos (`12,31 %`, sup. joven `13,09 %`, `old→young 29,53 %`).
  - `await-100k`: `66` ciclos (`15,80 %`, `p99 211 µs`, sup. joven `0,15 %`, `old→young 0,00 %`).
- **Límite estrecho (`512 KiB`/`1 MiB`/`2 MiB`):** `gc-retained@1 MiB` entra en *thrashing* (`5 002` ciclos, `96,00 %` GC, `p99 156 µs`); `gc-retained@512 KiB`, `object-shapes@{512,1024,2048}` y `array-ops@{512,1024,2048}` reportan `oom` limpio; `deltablue@512 KiB` opera en `0,78 %` GC (`63` ciclos).
- **Coste de instrumentación (5 rondas alternadas):** `+3,02 %` a `+10,98 %` en escenarios normales de asignación/escritura y `+13,11 %` en `gc-retained@1 MiB`.
- **Dictamen `AD2`:** mantener *mark-and-sweep* en **Nano**, **Core**, **Full** y **Performance**; priorizar reducción de asignaciones en `await`/promesas y política de *headroom* antes que barreras generacionales.

---

## 3. Dictamen `AE1`–`AE3` (`ADR-0112`)

| Línea | Dictamen | Motivo principal |
|---|---|---|
| **T3 (Optimizing JIT)** | **Aplazamiento** | `0 %` de cobertura real de T2 y `AB5` no superada; Fase 7 abierta. |
| **OSR** | **Aplazamiento** | Resolver antes JS→T2 y retirada por función (`retire_all()`). |
| **GC generacional** | **Aplazamiento** | Cargas reales `≤ 0,77 %` GC (`await-100k` `15,80 %` evitable sin barreras); `gc-retained@1 MiB` es saturación del techo. |
| **GC concurrente** | **Rechazo** | Incompatible con núcleo `#![no_std]` monohilo sin `std`. |
| **GC compactador** | **Rechazo** (actual) | Handles indexados ya reciclan/recortan cola sin evidencia de fragmentación `≥ 2×`. |

---

## 4. Verificaciones y commits de la Etapa 4

- Commits dedicados sin marca de agua (sin `git push` y sin incluir los 4 documentos excluidos):
  - `d8ff5e1` — `ADR-0110: Evaluación de Performance (T2), cobertura útil y decisión por destino`
  - `60979ad` — `ADR-0111: Análisis empírico de necesidad de GC generacional`
  - Commit de cierre — `ADR-0112: Dictamen formal de Fase 8 para T3, OSR y evolución del GC`
- Verificaciones pasadas:
  - Raíz: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p negu-gc -p negu-vm -p negu-engine --all-targets --features nano,compiler,gc-cohort-stats -- -D warnings`, `cargo test --workspace`, `cargo test -p negu-gc --features gc-cohort-stats`, `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown` (con y sin `gc-cohort-stats`), `cargo check -p negu-engine --features aot-hooks`, `cargo build --workspace`.
  - Nano: `check-nano-symbols.sh` salida `0` y ausencia de símbolos `cohort`/`record_write` en `--release`.
  - `backends/negu-jit`: `fmt`, `clippy --all-targets --offline -D warnings`, `cargo test --workspace --offline` (`4+9+1+6+3`, más `transition -- --include-ignored` `7/7` con `negu-aot`).
- **Siguiente etapa:** Etapa 5 (`AF1`–`AF4`) — abrir las cuatro cargas reservadas (`rules-short`, `service-steady`, `host-calls`, `promises-burst`), auditar parejas, certificar uso embebido y emitir el dictamen final por perfil.
