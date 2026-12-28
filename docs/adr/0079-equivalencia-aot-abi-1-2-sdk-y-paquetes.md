# ADR-0079: Equivalencia AOT, ABI C 1.2, alineación SDK y verificación de paquetes

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** Consolidación previa a Fase 7 (Entrega 4, Etapa K)
- **Especificación v4.0:** §§08, 12, 16, 17, 18, 21

## Contexto

La etapa K cierra la integración externa antes de dictaminar la apertura de la
Fase 7 (Etapa L). Aunque el backend opcional `backends/negu-aot/` (`ADR-0032`..
`ADR-0035`), la ABI C `1.1.0` (`ADR-0024`), los SDKs oficiales y el
empaquetado P0 (`ADR-0019`) ya existían, las etapas `A`–`J` añadieron
capacidades consultables (`CompiledCapabilities`, `ContextCapabilities`),
programas generacionales (`InstalledProgram`), errores no reanudables
(`Error::NonResumable`), `in`/`instanceof` con `Symbol.hasInstance` (`ADR-0076`)
y `RangeError: Maximum call stack size exceeded` atrapable en JS (`ADR-0048`).
Era necesario:

1. Garantizar paridad semántica estricta `T0 == T1 == Cranelift == LLVM` sobre
   `tests/differential/corpus.js` y casos de invalidación/presupuesto, con
   reporte explícito de funciones nativas vs. delegadas al intérprete.
2. Medir por separado la huella del compilador AOT (con y sin Cranelift),
   `libnegu_aot_rt.a`, `.o`, ejecutable enlazado (con y sin `--gc-sections`,
   con `strip` separado) y RSS de ejecución.
3. Extender la ABI C de forma aditiva (`1.2.0`) preservando llamadores `1.0.0` y
   `1.1.0`, incluidos clientes que comprueban `NEGU_ERR_STACK_OVERFLOW`.
4. Alinear un ejemplo completo `crear → capacidades → cargar/instalar →
   ejecutar → interrumpir → recuperar → destruir` en C11, C++17, Python 3 y Go.
5. Verificar el tarball P0 desempaquetado completamente fuera del árbol fuente
   (SHA-256, CLI, símbolos exportados, `pkg-config`, `CMake` y cliente ABI
   heredado).

## Opciones consideradas

### Opción A: AOT y ABI 1.2 aditivos con unificación de helpers VM (elegida)

- Extraer `Runner::eval_in` y `Runner::eval_instanceof` en `negu-vm` para
  reutilizar una sola fuente de verdad entre VM y AOT.
- Corregir `Heap::array_set` (incrementar `proto_epoch` al mutar un array
  prototipo) y la decodificación de sentinels internos (`Value::HOLE` y
  `Value::UNINITIALIZED`) exclusivamente en la frontera interna AOT, manteniendo
  `Value::from_raw_bits_checked` estricto en la ABI pública.
- Mantener `NeguEngineConfigV10` y `NeguEngineConfig` v1.1 intactos, añadir
  consultas/programas/errores estructurados versionados por `struct_size` en
  ABI `1.2.0`, y mapear `RangeError: Maximum call stack size exceeded` no
  capturado a `NEGU_ERR_STACK_OVERFLOW` (conservando el mensaje `RangeError` y
  su carácter atrapable en JS).

### Opción B: Reportar stack overflow como `NEGU_ERR_EXCEPTION` en ABI 1.2

- Fiel al tipo `Error::UncaughtException` de Rust, pero rompe clientes ABI
  `1.0`/`1.1` existentes (`c_abi.c:417`) que esperan
  `NEGU_ERR_STACK_OVERFLOW`.

### Opción C: Dejar la ABI en `1.1.0` y duplicar semántica en `negu-aot`

- Evita subir minor de ABI, pero oculta `InstalledProgram`, capacidades y
  errores estructurados a integradores C/C++/Python/Go y mantiene divergencias
  en `in`/`instanceof`, `globalThis` diccionario y presupuesto recursivo.

## Decisión

Se adopta la **Opción A**:

