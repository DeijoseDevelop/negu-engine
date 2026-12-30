# ADR-0113: Certificación comparativa por perfil y cierre del plan de madurez

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7 (cierre del plan maestro R–AF; Fase 7 permanece abierta)
- **Especificación v4.0:** §§16, 21–24

## Contexto

Con las Etapas 1–4 completadas (`ADR-0097`–`ADR-0112`, más `ADR-0109` en `main`),
la Etapa 5 (`AF1`–`AF4`) exige congelar el candidato final (`e6958cc`), abrir por
primera vez las cuatro cargas reservadas (`rules-short`, `service-steady`,
`host-calls`, `promises-burst`), ejecutar dos sesiones independientes emparejadas
`AB/BA` sobre las diez cargas base y las reservadas, auditar uso embebido, SDKs,
paquete fuera del árbol y AOT LLVM vs. Cranelift, y emitir un dictamen explícito
por perfil sin declarar metas no alcanzadas.

## Opciones consideradas

### Opción A: Declarar cerradas las metas de tiempo o activar T2 para cerrar el plan

- Riesgo inaceptable frente a `AGENTS.md §1` y v4.0 §21: las metas de tiempo
  frente a `mquickjs` (`2/10` vs. `≥ 6/10`), `quickjs-ng` (`2/10` vs. `≥ 6/10`)
  y Static Hermes (`3/10` vs. `≥ 7/10`), la meta `95 %` en Test262 (`84,47 %`
  Nano / `79,43 %` Core y Full) y la puerta `AB5` de T2 (`0 %` cobertura real)
  no se cumplen todavía.

### Opción B: Certificar honestamente el estado medido en `e6958cc`, mantener `has_jit = false` y dejar backlog priorizado (adoptada)

- Congela `e6958cc` sin tocar código fuente, publica `benchmarks/certificacion-perfiles-af.md`
  con todos los intervalos, colas `p95`/`p99`, regresiones, invalidaciones y
  costes embebidos/AOT, marca cada criterio como `meta alcanzada`,
  `no alcanzada` o `evidencia insuficiente` y conserva macOS como aplazado.
- Coste: mantiene abiertas las metas competitivas de tiempo, Test262 y Fase 7.

## Decisión

Se adopta la **Opción B**:

1. Consolidar la certificación comparativa de Nano, Core, Full y Performance en
   [benchmarks/certificacion-perfiles-af.md](../../benchmarks/certificacion-perfiles-af.md)
   sobre el binario congelado `e6958cc29220149aec1be1d8b21db835611dc97b`.
2. Mantener los contratos actuales de producto sin cambios: `has_jit = false` en
   Nano, Core y Full; `Performance` experimental/restringido (`ADR-0110`);
   *mark-and-sweep* en todos los perfiles (`ADR-0111`); Fase 8 aplazada y
   Fase 7 abierta (`ADR-0112`).
3. Dejar registradas explícitamente las metas **no alcanzadas** y la
   **evidencia insuficiente** (pico de heap y memoria incremental aislada de
   QuickJS-ng; macOS ARM64/x86-64 sin ejecutores nativos; re-ejecuciones
   post-3B en Linux ARM64 y Windows x64/ARM64).
4. Cerrar la campaña documental del plan maestro R–AF y ordenar el trabajo
   siguiente por tiempo recuperable (`richards`/`deltablue`/`closures`/bucles y
   arranque frío), fallos Test262 y transición JS→T2 con retirada por función.

## Evidencia

Resumen de la campaña en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`,
`run-limited.sh`, `benchmarks/results/stage5-af/`):

- **Progreso acumulado frente a R1 (`stage2-bins/r1-base`, 10 cargas base, S1):**
  Nano `10/10` simultáneas (`0,202×–0,919×`), Core `10/10` simultáneas
  (`0,445×–0,940×`), Full `10/10` IC 95 % (`9/10` simultáneas, `0,451×–0,906×`),
  `0` regresiones y `0` pares inválidos.
- **Referencias principales (confirmadas simultáneas en S1 ∧ S2, IC 99,5 %):**
  - Nano vs. MicroQuickJS: `2/10` base (`string-build 0,007×–0,008×`,
    `array-ops 0,571×–0,627×`) y `0/3` reservadas (`1,457×–1,733×`;
    `promises-burst` rechazado limpiamente con `ReferenceError: Promise is not defined`).
  - Core vs. QuickJS-ng: `2/10` base en bytecode y fuente (`array-ops
    0,819×–0,829×`, `object-shapes 0,838×–0,874×`) y `0/4` reservadas
    (`1,395×–1,695×`). Core vs. Boa (fuente): `10/10` simultáneas (`0,043×–0,478×`).
  - Full vs. Static Hermes: `3/10` base en bytecode y fuente (`startup
    0,410×–0,509×`, `array-ops 0,385×–0,386×`, `app-bundle 0,279×–0,819×`) y
    **`4/4` reservadas** (`0,516×–0,591×`), con RSS menor en `10/10` base y
    `4/4` reservadas.
  - Full vs. Core (herramientas apagadas): `closures` `0,921×–0,938×`,
    `richards` `1,054×–1,069×` y el resto inconcluyentes en ambas sesiones.
- **Uso embebido (`AF3`):** ABI C `1.2.0` + cliente heredado `1.0/1.1`, SDKs
  C11/C++17/Python 3 (`4/4`)/Go (`2/2`), paquete fuera del árbol (`53` símbolos
  `T`, `pkg-config` y CMake dyn/st, ABI heredada), pruebas release de seguridad,
  `FixedNano`, depuración y pila de `1 MiB` (`audit_au3 17/17`,
  `embedder_safety 4/4`), y AOT LLVM vs. Cranelift (`8/8` cargas `100 %` nativas,
  `fallback=0`, paridad exacta de `stdout`).
- **Tamaños `release-size` y símbolos:** `mh/nano 782 952 B`
  (`check-nano-symbols.sh` = `0`), `mh/core 1 705 248 B`, `mh/full 1 707 712 B`,
  CLI `negu 1 855 056 B`, `libnegu.so 1 954 288 B`.
- **Conformidad (Etapa 3B):** Nano `13 706 / 16 225` (`84,47 %`), Core/Full
  `29 506 / 37 148` (`79,43 %`), `AC5` `50/50` en `TZ=UTC` (`48/50` local).

## Consecuencias

- **Más fácil:** elegir Nano, Core, Full o Performance con costes, límites y
  brechas trazables; priorizar el siguiente ciclo de optimización y conformidad.
- **Más difícil / no permitido:** declarar superioridad general frente a
  MicroQuickJS, QuickJS-ng o Static Hermes o habilitar T2 por defecto hasta
  superar las puertas cuantitativas pendientes.
- **Impacto en perfiles, ABI y portabilidad:** ninguno; cero cambios en código
  fuente, formato `.nbc` v1.2, ABI C `1.2.0` o invariantes `#![no_std]`.
