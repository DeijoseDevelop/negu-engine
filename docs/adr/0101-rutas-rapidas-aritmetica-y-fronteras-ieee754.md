# ADR-0101: Rutas rápidas aritméticas y fronteras IEEE 754

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, U
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

Tras compactar `CallFrame` y la ruta de llamada/retorno en
[ADR-0100](0100-marcos-ligeros-y-ruta-rapida-llamada-retorno.md), el bucle
caliente `Runner::dispatch_until` quedó por debajo de `20 KiB` en Core y Full
(`19 709 B` y `19 704 B`) y en `15 408 B` en Nano (`stack 0x1b8` / `0xe8`). El
paquete **U** busca acelerar operaciones aritméticas y comparaciones IEEE 754
en la VM sin degradar la huella de instrucciones ni la semántica de coerción
(`-0.0`, `i32::MIN`, `NaN`, `±Infinity`, `BigInt`, orden de `valueOf`).

## Opciones consideradas

### Opción A: 17 ramas `as_number()` en línea dentro de `dispatch_until` (descartada)

- Se probó primero insertar ramas rápidas `as_number()` directamente en
  `dispatch_until` para los opcodes aritméticos y de comparación.
- Infló `dispatch_until` en `+1 869 B` en Core (`19 709 → 21 578 B`), `+1 885 B`
  en Full (`19 704 → 21 589 B`) y `+1 486 B` en Nano (`15 408 → 16 894 B`).
- En medición emparejada `after-t → after-u` (`20261229T174219Z_paired_u-full-vs-t-bc`,
  `15` pares / `50` `startup`, semilla `0x4e45475555300001`), Full T1 registró
  una regresión confirmada en `arithmetic-loop`: `452,16 → 483,12 ms`
  (**`1,068×`**, IC 99,5% `[1,021, 1,110]`). Descartada por superar el
  beneficio con presión de caché de instrucciones y registros.

### Opción B: rutas rápidas enteras en línea + `as_number()` fuera de línea en `slow_*`

- Conserva dentro de `dispatch_until` únicamente las rutas rápidas enteras
  acotadas para `REM_I8` (`a >= 0 && imm > 0`) y `MUL_I8` (`imm > 0`).
- Retira las 17 ramas `f64` en línea del bucle principal.
- Añade el atajo IEEE 754 `as_number()` al inicio de las funciones frías
  `#[inline(never)] fn slow_add`, `slow_num_binop` y `slow_cmp`, evitando
  pasar por coerción `ToPrimitive` cuando ambos operandos ya son numéricos.

## Decisión

Adoptar la Opción B y descartar la Opción A.

## Evidencia

### Auditoría de código máquina (`objdump`, `benchmarks/results/stage2-u/asm-audit.txt`)

| Binario | Tamaño (`after-t → after-u`) | Delta | `sub %rsp` | `(%rsp)` |
|---|---|---:|---|---:|
| `nano` | `15 408 →` **`15 439 B`** | `+31 B` | `0xe8` | `391` |
| `negu` | `19 709 →` **`19 740 B`** | `+31 B` | `0x1b8` | `620` |
| `negu-full` | `19 704 →` **`19 735 B`** | `+31 B` | `0x1b8` | `620` |

### Medición emparejada `after-t` → `after-u` recorte (`bytecode`, `15` pares / `50` `startup`, semilla `0x4e45475555300001`, `0` inválidos, `0` regresiones)

- **Nano T0** (`20261229T174749Z_paired_utrim-nano-vs-t-bc`): `10/10`
  inconcluyentes (`0,967×–1,036×`), `0` regresiones.
- **Core T1** (`20261229T174939Z_paired_utrim-core-vs-t-bc`): `9/10`
  descriptivas `< 1,0` (`arithmetic-loop` `0,970×`, `closures` `0,972×`,
  `object-shapes` `0,980×`, `array-ops` `0,984×`, `richards` `0,989×`,
  `deltablue` `0,998×`), todas inconcluyentes frente al margen simultáneo, `0`
  regresiones.
- **Full T1** (`20261229T175109Z_paired_utrim-full-vs-t-bc`): `10/10`
  inconcluyentes (`0,961×–1,027×`), `0` regresiones (eliminada la regresión
  `1,068×` en `arithmetic-loop` de la Opción A).

### Micro-control flotante (5 M iteraciones, `benchmarks/results/stage2-u/float_micro.txt`)

- `out=1489891.618203` idéntico en los tres perfiles antes y después:
  Nano `256,8 → 254,1 ms`, Core T1 `264,3 → 265,9 ms`, Full T1
  `265,0 → 268,4 ms`.

### Verificación semántica y de compilación

- Se añadió `arithmetic_ieee754_and_coercion_edges_across_tiers` en
  `crates/negu-engine/tests/semantics_regression.rs` cubriendo `-0.0`,
  `i32::MIN`, `NaN`, `±Infinity`, `BigInt` y orden de `valueOf` en Core T0/T1 y
  Nano T0.
- Pasaron las cinco comprobaciones obligatorias de `AGENTS.md §6`.

## Consecuencias

- Mantiene `dispatch_until` compacta (`+31 B`, mismo marco `0x1b8`/`0xe8`) y
  confirma la regla empírica del proyecto: evitar crecimiento en línea dentro
  del despachador salvo evidencia emparejada positiva.
- Elimina coerción innecesaria para pares numéricos en `slow_add`,
  `slow_num_binop` y `slow_cmp`, conservando intactas las fronteras IEEE 754 y
  sin cambios en `.nbc`.
- Las mejoras flotantes mayores quedan diferidas al compilador/T2 donde no
  engordan el bucle intérprete.

