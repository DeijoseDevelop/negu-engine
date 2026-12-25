# ADR-0035: Integración CLI `--target native`, CI opcional y cierre de Fase 6

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 6 (cierre formal)
- **Especificación v4.0:** secciones 07, 08, 12, 18, 21, 23 y 24

## Contexto

Con el contrato seguro `VM ↔ AOT` (`ADR-0032`), los prototipos duales
Cranelift/LLVM verificados (`ADR-0033`) y la decisión empírica de backend por
defecto (`ADR-0034`, LLVM IR + `clang`, con `--backend cranelift` opt-in),
resta cerrar la integración visible de Fase 6 y documentar la comparativa
auditada frente al intérprete `T1 @nbc` y a los tres motores de referencia
fijados en `ADR-0031`.

## Opciones consideradas

### Opción A: enlazar `negu-aot` dentro de `negu-cli` (descartada)

- Arrastraría el backend AOT (y en su caso las 45 dependencias de Cranelift) al
  workspace raíz, violando los invariantes de cero dependencias y no inclusión
  en perfiles por defecto (`AGENTS.md` §§3.7 y 9).

### Opción B: delegar `negu build --target native` a un binario acompañante opcional `negu-aot` (adoptada)

- Mantiene `negu-cli`, `negu-engine` y `libnegu` sin cambios en sus
  dependencias ni aumento de tamaño por AOT (`Cargo.lock` raíz = `0` crates
  externos).
- `negu build <archivo.js|archivo.nbc> --target native [--backend cranelift|llvm] [--opt 0|2|3|z] [-o <salida>]`
  valida y verifica `.nbc` con `negu-engine`, localiza `negu-aot` en orden
  determinista (`NEGU_AOT_BIN` → directorio de `current_exe()` →
  `backends/negu-aot/target/{release,debug}/` → `PATH`), y si no existe
  devuelve un error claro en español indicando cómo compilarlo.
- Rechaza `--backend` y `--opt` cuando `--target bytecode`.

## Decisión

Se adopta la **Opción B**, se añade el trabajo independiente `verify-aot` en
`.github/workflows/ci.yml` (sin alterar los trabajos P0, Go SDK ni Miri) y se
declara **cerrada la Fase 6** sin deudas pendientes de su alcance.

## Evidencia

### Comparativa unificada: Negu T1 `@nbc` vs. Negu AOT (`ADR-0034`) y motores C/C++ (`ADR-0031`)

> **Nota metodológica estricta (`AGENTS.md` §7):** las columnas *Negu T1 `@nbc`*,
> *Negu AOT CL `-O2`*, *Negu AOT LL `-O2`* y *Negu AOT LL `-O3`* provienen de
> la corrida `benchmarks/experiments/aot-compare.sh` (`ADR-0034`, `rss-run`,
> `n=30` en `startup`, `n=10` en el resto, commit `70925d7` + optimizaciones).
> Las columnas de *QuickJS-ng v0.19.0*, *MicroQuickJS (`7dbcb77`)* y *Static
> Hermes (`2d30846`)* provienen de la corrida fuente de `negu-lab` publicada en
> `ADR-0031` (commit `703c7be`, mismo hardware y `rss-run`, pero **modo fuente**
> y **medición previa** — no se mezclan cifras en un promedio único).

