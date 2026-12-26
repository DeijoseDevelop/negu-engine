# ADR-0047: Validación diferencial contra QuickJS-ng, ratchet Test262 y auditoría de conformidad

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Autoría:** equipo de Negu Engine

## Contexto

Una evaluación externa señaló con razón que las pruebas unitarias internas no
impedían errores silenciosos en JavaScript básico ni respaldaban expresiones
como «ES5 + núcleo ES6+» o «sin deudas pendientes» cuando Test262 rondaba el
30 %. Tras corregir la seguridad de pila nativa (`ADR-0043`), la semántica base
(`ADR-0044`), los builtins esenciales y herencia (`ADR-0045`), y la sintaxis
ES2020/`Date`/`poll_jobs` (`ADR-0046`), es necesario fijar salvaguardas
automáticas en CI, volver a medir Test262 y `negu-lab`, y documentar el estado
real del motor antes de iniciar la Fase 7.

## Opciones consideradas

1. **Confiar solo en `semantics_regression.rs` y ejecuciones manuales de Test262:**
   - Ventaja: cero tiempo adicional de CI.
   - Coste: sin oráculo externo ni protección automática contra regresiones en
     subconjuntos ya corregidos de Test262.
2. **Corpus diferencial byte a byte contra QuickJS-ng `v0.19.0`, passlist de
   regresión Test262 en CI (`--check-passlist`), re-medición completa y
   documentación transparente de brechas:**
   - Ventaja: detecta regresiones semánticas en segundos (`0.35 s` la passlist,
     `<1 s` el corpus diferencial) y sustituye afirmaciones infladas por cifras
     reproducibles.
   - Coste: añade el trabajo `verify-differential-qjs` en CI (compila
     `quickjs-ng v0.19.0` con `cmake` y clona `tc39/test262`).

## Decisión

Se adopta la **opción 2**:

- **`tests/differential/corpus.js`:** 15 secciones deterministas (44 líneas de
  salida) cubriendo cada caso señalado por la revisión externa y las
  correcciones de `ADR-0043`–`ADR-0046` (usando marcas de tiempo fijas en
  `Date`). Verificado con `diff -u` vacío (`0 B`) entre `quickjs-ng v0.19.0`,
  `negu run` y `negu build --target native` (`42/50` funciones nativas AOT).
  - **Discrepancia documentada en `quickjs-ng v0.19.0`:** en
    `for (let i = 0; i < 3; i++) { fns.push(() => i); if (i === 1) { i = 10; continue; } }`,
    ECMA-262 §14.7.4.3, Node.js/V8 y Negu Engine producen `0,10`, mientras que
    `quickjs-ng v0.19.0` produce `0,11` (sin `continue`, los tres producen
    `0,10`). El caso con `continue` + mutación se mantiene en
    `crates/negu-engine/tests/semantics_regression.rs` y el corpus diferencial
    prueba mutación sin `continue` y `continue` sin mutación por separado.
- **Ratchet Test262:** se añaden `--write-passlist` y `--check-passlist` a
  `conformance/test262-runner/src/main.rs` y se incluye `built-ins/Date` en
  `dirs_expanded` (`conformance/test262.toml`, 31 directorios). Se cura
  `conformance/regression_passlist.txt` con `432` pruebas reales repartidas en
  23 categorías clave.
- **CI (`.github/workflows/ci.yml`):** nuevo trabajo
  `verify-differential-qjs` que compila `quickjs-ng v0.19.0`, verifica `diff -u`
  vacío en `tests/differential/corpus.js` y ejecuta
  `negu-test262 run --check-passlist conformance/regression_passlist.txt`.
- **Documentación honesta:** `README.md` y `AGENTS.md` §2 retiran «sin deudas
  pendientes» en materia de conformidad ECMAScript y publican los porcentajes
  reales de Test262 y las brechas aún abiertas antes de la Fase 7.

## Evidencia

Entorno: `AMD Ryzen 7 7730U`, Linux `x86_64` (`7.0.0-56-generic`),
`rustc 1.97.1`, `gcc 15.2.0`, `tc39/test262` (`3bdf15a6e251`),
`quickjs-ng v0.19.0` (`1be9d97be830`).

### Test262 antes vs. después (`0 crashed` en todas las corridas)

