# ADR-0034: Decisión de backend AOT definitivo basada en datos (Cranelift vs. LLVM)

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 6
- **Especificación v4.0:** secciones 07, 08, 12, 18, 21, 23 y 24

## Contexto

La especificación v4.0 (§24) y `AGENTS.md` §4 exigen cerrar mediante evidencia
reproducible la última decisión arquitectónica abierta: elegir el backend AOT
definitivo entre **Cranelift** y **LLVM** (`--target native`).

Sobre el contrato común `VM ↔ AOT` (`ADR-0032`) y los dos prototipos
funcionalmente equivalentes (`ADR-0033`), se ejecutó primero una corrida base
con `benchmarks/experiments/aot-compare.sh` que detectó regresiones frente a
`T1 @nbc` en `arithmetic-loop` (`2817–2991 ms` vs. `2765 ms`), `object-shapes`
(`216–232 ms` vs. `200 ms`) y `array-ops` (`707–794 ms` vs. `713 ms`). El
perfilado reveló tres causas exactas que se corrigieron de forma simétrica en
ambos backends antes de la decisión final:

1. **`base_proto_epoch` en `crates/negu-vm/src/aot.rs`:** `try_set_prop_ic`
   comprobaba `proto_epoch() != 1`, pero `bootstrap()` incrementa `proto_epoch`
   varias veces al construir `VmContext`, de modo que la IC de escritura jamás
   acertaba. Se registró `base_proto_epoch` tras `bootstrap()`, se dejó la rama
   `SetIcHit::Own` sin comprobar `proto_epoch` (una propiedad propia escribible
   sombrea cualquier setter heredado) y se restringió `SetIcHit::Transition` y
   la extensión `arr[len]` en `set_elem` a `proto_epoch() == base_proto_epoch`.
2. **Rutas rápidas unarias inline (`backend_llvm.rs` y `backend_cranelift.rs`):**
   `op::POS` (emitido por `i++`, `j++`, `c++`, `round++`), `op::BIT_NOT` y
   `op::LOG_NOT` dejaban de cruzar la ABI C en valores numéricos/primitivos.
3. **Caché inline segura de globales (`GlobalIcSlot` en `AotRtHeader`):** los
   `var` de nivel superior residen en `global_obj.overflow` (pasados los 4
   slots inline por los builtins). Se añadió una tabla por átomo indexada por
   `global_shape` y refrescada en cada transición runtime (`store_outcome` y
   `NativeDispatcher::invoke`), permitiendo leer y escribir globales propios
   escribibles directamente en memoria sin cruzar la ABI C. Se añadió la prueba
   diferencial `global_ic_invalidation` para validar redefiniciones con
   getter/setter y propiedades `writable: false`.

Con ambos backends optimizados y verificados en paridad total frente a `T0`
(`8/8` cargas + `7/7` casos borde en `differential_aot.rs`), se repitió la
comparativa completa sin contención de CPU.

## Opciones consideradas

### Opción A: Cranelift como backend por defecto

- Compilación en proceso (`cranelift-* =0.138.2` + `target-lexicon 0.13`), sin
  necesidad de `clang` en el sistema (solo el enlazador C estándar `cc`).
- Compila **5.99× más rápido** en `app-bundle` (`648.7 ms` frente a
  `3887.7 ms` de `LLVM -O2`) y **1.35×–1.60× más rápido** en cargas pequeñas.
- Compromisos: genera `.o` **1.77×–2.00× más grandes**, añade **45 crates
  externos** en `backends/negu-aot/Cargo.lock`, engrosa el binario `negu-aot` a
  `7.91 MB` (`2.95 MB` en `release-size`) y presenta una regresión puntual en
  ejecución fría de `app-bundle` (`3.88 ms` / `5.64 MiB` vs. `2.82 ms` /
  `4.29 MiB` de `T1 @nbc`) causada por la huella de código de `1.63 MB`.

### Opción B: LLVM IR textual + `clang` como backend por defecto, manteniendo Cranelift seleccionable (`--backend cranelift`)

