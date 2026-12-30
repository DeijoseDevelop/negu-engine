# ADR-0112: Dictamen formal de Fase 8 para T3, OSR y evolución del GC

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Contexto del plan:** Etapa 4 (`AE1`–`AE3`) sobre `60979ad` (post-`ADR-0109`, `ADR-0110`, `ADR-0111`)
- **Especificación v4.0:** §§05, 13, 14, 19, 21–24

## 1. Contexto

La regla de gobierno del proyecto (`AGENTS.md §5`) prohíbe abrir Fase 8 (T3 optimizing JIT, OSR o un recolector generacional/concurrente/compactador) mientras la Fase 7 siga abierta o sin evidencia empírica de necesidad frente a alternativas de menor complejidad. Este ADR inventaría la suficiencia actual (`AE1`), evalúa por separado cada línea de investigación (`AE2`) y emite un dictamen verificable por línea (`AE3`).

Las cuatro cargas reservadas de `AF1` (`rules-short`, `service-steady`, `host-calls`, `promises-burst`) permanecen selladas y se abrirán únicamente en la Etapa 5 (`AF`).

## 2. Opciones consideradas

1. **Abrir Fase 8 de forma general (T3 + OSR + GC generacional):** ignoraría que la Fase 7 aún tiene requisitos pendientes (`macOS`, re-ejecuciones post-3B en ARM64/Windows, puerta `AB5` sin superar) y que los cuellos dominantes actuales son cobertura de T2 y asignaciones en `await`, no falta de T3 ni de GC generacional.
2. **Rechazar definitivamente toda investigación futura de T3/OSR/GC:** cerraría puertas que podrían cobrar sentido una vez superada la cobertura de T2 o ante cargas con `> 100 MiB` vivos.
3. **Emitir dictamen diferenciado por línea, manteniendo la Fase 7 abierta y aplazando T3, OSR y GC generacional/concurrente/compactador con criterios explícitos de reapertura y abandono:** cumple la disciplina de puertas de fase y orienta el esfuerzo hacia el mayor retorno medido (cobertura/retirada selectiva T2, reducción de asignaciones `await` y conformidad/plataformas).

## 3. Decisión

Se adopta la **opción 3**. **La Fase 7 permanece abierta**; por tanto, la implementación de T3, OSR y un GC generacional, concurrente o compactador queda bloqueada en este plan.

### 3.1 `AE1` — Inventario de suficiencia (estado sobre `60979ad`)

| Requisito | Estado | Evidencia / brecha explícita |
|---|---|---|
| Estabilidad T0/T1 | **Cumplido** | `7/7` verificaciones raíz + `clippy --features nano,compiler,gc-cohort-stats`, `audit_au1`..`au3`, `embedder_safety` (`4/4` en pila de `1 MiB` release), `gc_rooting_zeal`, `deopt_contract`. |
| Colecciones ordenadas | **Cumplido** | `ADR-0109` (`f42b540`): índice diferido en `Map`/`Set`, iteración viva, `Map.groupBy`, `Object.groupBy`. |
| Conformidad Test262 | **Abierto (bajo 95 %)** | `stage3b-test262` (`3bdf15a6e251`): Nano `13 706 / 16 225` (`84,47 %`, `+348`, `0` pérdidas, `0` crashes), Core y Full `29 506 / 37 148` (`79,43 %`, `+1 554`, `0` pérdidas, `0` crashes). Excluidos de Nano (`eval`/`Date`/`RegExp`/`TypedArray`) y grupos restantes de Core (`TypeError`, negativos, propiedades Unicode `RegExp`, `$262`, `with`). |
| Corpus `AC5` | **Cumplido** | `ADR-0108`: `50/50` en `TZ=UTC` (T0 y T1) y `48/50` en zona local (`dayjs`/`fecha` por `Date` UTC-0) frente a `quickjs-ng v0.19.0`. |
| Presupuestos, *safepoints*, *stack maps*, *deopt* | **Cumplido en piloto** | `ADR-0110` (`ab3-transition-f42b540.log`): `7/7` en `transition -- --include-ignored` (`11` imágenes con cuota idéntica entre T0, T1, T2 forzado, LLVM AOT y Cranelift AOT); `pilot_m` `9/9` (incl. multifunción); `W^X` `RW → RX`. |
| Puerta `AB5` de T2 en aplicaciones | **No cumplida** | Ninguna carga real (`AC6` ni 10 base no reservadas) alcanza `≥ 15 %` de ahorro total (`ab2-coverage.txt`: `0 %` de cuota host-invocable). |
| Portabilidad / plataformas | **Parcial (Fase 7 abierta)** | Linux x86-64 revalidado post-3B (`ADR-0110`). Linux ARM64, Windows x86-64 y Windows ARM64 mantienen fichas históricas pre-3B (`docs/performance.md`) sin re-ejecución post-3B. **macOS ARM64 y macOS x86-64 siguen aplazados** por falta de ejecutores nativos. |
| Certificación `AF1`–`AF4` | **Pendiente (Etapa 5)** | Las 4 cargas reservadas de `AF1` siguen selladas. |

### 3.2 `AE2` — Evaluación cuantitativa por línea de investigación