- **K1 (AOT LLVM por defecto y Cranelift alternativo):**
  - `Runner::eval_in` y `Runner::eval_instanceof` unifican `in`/`instanceof`
    (incluidos `Symbol.hasInstance`, proxies, privados e índices canónicos)
    entre VM y `negu-vm::aot`.
  - `aot::eq`, `aot::op_instanceof` y `aot::typeof_global` reciben `mod_id`,
    `fn_idx`, `site_pc`, `closure`, `this_val` y `budget` reales; `aot::unary`
    lanza `TypeError` en `+Symbol()`; `aot::set_prop` respeta modo sloppy en
    primitivos; `aot::get_elem` respeta prototipos con huecos cuando
    `proto_epoch != base_proto_epoch`; `aot::set_elem` comprueba arrays
    congelados.
  - `Heap::array_set` incrementa `proto_epoch` cuando `obj.is_proto()` es
    verdadero (`Array.prototype[0] = 99`).
  - `negu-aot-rt::abi::val` y `negu-vm::aot::decode_internal_bits` preservan
    `Value::HOLE` y `Value::UNINITIALIZED` en cruces internos AOT sin relajar
    `Value::from_raw_bits_checked` en la ABI pública.
  - `refresh_global_header` y `populate_global_ic` desactivan la caché
    `GlobalIcSlot` cuando `globalThis` usa shape diccionario.
  - `negu_aot_rt_frame_enter` descuenta 1 unidad de presupuesto por llamada
    nativa (con chequeo cooperativo de interrupción cada 1024 pasos).
  - `negu_aot_rt_call` respeta `fn_flags::STRICT | fn_flags::ARROW` en la ruta
    rápida nativo→nativo y delega `this_bits == u64::MAX` como `UNDEFINED` en
    la ruta lenta para que `Runner::push_call` aplique la regla exacta.
  - `negu-aot-mir` añade `FallbackReason::{code, detail}`; `negu-aot` añade
    `FunctionReport`, `BuildReport::{fallback_fns, functions, to_json}`,
    `--report-json <ruta>` y `--gc-sections` (`-ffunction-sections
    -fdata-sections` + `-Wl,--gc-sections` en Linux / `-Wl,-dead_strip` en
    macOS).
- **K2 (huella AOT medida por separado):** script reproducible
  [`benchmarks/experiments/k2-aot-footprint.sh`](../../benchmarks/experiments/k2-aot-footprint.sh)
  ejecutado bajo `scripts/limit-load.sh`.
- **K3 (ABI C `1.2.0` retrocompatible):**
  - Incremento `MINOR` `1.1.0 → 1.2.0` sin alterar `NeguEngineConfigV10`,
    `NeguEngineConfig` (1.1), `NeguHeapStats`, `NeguBuffer` ni `NeguValue`.
  - Nuevos estados aditivos: `NEGU_ERR_NON_RESUMABLE (15)` y
    `NEGU_ERR_INVALID_PROGRAM (16)`.
  - Nuevas estructuras versionadas por `struct_size` y alineación explícita sin
    relleno oculto: `NeguCompiledCapabilities` (`32 B`),
    `NeguContextCapabilities` (`88 B` en 64 bits), `NeguInstalledProgram`
    (`context_id`, `slot`, `generation`, `16 B`) y `NeguErrorInfo` (`40 B`).
  - Nuevos entrypoints `extern "C"` bajo `ffi_guard`:
    `negu_compiled_capabilities`, `negu_context_capabilities`,
    `negu_module_ref_count`, `negu_module_install`, `negu_program_invoke`,
    `negu_program_uninstall`, `negu_context_last_error_info` y
    `negu_context_clear_error`.
  - `map_error` conserva el `RangeError` atrapable dentro de JS (`ADR-0048`) y
    devuelve `(NEGU_ERR_STACK_OVERFLOW, NEGU_ERROR_KIND_RESOURCE, true)` cuando
    `RangeError: Maximum call stack size exceeded` escapa sin capturar,
    preservando compatibilidad binaria con ABI `1.0`/`1.1`.
  - Cliente independiente `crates/negu-ffi/tests/legacy_abi_client.c` sin
    incluir `negu.h` v1.2 valida ABI `1.0.0` y `1.1.0` contra `libnegu` v1.2.0.