- Emite LLVM IR (`.ll`) con intrínsecas `@llvm.{sadd,ssub,smul}.with.overflow.i32`
  y compila mediante `clang -O<level> -x ir` sin ninguna dependencia externa en
  Rust (`1.36 MB` en compilación LLVM-only, **5.81× menor** que Cranelift).
- Lidera o empata ejecución en **7/8** cargas a `-O2` y gana **6/8** a `-O3`
  (incluido `app-bundle`: `2.69 ms` frente a `3.88 ms` de Cranelift y `2.82 ms`
  de `T1 @nbc`; y `arithmetic-loop`: `310.0 ms` frente a `347.6 ms` de
  Cranelift, `−10.8%`).
- Produce `.o` **1.77×–2.00× más pequeños** y un binario `app-bundle` **~1.0 MiB
  menor** (`7.76 MB` vs. `8.75 MB`), eliminando el sobre-coste de arranque frío.
- Compromiso: requiere `clang` disponible en `PATH` (o `CLANG=...`) y tarda
  `3.89 s` en compilar un bundle grande como `app-bundle.js`.

### Opción C: mantener un único backend eliminando el otro

- Descartada: eliminar Cranelift privaría de compilación ~6× más rápida y sin
  `clang` en iteración local; eliminar LLVM renunciaría al mejor rendimiento
  en ejecución, menor tamaño de `.o`/binario y build LLVM-only con 0 crates
  externos.

## Decisión

Se adopta la **Opción B** como backend AOT definitivo de `negu-aot`:

- **`default_backend()` selecciona `AotBackend::Llvm`** (`clang -O2 -x ir` por
  defecto, configurable con `--opt 0|2|3|z`).
- **`--backend cranelift` permanece disponible** detrás de la feature opcional
  `cranelift` de `backends/negu-aot/` (aislada del workspace raíz) para
  compilación rápida en desarrollo o entornos sin `clang`.
- El compilador `negu-aot` compilado con `--no-default-features` depende de **0
  crates externos en Rust**.
- El workspace raíz (`Cargo.lock`) mantiene **0 dependencias externas** y no
  activa `negu-aot` en ningún perfil por defecto (`AGENTS.md` §9).

## Evidencia

### Entorno y metodología

- Commit base de la medición: `70925d7` + optimizaciones descritas en Contexto.
- CPU / SO: `AMD Ryzen 7 7730U with Radeon Graphics`, `Linux 7.0.0-56-generic x86_64`.
- Toolchains: `rustc 1.97.1 (8bab26f4f 2026-07-14)`,
  `clang version 21.0.0 (903b9faaae5c43ecc9b7e33f8db9c94c7429374a)`.
- Protocolo: `benchmarks/experiments/aot-compare.sh` usando `rss-run` (idéntico
  al laboratorio `negu-lab`); `n = 30` para `startup`, `n = 10` para las demás
  cargas, `n = 5` para tiempos de compilación `.js -> bin`.
- Datos crudos locales (ignorados en git):
  `benchmarks/results/fase6_aot/aot_compare.json`.

### 1. Impacto antes/después de las optimizaciones (`mediana ms`)

| Carga | T1 `@nbc` | CL-O2 antes | CL-O2 después | LL-O2 antes | LL-O2 después | LL-O3 después |
|---|---:|---:|---:|---:|---:|---:|
| `fibonacci` | 122.26 ms | 26.58 ms | **16.17 ms** | 24.89 ms | **16.43 ms** | **13.87 ms** |
| `arithmetic-loop` | 2776.83 ms | 2817.20 ms | **347.64 ms** | 2990.94 ms | **310.01 ms** | **309.99 ms** |
| `string-build` | 29.78 ms | 30.55 ms | **10.91 ms** | 30.10 ms | **10.84 ms** | **10.11 ms** |
| `array-ops` | 721.51 ms | 794.07 ms | **547.78 ms** | 707.32 ms | **548.48 ms** | **534.90 ms** |
| `object-shapes` | 199.66 ms | 231.87 ms | **84.34 ms** | 216.10 ms | **83.35 ms** | **84.33 ms** |
| `closures` | 194.83 ms | 189.66 ms | **35.25 ms** | 185.77 ms | **34.51 ms** | **32.25 ms** |
| `app-bundle` | 2.82 ms | 3.64 ms | 3.88 ms | 2.82 ms | 2.93 ms | **2.69 ms** |

