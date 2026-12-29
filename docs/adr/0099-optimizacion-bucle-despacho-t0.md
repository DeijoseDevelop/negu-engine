# ADR-0099: Optimización del bucle de despacho T0 y eliminación de derrames

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, S
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

El diagnóstico de máquina (`objdump`) tras [ADR-0098](0098-cache-global-por-modulo-y-sondeo-ic.md)
confirmó que `Runner::dispatch_until` sufría una fuerte presión de registros y
tamaño:

- En `r1-base/negu` (`24 038 B`), el marco de pila ya era `0x2a8` (`680 B`) con
  `1 110` accesos `(%rsp)`.
- En `after-v/negu` (`24 699 B`), las llamadas a `drop_glue::<VmError>`
  subieron de `5 → 70`.
- En `after-v/negu-full` (`25 306 B`), el propio puntero `self` se derramó a
  `0x18(%rsp)` y LLVM dejó de inlinear `inline_store` y
  `push_call_from_regs_with_nt`, provocando regresiones temporales de `+7–20 %`
  en T1/Full pese a haber reducido los fallos de IC en un `99,9 %`.

## Opciones consideradas

### Opción A: ajustar únicamente `#[inline]` sobre los ayudantes de IC

- No elimina las `70` ramas de `drop_glue::<VmError>`, la comprobación por
  instrucción de `wide`/`reload_frame`/`budget == 0`, ni la duplicación de
  variables vivas en el bucle principal.

### Opción B: adelgazamiento estructural de `dispatch_until` con bucle anidado y decodificación sin `VmError`

- Decodificadores `read_u8_opt`/`read_u16_opt`/`read_u32_opt` que devuelven
  `Option` (`invalid_bytecode_err`/`type_err` en `#[cold] #[inline(never)]`).
- `find_slot_read` inlineado únicamente para el paso 0 en `tier1.rs`
  (`find_slot_read_probe` sigue `#[cold] #[inline(never)]`).
- `sample_ctr` movido a `Runner`; `code_start`/`code_end` y `has_observer`
  retirados del bucle caliente; `budget` mantenido en registro local (`%rbp`)
  sincronizado con `sync_call!` y chequeo único `if (budget & 0xFF) == 0` en
  `#[cold] #[inline(never)] fn on_periodic_check`.
- Prefijo `op::WIDE` extraído a `#[cold] #[inline(never)] fn dispatch_wide`;
  el bucle principal decodifica siempre anchos fijos sin bandera `wide`.
- `reload_frame` eliminado mediante un bucle interno `'dispatch: loop` que
  sale con `break 'dispatch` hacia un único punto de recarga (evitando `40`
  expansiones del macro con `Arc::clone`/`Arc::drop`).
- Brazos fusionados `ADD_I8..=REM_I8` y `LT_JMP_FALSE..=GE_JMP_FALSE`
  desglosados en 4 brazos directos cada uno (sin empaquetar `imm` ni llamar a
  `fast_to_bool` en la ruta `Int32`), y lanzamientos calientes delegados a
  `#[cold] #[inline(never)] fn throw_hot_err`.

## Decisión

Adoptar la Opción B, manteniendo `dispatch_until` genérico sobre `pause` y
cubriendo el prefijo `WIDE` con `wide_prefix_hot_opcodes_across_tiers` (>260
locales en Core T0, Core T1 y Nano T0).

## Evidencia

### Auditoría de código máquina (`objdump`, `benchmarks/results/stage2-s/asm-audit.txt`)

