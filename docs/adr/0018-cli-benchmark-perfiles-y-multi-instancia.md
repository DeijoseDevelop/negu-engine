# ADR-0018: CLI `negu benchmark`, perfiles de compilación y estudio multi-instancia

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 4
- **Especificación v4.0:** §§17, 19, 21, 22, 23

## Contexto

Para cerrar la Fase 4 el CLI `negu` necesita exponer límites por ejecución
(`--heap-limit`, `--stack-limit`, `--budget`), generación compacta de bytecode
(`--strip-debug`) y un subcomando reproducible `negu benchmark` conforme a la
disciplina de medición de `AGENTS.md` §7 (separando fuente de bytecode,
reportando mediana, desviación estándar, p95/p99, mínimo/máximo y estadísticas
del heap). Además, la especificación exige perfiles aditivos de compilación y
mediciones reales de tamaño binario y densidad multi-instancia.

## Opciones consideradas

### Opción A: parser manual en `negu-cli` + perfiles aditivos `release-size`/`release-fast`

- Cero dependencias externas (sin `clap` ni `serde`).
- Añade `[profile.release-size]` (`opt-level = "z"`, `lto = "fat"`,
  `codegen-units = 1`, `strip = true`, `panic = "abort"`) y
  `[profile.release-fast]` (`opt-level = 3`, `lto = "fat"`,
  `codegen-units = 1`) en `Cargo.toml`, conservando `[profile.release]` intacto
  (`panic = "unwind"`).
- Incluye el ejemplo reproducible `crates/negu-engine/examples/multi_instance.rs`
  con tres modos (`empty`, `shared`, `separate`) medidos con `rss-run`.

### Opción B: añadir `clap` + `serde_json` y cambiar `[profile.release]` a `panic = "abort"`

- Añade dependencias externas (coste de compilación y tamaño binario sin
  necesidad real para 4 subcomandos).
- Cambiar el perfil `release` por defecto a `panic = "abort"` rompería el
  contrato de `catch_unwind` → `NEGU_ERR_PANIC` de `libnegu` (`ADR-0017`).

## Decisión

Se adopta la **Opción A**:

1. **Perfiles aditivos:**
   - `release` (`panic = "unwind"`): perfil obligatorio para los artefactos
     distribuibles de `libnegu`, porque preserva `catch_unwind` en la frontera
     ABI C (`ADR-0017`).
   - `release-size` (`panic = "abort"`, `opt-level = "z"`, `lto = "fat"`,
     `strip = true`): orientado a binarios CLI y despliegues embebidos mínimos
     donde no se requiera capturar pánicos a través de `libnegu`.
   - `release-fast` (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`):
     perfil de máximo rendimiento para laboratorio y despliegues dedicados.
2. **CLI completo sin dependencias externas (`crates/negu-cli/src/main.rs`):**
   - `negu run <archivo.js|archivo.nbc> [--heap-limit <bytes|K|M>] [--stack-limit <frames>] [--budget <instrucciones>]`
   - `negu build <archivo.js> --target <bytecode|native> [-o <salida.nbc>] [--strip-debug]` (`--target native` falla explícitamente remitiendo a Fase 6).
   - `negu inspect <archivo.nbc>` (resumen de cabecera/secciones + desensamblado).
   - `negu benchmark <archivo.js|archivo.nbc> [--runs N] [--warmup W] [--mode source|bytecode|both] [--budget N] [--heap-limit <bytes|K|M>] [--json <salida.json>]`.
3. **Estudio multi-instancia:** se documenta la línea base medida sin optimizar
   el runtime en Fase 4; el compartido de `AtomTable`/`ShapeTable` semilla y
   compactación de `LoadedModule` queda registrado para Fase 5+.

## Evidencia

### Entorno y datos crudos

- Commit base: `8bec1523edcddb60e74ba29e5701c07c01e52d31`
- Compilador: `rustc 1.97.1 (8bab26f4f 2026-07-14)`
- SO / CPU: `Linux 7.0.0-56-generic x86_64 GNU/Linux` — `AMD Ryzen 7 7730U with Radeon Graphics` (16 CPUs)
- Datos crudos (ignorados por git):
  - `benchmarks/results/fase4_sizes_20261225/` (`env.txt`, `sizes.csv`, `closures_bench.txt`, `closures_bench.json`, `app-bundle.{debug,compact}.nbc`)
  - `benchmarks/results/fase4_multi_instance_20261225/` (`stat_*.txt`, `runs_clean.csv`, `out_empty_*.txt`)

### Matriz de tamaños de artefactos

| Artefacto | Perfil | `compiler` | Tamaño exacto |
|---|---|---:|---:|
| `negu` | `release` | sí | 1 351 616 B (1.29 MiB) |
| `negu` | `release-size` | sí | 756 288 B (738.6 KiB, −44.0%) |
| `libnegu.so` | `release` | sí | 1 299 800 B (1.24 MiB) |
| `libnegu.so` | `release-size` | sí | 851 112 B (831.2 KiB, −34.5%) |
| `libnegu.so` | `release` | no | 855 744 B (835.7 KiB) |
| `libnegu.so` | `release-size` | no | 615 784 B (601.4 KiB, −28.0%) |
| `libnegu.a` | `release` | sí | 24 194 836 B (23.07 MiB) |
| `libnegu.a` | `release-size` | sí | 25 971 346 B (24.77 MiB) |
| `libnegu.a` | `release` | no | 23 102 022 B (22.03 MiB) |
| `libnegu.a` | `release-size` | no | 24 250 584 B (23.13 MiB) |
| `app-bundle.debug.nbc` | bytecode | con debug | 91 475 B (89.3 KiB) |
| `app-bundle.compact.nbc` | bytecode | `--strip-debug` | 70 859 B (69.2 KiB, −22.5%) |
| `closures.nbc` (via `negu benchmark`) | bytecode | con debug / `--strip-debug` | 979 B / 715 B (−27.0%) |

> **Nota sobre `libnegu.a`:** el archivo estático ronda 23–25 MiB porque Rust
> empaqueta `libstd` completa y metadatos/bitcode para LTO. Al enlazar un
> ejecutable final con eliminación de secciones muertas y `strip`, el coste de
> código efectivo es comparable al de `libnegu.so` (601 KiB–1.24 MiB según
> perfil y feature `compiler`).

### Salida verificada de `negu benchmark` (`closures.js`, 15 corridas, 3 warmup)

| Modo | Mediana | Stdev | p95 | p99 | Min | Max | Peak Heap | GC |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `source` | 203.258 ms | 26.902 ms | 220.994 ms | 303.807 ms | 195.148 ms | 303.807 ms | 157 768 B | 0 |
| `bytecode` | 204.140 ms | 28.732 ms | 263.639 ms | 276.714 ms | 190.232 ms | 276.714 ms | 157 768 B | 0 |

### Estudio multi-instancia (5 corridas por configuración vía `rss-run`)

Todos los valores `parent_maxrss_kib` quedaron en ≤ 1 536 KiB (muy por debajo
del RSS medido en todas las configuraciones). En `shared` y `separate` se
cargó y ejecutó `app-bundle.js` (`nbc_bytes=70 859 B`, resultado `426718`
idéntico en todas las instancias).

| Modo | N | RSS mediana (KiB) | RSS p95 (KiB) | Wall mediana (ms) | Wall p95 (ms) | Delta incremental / inst (KiB) |
|---|---:|---:|---:|---:|---:|---:|
| `empty` | 1 | 2 656.0 | 2 720 | 1.049 | 1.217 | — |
| `empty` | 10 | 3 168.0 | 3 168 | 1.475 | 1.665 | 56.89 |
| `empty` | 100 | 8 420.0 | 8 608 | 6.874 | 7.028 | 58.22 |
| `empty` | 1 000 | 61 820.0 | 61 920 | 63.909 | 65.641 | 59.22 |
| `shared` | 1 | 5 724.0 | 5 796 | 7.088 | 7.571 | — |
| `shared` | 10 | 7 200.0 | 7 248 | 11.483 | 12.474 | 164.00 |
| `shared` | 100 | 42 040.0 | 42 300 | 80.430 | 81.486 | 366.83 |
| `shared` | 1 000 | 392 796.0 | 392 912 | 740.262 | 760.479 | 387.46 |
| `separate` | 1 | 5 728.0 | 5 816 | 6.905 | 7.984 | — |
| `separate` | 10 | 8 092.0 | 8 132 | 16.003 | 16.626 | 262.67 |
| `separate` | 100 | 51 448.0 | 51 676 | 121.436 | 123.921 | 461.82 |

Lectura honesta de la línea base:

- Un `VmContext` vacío retiene `avg_alloc_b=5 456 B` en el heap administrado y
  consume **59.22 KiB/instancia** de RSS real (`0.064 ms`/instancia en `N=1000`).
- Compartir un único `Arc<VerifiedModule>` de `app-bundle.js` (`N=100`) ahorra
  **9 408 KiB (−95.0 KiB/instancia, −18.3% RSS)** y **−33.8% de tiempo** frente
  a `separate`.
- Los **328.2 KiB/instancia** adicionales de `shared` sobre `empty` provienen
  del heap vivo de `app-bundle.js` (`avg_alloc_b=140 669 B`), constantes string
  y `atom_map` por instancia en `LoadedModule`, `AtomTable`/`ShapeTable` por
  contexto y overhead de `malloc` en `BTreeMap`/`Vec`. No se trata de una fuga
  ni de copia del bytecode `.nbc`.

## Consecuencias

- El CLI queda completo para desarrollo, auditoría y benchmarks reproducibles
  sin depender de herramientas externas.
- `libnegu.so` sin compilador baja a **615.8 KiB** en `release-size` (855.7 KiB
  en `release` con `panic = "unwind"`).
- Queda identificada para Fase 5+ la oportunidad de reducir aún más el RSS
  multi-instancia compartiendo tablas semilla de átomos/shapes y deduplicando
  `string_consts` inmutables entre instancias.