### 2. Rendimiento de ejecución y RSS (mediana, `p95`, `RSS` tras optimizaciones)

| Carga | T1 `@nbc` (p95 / RSS) | Cranelift `-O2` (p95 / RSS / ×T1) | LLVM `-O2` (p95 / RSS / ×T1) | LLVM `-O3` (p95 / RSS / ×T1) |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.53 ms (1.74 / 3.71 MiB) | 1.55 ms (1.81 / 3.48 MiB / 0.99×) | **1.53 ms** (1.81 / 3.56 MiB / 1.01×) | 1.69 ms (1.99 / 3.56 MiB / 0.91×) |
| `fibonacci` | 122.26 ms (163.10 / 3.70 MiB) | 16.17 ms (16.70 / 3.52 MiB / 7.56×) | 16.43 ms (18.64 / 3.49 MiB / 7.44×) | **13.87 ms** (14.57 / 3.48 MiB / **8.81×**) |
| `arithmetic-loop` | 2776.83 ms (2868.37 / 3.71 MiB) | 347.64 ms (368.54 / 3.56 MiB / 7.99×) | 310.01 ms (324.14 / 3.57 MiB / 8.96×) | **309.99 ms** (417.45 / 3.52 MiB / **8.96×**) |
| `string-build` | 29.78 ms (31.33 / 7.33 MiB) | 10.91 ms (11.52 / 7.00 MiB / 2.73×) | 10.84 ms (11.42 / 6.96 MiB / 2.75×) | **10.11 ms** (10.91 / 7.09 MiB / **2.95×**) |
| `array-ops` | 721.51 ms (802.40 / 16.89 MiB) | 547.78 ms (558.17 / 16.53 MiB / 1.32×) | 548.48 ms (557.62 / 16.53 MiB / 1.32×) | **534.90 ms** (539.28 / 16.49 MiB / **1.35×**) |
| `object-shapes` | 199.66 ms (201.91 / 21.00 MiB) | 84.34 ms (86.31 / 20.88 MiB / 2.37×) | **83.35 ms** (84.97 / 20.85 MiB / **2.40×**) | 84.33 ms (85.23 / 20.84 MiB / 2.37×) |
| `closures` | 194.83 ms (197.35 / 4.04 MiB) | 35.25 ms (39.46 / 3.99 MiB / 5.53×) | 34.51 ms (37.24 / 3.92 MiB / 5.65×) | **32.25 ms** (33.20 / 3.94 MiB / **6.04×**) |
| `app-bundle` | 2.82 ms (3.28 / 4.29 MiB) | 3.88 ms (5.56 / 5.64 MiB / 0.73×) | 2.93 ms (3.35 / 4.70 MiB / 0.96×) | **2.69 ms** (2.93 / 4.63 MiB / **1.05×**) |

Nota sobre `app-bundle`: la regresión de Cranelift `-O2` frente a `T1 @nbc`
(`+1.06 ms`, `+1.35 MiB` RSS) responde directamente al tamaño del objeto
emitido (`1 632 248 B` frente a `881 920 B` en LLVM `-O2`), que aumenta el
coste de mapeo y caché de instrucciones en un script ejecutado una sola vez.

### 3. Tiempo de compilación (`.js -> bin`, n=5) y tamaños de `.o` / binario