| Carga | Negu T1 `@nbc` (`ADR-0034`) | Negu AOT CL `-O2` (`ADR-0034`) | Negu AOT LL `-O2` (`ADR-0034`) | Negu AOT LL `-O3` (`ADR-0034`) | QuickJS-ng fuente (`ADR-0031`) | MicroQuickJS fuente (`ADR-0031`) | Static Hermes fuente (`ADR-0031`) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `startup` | 1.53 ms (3.71 MiB) | 1.55 ms (3.48 MiB) | **1.53 ms** (3.56 MiB) | 1.69 ms (3.56 MiB) | 1.21 ms (3.54 MiB) | 0.73 ms (1.97 MiB) | 3.43 ms (11.84 MiB) |
| `fibonacci` | 122.26 ms (3.70 MiB) | 16.17 ms (3.52 MiB) | 16.43 ms (3.49 MiB) | **13.87 ms** (3.48 MiB) | 30.97 ms (3.53 MiB) | 25.23 ms (1.93 MiB) | 22.51 ms (11.90 MiB) |
| `arithmetic-loop` | 2776.83 ms (3.71 MiB) | 347.64 ms (3.56 MiB) | 310.01 ms (3.57 MiB) | **309.99 ms** (3.52 MiB) | 226.80 ms (3.51 MiB) | 247.93 ms (1.96 MiB) | 366.70 ms (11.92 MiB) |
| `string-build` | 29.78 ms (7.33 MiB) | 10.91 ms (7.00 MiB) | 10.84 ms (6.96 MiB) | **10.11 ms** (7.09 MiB) | 7.27 ms (3.77 MiB) | 1219.0 ms (65.71 MiB) | 8.73 ms (14.52 MiB) |
| `array-ops` | 721.51 ms (16.89 MiB) | 547.78 ms (16.53 MiB) | 548.48 ms (16.53 MiB) | **534.90 ms** (16.49 MiB) | 312.40 ms (26.41 MiB) | 389.05 ms (25.47 MiB) | 662.44 ms (20.75 MiB) |
| `object-shapes` | 199.66 ms (21.00 MiB) | 84.34 ms (20.88 MiB) | **83.35 ms** (20.85 MiB) | 84.33 ms (20.84 MiB) | 101.61 ms (32.64 MiB) | 48.21 ms (32.59 MiB) | 42.32 ms (34.04 MiB) |
| `closures` | 194.83 ms (4.04 MiB) | 35.25 ms (3.99 MiB) | 34.51 ms (3.92 MiB) | **32.25 ms** (3.94 MiB) | 29.47 ms (3.76 MiB) | 23.01 ms (2.10 MiB) | 29.88 ms (12.08 MiB) |
| `app-bundle` | 2.82 ms (4.29 MiB) | 3.88 ms (5.64 MiB) | 2.93 ms (4.70 MiB) | **2.69 ms** (4.63 MiB) | 7.26 ms (4.19 MiB) | 17.15 ms (2.71 MiB) | 31.05 ms (17.28 MiB) |

Lectura honesta del avance:

- **Frente a `T1 @nbc`:** Negu AOT acelera **8.96×** `arithmetic-loop`,
  **8.81×** `fibonacci`, **6.04×** `closures`, **2.95×** `string-build`,
  **2.40×** `object-shapes` y **1.35×** `array-ops`, manteniendo o reduciendo
  ligeramente el pico RSS.
- **Tamaños sin contaminación en el binario base:** `negu` (`release`, CLI por
  defecto tras integrar `--target native`) mide `2 194 216 B` (`2.09 MiB`, `+0`
  dependencias externas en `Cargo.lock` raíz), frente a `2 105 088 B` en
  `ADR-0031` (`+89 128 B` por los ganchos seguros `crates/negu-vm/src/aot.rs` y
  el lanzador CLI `Command` hacia `negu-aot`). El compilador `negu-aot`
  LLVM-only mide `1 360 512 B` (`0` crates Rust), la variante con Cranelift
  mide `7 905 472 B` (`release`) / `2 951 392 B` (`release-size`) y los
  ejecutables nativos pequeños pesan `~7.12 MiB` (incluyen el runtime completo
  para fallback interpretado).
- **Límites y alcance fuera de Fase 6 (Fase 7+):** no se implementan todavía
  **T2 Baseline JIT**, **GC generacional / T3 Optimizing JIT**, **`Intl` con
  CLDR completo** ni la conformidad completa de `tc39/test262` (línea base
  vigente en `ADR-0031`: `10 366` / `11 151`, `0 crashed`).

## Consecuencias

- El usuario puede compilar scripts `.js` o bytecode `.nbc` a ejecutables
  nativos desde `negu build --target native` cuando `negu-aot` está compilado.
- La integración en CI (`verify-aot`) valida continuamente formato, `clippy`,
  build `--no-default-features`, suite diferencial `8/8 + 7/7` y ejecución real
  del binario generado por `negu build --target native`.
- Todas las decisiones abiertas de la especificación v4.0 (§24 / `AGENTS.md` §4)
  quedan cerradas (`ADR-0006`, `0007`, `0008`, `0009`, `0011`, `0017`, `0023`
  y `0034`).