| Binario | Tamaño | `sub %rsp` | Llamadas | `(%rsp)` | `drop_glue::<VmError>` |
|---|---:|---:|---:|---:|---:|
| `r1-base/negu` | `24 038 B` | `0x2a8` | `95` | `1 110` | `5` |
| `after-v/negu` | `24 699 B` | `0x298` | `150` | `1 140` | `70` |
| `after-v/negu-full` | `25 306 B` | `0x298` | `151` | `1 195` | `70` |
| `after-s/nano` | **`17 729 B`** | `0xcd8` | `68` | **`640`** | **`0`** |
| `after-s/negu` | **`21 937 B`** | `0xda8` | **`83`** | **`873`** | **`0`** |
| `after-s/negu-full` | **`21 941 B`** | `0xda8` | **`83`** | **`873`** | **`0`** |

`after-s/negu` y `after-s/negu-full` convergen a `4 B` de diferencia (mismas
`83` llamadas y `873` referencias `(%rsp)`), con `budget` en `%rbp` y `self`
sin derrame. Nota pendiente: `sub $0xda8, %rsp` proviene de los retornos
`Result<_, VmError>` de `sync_call!` y explica que `startup` de Full muestre
`+0,17 ms` marginales (`IC99.5` incluye `1,0`).

### Medición emparejada (`bytecode`, `15` pares / `50` `startup`, semilla `0x4e45475553300001`, `0` inválidos)

- **Core T1 `after-v` → `after-s`** (`20261229T171351Z_paired_s-core-vs-v-bc`):
  `8/8` cargas pesadas `confirmed_simultaneous` (`arithmetic-loop 0,602×`,
  `fibonacci 0,694×`, `richards 0,726×`, `closures 0,743×`, `deltablue 0,745×`,
  `string-build 0,802×`, `array-ops 0,815×`, `object-shapes 0,865×`).
- **Acumulado `V+S` (`r1-base` → `after-s`)**:
  - **Nano T0** (`20261229T171550Z_paired_s-nano-vs-r1-bc`): `8/8` pesadas
    confirmadas (`arithmetic-loop 0,205×`, `closures 0,413×`, `string-build 0,423×`,
    `object-shapes 0,483×`, `fibonacci 0,631×`, `array-ops 0,640×`, `richards 0,745×`,
    `deltablue 0,848×`), `0` regresiones.
  - **Core T1** (`20261229T171833Z_paired_s-core-vs-r1-bc`): `8/8` pesadas
    confirmadas (`arithmetic-loop 0,522×`, `richards 0,680×`, `closures 0,692×`,
    `string-build 0,738×`, `object-shapes 0,742×`, `fibonacci 0,753×`,
    `deltablue 0,791×`, `array-ops 0,821×`), `0` regresiones.
  - **Full T1** (`20261229T172034Z_paired_s-full-vs-r1-bc`): `8/8` pesadas
    confirmadas (`arithmetic-loop 0,529×`, `closures 0,737×`, `object-shapes 0,765×`,
    `string-build 0,778×`, `fibonacci 0,789×`, `richards 0,819×`,
    `array-ops 0,853×`, `deltablue 0,858×`); `startup 1,084×` (`2,03 → 2,20 ms`,
    `IC95=[1,024, 1,209]`, `IC99.5=[0,984, 1,276]`).
- **Control interno Core vs Full** (`20261229T172229Z_paired_s-core-vs-full-bc`):
  la brecha se redujo de `6/10` confirmadas en R1 a solo `2/10`
  (`arithmetic-loop 0,940×`, `object-shapes 0,922×`), con paridad estadística
  en las otras `8/10`.
- **Control `arith_local` (10 M iteraciones, mediana 5 ejecuciones)**:
  Nano `1 209,6 → 536,6 ms`, Core T1 `786,4 → 512,8 ms`, Full T1 `482,3 ms`.

## Consecuencias

- Desbloquea el potencial completo de `V` y reduce sustancialmente el coste de
  despacho en Nano, Core y Full sin cambiar el formato `.nbc` ni romper `no_std`.
- Alinea la generación de código de Core y Full en `dispatch_until`.
- Deja como mejora obvia para siguientes pasos reducir el marco de pila
  `0xda8` asociado a los retornos `Result<_, VmError>` de `sync_call!`.