- **K4 (alineación SDK):** C11 (`sdk/c/examples/lifecycle.c`), C++17
  (`sdk/cpp/`), Python 3 (`sdk/python/`) y Go `cgo` (`sdk/go/`) exponen ABI 1.2
  con detección gradual en tiempo de ejecución/compilación y comparten el flujo
  `crear → capacidades → instalar → ejecutar → interrumpir → recuperar →
  desinstalar/destruir`. `sdk/README.md` documenta las diferencias de propiedad.
- **K5 (paquetes fuera del árbol fuente):** `package.sh`/`package.ps1` incluyen
  `include/negu.hpp` y `share/negu/examples/lifecycle.{c,cpp}`;
  `platforms/dist/verify-package.sh` audita SHA-256, CLI, símbolos `nm -D`
  (`53` símbolos `T`, cero internos filtrados), `pkg-config` dinámico/estático,
  `CMake` (`Negu::negu` C/C++ y `Negu::negu_static` C) y `legacy_abi_client.c`
  en `/tmp`. `platforms/README.md` publica qué incluye cada paquete y qué
  herramientas exige.

## Evidencia

Entorno de medición (`benchmarks/results/k-aot-abi/k2_footprint.json`, gitignored):
- Base `HEAD`: `29c668e82c7d847160fcac9f54176937d4fabac8`
- CPU: `AMD Ryzen 7 7730U with Radeon Graphics`, kernel `Linux 7.0.0-56-generic x86_64`
- Toolchains: `rustc 1.97.1 (8bab26f4f 2026-07-14)`, `clang 21.0.0`, `gcc 15.2.0`
- Cuota: `scripts/limit-load.sh` (`CPUQuota=75%`, nice 15, `MemoryHigh=2G`, `MemoryMax=3G`, swap 0, 1 trabajador)
- Dependencias externas: `Cargo.lock` raíz = **`0`**, `backends/negu-aot/Cargo.lock` = **`45`** (solo con feature `cranelift`; `LLVM-only` tiene `0` crates externos Rust)

### Compilador AOT y staticlib de runtime (`K2`, separados del ejecutable final)

| Perfil | `negu-aot` (+Cranelift) | `negu-aot` (LLVM-only) | `libnegu_aot_rt.a` |
| --- | ---: | ---: | ---: |
| `release` | 8 358 448 B | 1 811 512 B | 28 366 032 B |
| `release-size` | 3 125 568 B | 948 000 B | 33 268 170 B |
| `release-fast` | 7 550 392 B | 1 466 264 B | 32 756 438 B |

Referencia CLI: `negu` (`release`) = `3 219 472 B`.

### Ejecutables enlazados y RSS (`K2`, mediana de 10 corridas, warmup 1)

| Programa (`.nbc`, elegibles) | Variante | `.o` | Ejecutable | `strip` | Mediana | RSS |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `fibonacci` (`341 B`, `2/2`) | LLVM `O2`, `rt=release`, sin `gc-sections` | 4 792 B | 8 369 808 B | 3 572 736 B | 16.44 ms | 4.33 MiB |
| `fibonacci` (`341 B`, `2/2`) | LLVM `O2`, `rt=release`, con `gc-sections` | 5 224 B | 6 918 608 B | 2 655 040 B | 16.88 ms | 3.74 MiB |
| `fibonacci` (`341 B`, `2/2`) | LLVM `O2`, `rt=release-size`, con `gc-sections` | 5 224 B | 6 453 176 B | 1 909 568 B | 20.57 ms | 3.56 MiB |
| `fibonacci` (`341 B`, `2/2`) | Cranelift `O2`, `rt=release`, sin `gc-sections` | 7 760 B | 8 373 952 B | 3 576 832 B | 18.40 ms | 4.27 MiB |
| `fibonacci` (`341 B`, `2/2`) | Cranelift `O2`, `rt=release-size`, con `gc-sections` | 7 760 B | 6 453 224 B | 1 909 568 B | 23.39 ms | 3.54 MiB |
| `app-bundle` (`68 323 B`, `641/641`) | LLVM `Oz`, `rt=release`, con `gc-sections` | 1 006 496 B | 7 590 368 B | 3 302 208 B | 3.47 ms | 4.90 MiB |
| `app-bundle` (`68 323 B`, `641/641`) | LLVM `Oz`, `rt=release-size`, con `gc-sections` | 1 006 496 B | 7 108 192 B | 2 540 352 B | 4.50 ms | 4.77 MiB |
| `app-bundle` (`68 323 B`, `641/641`) | Cranelift `O2`, `rt=release`, sin `gc-sections` | 1 748 328 B | 10 113 072 B | 5 293 056 B | 4.33 ms | 6.59 MiB |
| `app-bundle` (`68 323 B`, `641/641`) | Cranelift `O2`, `rt=release-size`, con `gc-sections` | 1 748 328 B | 8 210 056 B | 3 642 176 B | 5.65 ms | 5.74 MiB |