- **T3 (Optimizing JIT):** hoy la brecha de aplicaciones no proviene de código mal optimizado dentro de T2, sino de **ausencia de cobertura de T2** (`0,0 %` en `AC6`, `richards`, `fibonacci`, `closures`, `app-bundle`, `deltablue` y `arithmetic-loop` en `ADR-0110`), más la retirada global `retire_all()` que anula ganancias multifunción (`-0,44 %` vs `+64,29 %`). Construir T3 sobre un T2 con `0 %` de cobertura real no resolvería ninguna carga real.
- **OSR (*On-Stack Replacement*):** solo afecta bucles únicos largos de nivel superior (`arithmetic-loop` `487,3 ms` en T1 vs. `121,5 ms` en AOT LLVM `O2`; `object-shapes`, `string-build`). En `arithmetic-loop` existe potencial real (`~4×` frente a AOT), pero exige transferir estado de marco vivo en medio de iteración con `DECL_GLOBAL`/ICs de T1 aún fuera de T2; es más barato primero habilitar despacho JS→T2 y retirada por función en T2.
- **GC generacional / concurrente / compactador:** según `ADR-0111`, la cuota de GC es `0,00 %`–`0,77 %` en todas las cargas reales con límite por defecto (`p99 ≤ 469 µs`), `object-shapes` presenta `100 %` de supervivencia joven y `await-100k` (`15,80 %`) tiene `0` escrituras `old → young` y objetos efímeros evitables (`function`/`promise_or_generator`). La saturación `gc-retained@1 MiB` (`96 %`) responde a *thrashing* contra un techo igual al conjunto vivo. Un GC concurrente o compactador violaría además la simplicidad `#![no_std]` monohilo y la indirección `HandleSlot` sin necesidad demostrada.

### 3.3 `AE3` — Dictamen verificable por línea

| Línea | Dictamen | Alcance / plataforma | Recursos y criterio de abandono | Prueba exacta para revisar la decisión |
|---|---|---|---|---|
| **T3 (Optimizing JIT)** | **Aplazamiento** | Bloqueado en los 6 destinos | `0` recursos hasta cerrar cobertura T2 y `AB5`. Abandonar si el baseline T2 ampliado + ICs de T1 queda a `< 15 %` de mejora potencial frente a AOT `O2` en cargas reales. | T2 cubre `≥ 50 %` del tiempo caliente en `≥ 2` aplicaciones reales (incl. `AC6` o `richards`/`deltablue`), supera `AB5` (`≥ 15 %`) en Linux x86-64 y se confirma `≥ 2×` adicional en AOT `O2` sobre las mismas funciones. |
| **OSR** | **Aplazamiento** | Bloqueado en los 6 destinos | `0` recursos mientras T2 solo entre en llamadas host. Abandonar si el sobrecoste de mapas de pila/guardas por iteración supera el ahorro neto en frío. | Tras habilitar JS→T2 y retirada por función, demostrar en `≥ 2` cargas de producción (no solo `arithmetic-loop`) que `> 30 %` del tiempo total permanece en bucles de una sola entrada no cubiertos por promoción de entrada. |
| **GC generacional** | **Aplazamiento** | Bloqueado en Nano/Core/Full; investigación futura solo para Performance si aplica | `0` recursos en Nano/Core/Full (mantener *mark-and-sweep*). Abandonar prototipo si el coste de barreras de escritura supera `2 %` o los *ephemerons* rompen exactitud/pausa. | Nueva corrida de `gc_cohort_audit --features gc-cohort-stats` sobre sesiones reales multi-minuto (`≥ 100 MiB` vivos o uso intensivo de `WeakMap`) mostrando GC `> 20 %` del tiempo total o `p99 > 5 ms`, supervivencia joven `< 20 %` y `old → young < 10 %`. |
| **GC concurrente** | **Rechazo** | Todos los perfiles (incluido Nano `#![no_std]` monohilo) | Sin recursos; contradice el modelo monohilo sin `std` ni hilos de fondo del núcleo (`AGENTS.md §1, §3`). | Solo revisable si un futuro ADR de arquitectura de host introduce hilos gestionados explícitamente por el host fuera de Nano/Core. |
| **GC compactador** | **Rechazo** (actual) | Todos los perfiles sobre `HandleSlot` indexados | Sin recursos; los vectores de handles ya se reciclan y recortan al final (`ADR-0070`). | Evidencia medida de fragmentación irrecuperable (`≥ 2×` entre RSS y bytes vivos sostenidos) que el recorte de cola y `ArrayStorage` no resuelvan. |

## 4. Evidencia

- `ADR-0109` (`f42b540`), `ADR-0110` (`d8ff5e1`), `ADR-0111` (`60979ad`).
- `benchmarks/results/stage4-ab/{ab1-promotion-sweep.tsv,ab2-coverage.txt,ab3-transition-f42b540.log,p-cost-dir.txt}`.
- `benchmarks/results/stage4-ad/{baseline,cohort,overhead}.txt`.
- `benchmarks/etapa3b-conformidad-y-corpus.md` y `benchmarks/etapa4-ab-ad-ae.md`.

## 5. Consecuencias

- Se evita deuda arquitectónica prematura en el compilador, el runtime y el GC.
- Los siguientes pasos del plan se concentran en **Etapa 5 (`AF`)**: abrir las cuatro cargas reservadas (`rules-short`, `service-steady`, `host-calls`, `promises-burst`), auditar parejas, certificar uso embebido (`ABI`/`SDKs`/AOT) y publicar el dictamen final por perfil.
- Cualquier reapertura futura de T3, OSR o GC generacional exige nuevo ADR respaldado por la prueba exacta de la tabla `AE3`.
