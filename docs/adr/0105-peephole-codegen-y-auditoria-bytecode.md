# ADR-0105: Peephole sensible a destinos de salto en `codegen` y auditoría de `.nbc`

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, Z
- **Especificación v4.0:** §§09, 21–22

## Contexto

La inspección de bytecode generado en R4 y el desensamblado de `closures.nbc`
y `fibonacci.nbc` mostraron secuencias redundantes recurrentes emitidas en
línea recta por [codegen.rs](../../crates/negu-compiler/src/codegen.rs):

- `STORE_UPVAL u; LOAD_UPVAL u`, `STORE_CELL r; LOAD_CELL r` y `STA r; LDA r`
  consecutivos (por ejemplo, `n = n + 1` dentro de un cierre interno de
  `closures.js` generaba `7` instrucciones donde bastan `5`).
- Epílogos muertos `LD_UNDEF; RET` tras funciones cuyo cuerpo termina en un
  `return` incondicional.

Por otro lado, era necesario auditar el verificador
[verify.rs](../../crates/negu-bytecode/src/verify.rs) y medir las fases de
compilación, verificación e instalación (`Z1`) sin romper la compatibilidad
`.nbc` v1.0/v1.1/v1.2.

## Opciones consideradas

### Opción A: redefinir el formato `.nbc` v1.3 con opcodes fusionados

- Exige ADR de formato, cambios en `verify.rs`, migración de consumidores y
  posible coste en `dispatch_until` de T0/T1/Nano.

### Opción B: peephole local seguro en `FnBuilder` conservando `.nbc` v1.2

- Rastrea exclusivamente `last_store: Option<LastStore>` (`Reg(u16)`,
  `Upval(u16)`, `Cell(u16)`) y `last_was_ret: bool` en `FnBuilder`.
- Renombra `pc(&self)` a `debug_pc(&self)` para las dos lecturas puras de
  depuración (`push_scope` y `record_debug`) y convierte `pc(&mut self)` en un
  punto de invalidación que limpia ambos campos (`clear_peephole()`).
- Invalida también `clear_peephole()` en `patch_jump`, en `push_exception`
  (los 7 puntos de registro de `ExceptionHandler`), en la escritura directa de
  salto en `emit_false_branch` y en todos los emisores distintos de
  `emit_reg_op`.
- En `emit_reg_op`: omite `LDA`, `LOAD_UPVAL` y `LOAD_CELL` cuando coinciden
  con el `last_store` vigente (manteniendo `last_store`, ya que `STA`,
  `STORE_UPVAL` y `STORE_CELL` preservan el acumulador y `STORE_UPVAL` ya
  comprueba TDZ). **Nunca** omite `LOAD_GLOBAL` tras `STORE_GLOBAL` (getters,
  setters o `globalThis` no escribible/congelado).
- En el epílogo de función, omite `LD_UNDEF; emit_derived_ret_load; RET` cuando
  `last_was_ret` es `true`.
- Auditoría de `verify.rs`: `decode_and_verify_arc` ya opera sin copiar la
  sección `CODE` sobre `Arc<[u8]>` y reserva `sections`/`ranges` con
  `Vec::with_capacity(section_count)`; no requiere cambios.

## Decisión

Adoptar la Opción B, manteniendo sin cambios el formato binario `.nbc` v1.2 y
las garantías de verificación previa.

## Evidencia

### Reducción de instrucciones y tamaño `.nbc` compacto (`benchmarks/results/stage3-z/nbc-ab-ba.txt`, excluye AF1)

| Carga | Bytes antes | Bytes desp. | Δ bytes | Insns antes | Insns desp. | Δ insns |
|---|---:|---:|---:|---:|---:|---:|
| `startup` | 244 | 242 | -2 (`-0,82 %`) | 15 | 14 | -1 (`-6,67 %`) |
| `fibonacci` | 341 | 337 | -4 (`-1,17 %`) | 42 | 39 | -3 (`-7,14 %`) |
| `arithmetic-loop` | 314 | 312 | -2 (`-0,64 %`) | 35 | 34 | -1 (`-2,86 %`) |
| `string-build` | 489 | 485 | -4 (`-0,82 %`) | 70 | 68 | -2 (`-2,86 %`) |
| `array-ops` | 589 | 579 | -10 (`-1,70 %`) | 106 | 100 | -6 (`-5,66 %`) |
| `object-shapes` | 564 | 558 | -6 (`-1,06 %`) | 97 | 94 | -3 (`-3,09 %`) |
| `closures` | 643 | 631 | -12 (`-1,87 %`) | 106 | 98 | -8 (`-7,55 %`) |
| `app-bundle` | 68 323 | 66 715 | **-1 608 (`-2,35 %`)** | 16 508 | 15 064 | **-1 444 (`-8,75 %`)** |
| `richards` | 6 444 | 6 336 | -108 (`-1,68 %`) | 1 539 | 1 471 | -68 (`-4,42 %`) |
| `deltablue` | 11 961 | 11 583 | **-378 (`-3,16 %`)** | 3 007 | 2 794 | **-213 (`-7,08 %`)** |
| `json-roundtrip` | 724 | 718 | -6 (`-0,83 %`) | 118 | 115 | -3 (`-2,54 %`) |
| `plugin-sandbox` | 857 | 843 | -14 (`-1,63 %`) | 165 | 156 | -9 (`-5,45 %`) |