El archivo `libnegu_aot_rt.a` pesa `28.4–33.3 MB` por incluir metadatos de archivo
estático/objetos sin descartar, mientras que el ejecutable final `strip` con
`--gc-sections` se sitúa en **`1.91 MB`** (`fibonacci`) y **`2.54 MB`**
(`app-bundle`) con `rt=release-size`.

### Verificación (`K1`, `K3`, `K4`, `K5`, §6 y Test262)

- `backends/negu-aot`: `fmt`, `clippy --all-targets -D warnings`,
  `check -p negu-aot --no-default-features`, y `cargo test --release --workspace`
  (`4/4` en `differential_aot`, incluidas `73` salidas de `corpus.js` y
  `differential_k1_semantics_and_invalidations` en T0/T1/Cranelift/LLVM; `2/2`
  en `negu-aot-mir`).
- `negu-ffi` (ABI `1.2.0`): `cargo test -p negu-ffi` (`4/4`, incl. contención de
  pánicos en `ffi_guard` y `ContextHandle::drop`), `cargo test -p negu-ffi
  --no-default-features` (`3/3`), `c_abi.c` (dinámica y estática; límite OOM
  ajustado de `64 KiB` a `128 KiB` porque el heap inicial de Core mide
  `69 887 B`), `legacy_abi_client.c` (dinámica y estática).
- SDKs: C11 (`lifecycle.c`), C++17 (`cpp_sdk_test.cpp` dyn/static y
  `lifecycle.cpp`), Python 3 (`4/4` unittest y `lifecycle.py`), Go `cgo` (`2/2`
  `go test` y `examples/lifecycle`).
- Paquete fuera del árbol (`benchmarks/results/k-aot-abi/k5_package_verify.txt`):
  `negu-0.1.0-linux-x86_64.tar.gz` (`9.5 MiB`), SHA-256 OK, CLI operativo, `53`
  símbolos `T` exportados sin fugas internas, `pkg-config` (dinámico y
  estático), `CMake` (`Negu::negu` C/C++ y `Negu::negu_static` C) y
  `legacy_abi_client.c` (dinámico y estático) OK.
- Controles §6: `fmt --all --check`, `clippy --workspace --all-targets -D warnings`,
  `cargo test --workspace`, matriz `wasm32-unknown-unknown` (base, `nano`,
  `fixed-handles`, `full`, `intl`, `debug`), `cargo build --workspace`, Nano
  aislado (`check-nano-symbols.sh`), `Cargo.lock` raíz (`0` deps externas) y
  ratchet Test262 Core (`conformance/regression_passlist.txt`: **`27 773/27 773`**,
  `0` regresiones).

## Consecuencias

- **Más fácil:** integrar Negu en C/C++/Python/Go con capacidades consultables,
  programas generacionales y errores estructurados sin romper clientes ABI
  `1.0`/`1.1`; auditar qué funciones de un bundle se compilan AOT vs. cuáles
  delegan al intérprete; verificar paquetes P0 fuera del árbol fuente.
- **Compromiso asumido:** `NEGU_ERR_STACK_OVERFLOW` captura la cadena estándar
  `"Maximum call stack size exceeded"` de `RangeError` para preservar
  compatibilidad ABI `1.0`/`1.1`; el mensaje completo sigue exponiendo
  `RangeError`. Los SDKs de C++17, Python y Go verifican dinámicamente la
  disponibilidad de ABI `1.2.0` antes de invocar los nuevos símbolos.
- **Aislamiento preservado:** ninguna dependencia nativa de compilación ni
  backend AOT entra en el paquete P0, en `Cargo.lock` raíz ni en los perfiles
  Nano/Core/Full.
- **Siguiente paso habilitado:** Etapa L (dictamen formal de Fase 7).