| Suite | Antes (`ADR-0031` + `split`) | Después (`ADR-0047`) | Variación | % sobre ejecutadas |
| --- | ---: | ---: | ---: | ---: |
| 17 dirs base | 10 390 / 19 821 / 1 051 | **12 770 / 17 441 / 1 051** | **+2 380** | 34.4% → **42.3%** |
| 30 → 31 dirs ampliados | 11 175 / 25 359 / 1 052 | **14 578 / 22 570 / 1 052** | **+3 403** (`+3 042` sin `Date`) | 30.6% → **39.2%** |
| `built-ins/Date` (nuevo) | — | **361 / 253 / 0** | nuevo | **58.8%** |

Ratchet: `negu-test262 run --check-passlist conformance/regression_passlist.txt`
→ **`432/432` aprobadas, `0` regresiones (`0.352 s`)**.

### Paridad diferencial (`tests/differential/corpus.js`)

- `quickjs-ng v0.19.0` vs. `negu run`: **44/44 líneas, diff `0 B`**.
- `quickjs-ng v0.19.0` vs. `negu build --target native` (`42/50` nativas): **44/44 líneas, diff `0 B`**.

### Impacto en `negu-lab` (`20261225T232601Z` → `20261226T034141Z`, T1)

| Carga | Antes (`negu`) | Después (`negu`) | RSS antes → después | `quickjs-ng v0.19.0` |
| --- | ---: | ---: | ---: | ---: |
| `startup` | 1.57 ms | 1.90 ms | 4.07 → 4.01 MiB | 1.35 ms (3.40 MiB) |
| `fibonacci` | 113.15 ms | 120.65 ms | 4.07 → 3.98 MiB | 33.09 ms (3.35 MiB) |
| `arithmetic-loop` | 2.880 s | 2.904 s | 4.06 → 4.01 MiB | 234.02 ms (3.38 MiB) |
| `arithmetic-loop@nbc` | 2.828 s | 3.149 s | 3.76 → 3.56 MiB | 240.79 ms (3.08 MiB) |
| `string-build` | 30.46 ms | 35.44 ms | 7.60 → 7.73 MiB | 8.44 ms (3.66 MiB) |
| `array-ops` | 716.62 ms | 809.09 ms | 17.32 → 17.33 MiB | 327.68 ms (26.14 MiB) |
| `object-shapes` | 199.69 ms | 230.90 ms | 21.36 → 21.41 MiB | 111.34 ms (32.59 MiB) |
| `closures` | 192.15 ms | 200.32 ms | 4.44 → 4.50 MiB | 35.38 ms (3.74 MiB) |
| `app-bundle` | 7.09 ms | 7.95 ms | 7.01 → 7.64 MiB | 8.03 ms (4.12 MiB) |

Validación cruzada `8/8` idéntica en todas las series (`negu` y `quickjs-ng`).
Tamaños de binarios (`release`): `negu` `2 392 040 B` (`2.28 MiB`), `libnegu.so`
`2 213 312 B` (`2.11 MiB`), ejemplo aislado `nano` `1 081 248 B` (`1.03 MiB`,
verificado con `check-nano-symbols.sh`).

### Auditoría de invariantes

- Dependencias externas en `Cargo.lock` raíz: `0`.
- `unsafe` real presente únicamente en `crates/negu-ffi/src/abi.rs` y
  `backends/negu-aot/crates/negu-aot-rt/src/abi.rs`.
- Marcas de agua en los últimos commits: `0`.

## Consecuencias

- **Más fácil:** detectar regresiones semánticas básicas de inmediato en CI y
  comunicar con rigor el progreso real de conformidad ECMAScript.
- **Coste asumido:** ligero aumento de tiempo en algunas cargas T1 (por
  ejemplo `array-ops` `+12.9%`, `object-shapes` `+15.6%`) debido a los chequeos
  semánticos correctos (TDZ, `for (let)` por iteración, guarda nativa, `Date` y
  `def_native` enraizado). La optimización corresponde a la Fase 7+.
- **Brechas abiertas antes de Fase 7+:** conformidad ECMAScript todavía en
  progreso (`42.3%` base / `39.2%` ampliada), `Date` solo en UTC-0 sin zonas
  horarias locales/IANA, compleción parcial de `TypedArray` (`61/1453`),
  `RegExp` (`400/1897`), `Error` (`27/93`), `Promise` (`188/736`), modo estricto
  y detalles de `Proxy`/generadores (`.return()`). La brecha de velocidad frente
  a QuickJS-ng en bucles e intérpretes sigue siendo amplia (`~3.6×–12.4×` en
  T1 según carga).