### Fases `app-bundle` (Core T1, `phase_bench`, 10 ejecuciones)

- `image_bytes`: `68 323 → 66 715 B` (`-2,35 %`).
- `verify_ns`: `363 790 → 291 105 ns` (`-20,0 %`).
- `install_ns`: `617 045 → 525 483 ns` (`-14,8 %`).
- `first_response_ns`: `675 033 → 547 084 ns` (`-19,0 %`).
- `steady_ns`: `635 674 → 532 962 ns` (`-16,2 %`).
- `compile_codegen_ns`: `2 399 901 → 2 192 163 ns` (`-8,7 %`).
- `compile_encode_ns`: `7 907 128 → 6 892 449 ns` (`-12,8 %`).

### `compile_profile` compacto (`benchmarks/results/stage3-z/{before,after}/compile_profile.json`)

- `startup`: `4 158 → 3 015 ns` (`-27,5 %`).
- `richards`: `551 642 → 347 080 ns` (`-37,1 %`).
- `deltablue`: `700 551 → 644 206 ns` (`-8,0 %`).
- `app-bundle`: `3 832 432 → 3 094 150 ns` (`-19,3 %`).
- `es-module`: `12 954 → 10 811 ns` (`-16,5 %`).

### AB/BA 15 pares sobre runtime fijo `after-z` (Protocolo §3, semilla `0x4e4547555a300001`, paridad `ok` en todas)

| Carga | `after-z/nano` T0 ratio (IC 95 %) | `after-z/negu` T1 ratio (IC 95 %) |
|---|---|---|
| `closures` | `0,976×` `[0,960, 1,004]` | **`0,983×` `[0,962, 0,993]`** |
| `fibonacci` | `1,000×` `[0,969, 1,034]` | `0,996×` `[0,970, 1,015]` |
| `richards` | **`0,980×` `[0,958, 0,994]`** | `0,985×` `[0,957, 1,004]` |
| `deltablue` | **`0,971×` `[0,946, 0,987]`** | **`0,974×` `[0,959, 0,985]`** |
| `app-bundle` | `0,963×` `[0,869, 1,096]` | `0,967×` `[0,923, 1,027]` |

Control adicional `negu-lab paired` (`after-w/negu → after-z/negu` Core T1,
`20261229T200651Z_paired_z-core-vs-w-bc`, `15/50` pares): `6/10 < 1,0`, `0`
regresiones confirmadas, `0` inválidos.

### Verificación

- `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
- `negu-compiler` (`4/4`, incl. `peephole_elides_redundant_loads_after_store_and_dead_epilogue` y `peephole_preserves_jump_targets_and_global_loads`).
- `verifier_fuzz` (`8/8`, compatibilidad `.nbc` v1.0/v1.1/v1.2 y `verify_borrowed`), `compiler_opt_differential`, `installed_program`, `fuzz_smoke`, `audit_au3` y `semantics_regression` en verde.

## Consecuencias

- Se superan las hipótesis de `Z` en carga y verificación (`app-bundle`
  `-20,0 %` `verify_ns`, `-14,8 %` `install_ns`) y se reduce entre `-2,5 %` y
  `-8,8 %` el número de instrucciones emitidas sin cambiar el formato binario
  ni añadir dependencias o coste al intérprete.
- El ahorro en bytes sin depuración llega a `-3,16 %` (`deltablue`) y
  `-2,35 %` (`app-bundle`), quedando documentado frente a la hipótesis inicial
  de `-5 %`.
- Cualquier futura optimización adicional de flujo de control o eliminación de
  subexpresiones deberá respetar la misma disciplina de invalidación en
  `pc()`, `patch_jump()` y `push_exception()`.