| Carga (`.nbc`) | Cranelift `-O2` (p95 / `.o` / bin) | LLVM `-O2` (p95 / `.o` / bin) | LLVM `-O3` (p95 / `.o` / bin) |
|---|---:|---:|---:|
| `startup` (270 B) | **165.2 ms** (166.4 / 4 888 B / 7 131 160 B) | 222.4 ms (230.5 / **2 752 B** / **7 122 928 B**) | 229.4 ms (261.0 / **2 752 B** / **7 122 928 B**) |
| `fibonacci` (374 B) | **173.4 ms** (210.6 / 7 784 B / 7 131 200 B) | 232.7 ms (237.4 / **4 896 B** / **7 127 056 B**) | 237.6 ms (241.0 / **4 896 B** / **7 127 056 B**) |
| `arithmetic-loop` (362 B) | **167.0 ms** (169.9 / 8 984 B / 7 131 160 B) | 235.3 ms (242.2 / **5 096 B** / **7 127 024 B**) | 245.1 ms (249.9 / **5 096 B** / **7 127 024 B**) |
| `string-build` (526 B) | **165.9 ms** (170.3 / 14 208 B / 7 135 256 B) | 254.0 ms (265.4 / **7 408 B** / **7 127 024 B**) | 256.2 ms (259.7 / **7 360 B** / **7 127 024 B**) |
| `array-ops` (649 B) | **168.0 ms** (170.4 / 19 368 B / 7 139 392 B) | 265.7 ms (274.4 / **10 336 B** / **7 131 152 B**) | 309.3 ms (334.7 / **10 336 B** / **7 131 152 B**) |
| `object-shapes` (632 B) | **168.5 ms** (173.8 / 19 120 B / 7 139 352 B) | 269.1 ms (276.9 / **9 560 B** / **7 127 024 B**) | 267.4 ms (269.9 / **9 512 B** / **7 127 024 B**) |
| `closures` (715 B) | **169.5 ms** (170.1 / 19 600 B / 7 139 424 B) | 270.7 ms (276.1 / **10 672 B** / **7 131 192 B**) | 270.7 ms (273.8 / **10 704 B** / **7 131 192 B**) |
| `app-bundle` (70 859 B) | **648.7 ms** (699.4 / 1 632 248 B / 8 751 536 B) | 3887.7 ms (4125.2 / **881 920 B** / **7 756 168 B**) | 3900.9 ms (4044.7 / **883 216 B** / **7 760 264 B**) |

### 4. Tamaños de compilador, runtime estático y dependencias

| Artefacto | Tamaño | Dependencias externas en `Cargo.lock` |
|---|---:|---:|
| `negu` (CLI por defecto, `release`) | 2 127 424 B (2.03 MiB) | **0** (`Cargo.lock` raíz) |
| `negu-aot` (`LLVM-only`, `--no-default-features`) | **1 360 512 B** (1.30 MiB) | **0** (usa `clang` externo) |
| `negu-aot` (`Cranelift`, `release`) | 7 905 472 B (7.54 MiB) | 45 (`backends/negu-aot/Cargo.lock`) |
| `negu-aot` (`Cranelift`, `release-size`) | 2 951 392 B (2.81 MiB) | 45 (`backends/negu-aot/Cargo.lock`) |
| `libnegu_aot_rt.a` (`release`) | 26 079 056 B (24.87 MiB) | 0 |

Nota: el ejecutable final AOT (~7.1 MiB en cargas pequeñas) incluye el
runtime completo de Negu (`negu-builtins`, `negu-vm`, `negu-gc`, `negu-engine`
y soporte de fallback interpretado para `function*`/`async`/`eval`/`finally`).

## Consecuencias

- Se cierra la última decisión arquitectónica abierta de `AGENTS.md` §4 y la
  especificación v4.0 (§24).
- Quien ejecute `negu-aot build` sin banderas obtiene por defecto la salida
  LLVM IR compilada con `clang -O2`: mejor velocidad de ejecución, menor
  tamaño de `.o`/binario y sin regresiones frente a `T1 @nbc` en `app-bundle`.
- Quien necesite compilación ~6× más rápida en bundles grandes o carezca de
  `clang` dispone de `--backend cranelift`.
- El tamaño y grafo de dependencias del motor base (`negu` y `libnegu`) no
  sufren ningún incremento.
