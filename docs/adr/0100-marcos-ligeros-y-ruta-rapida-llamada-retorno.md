# ADR-0100: Marcos de llamada compactos y ruta rápida de llamada/retorno

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, T
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

El diagnóstico [R1–R6](../../benchmarks/r-diagnostico.md) midió llamadas JS
ordinarias en `92–121 ns/llamada` frente a `33–43 ns` en motores de referencia.
Cada `CallFrame` ocupaba `120 B` (`imul $0x78`) con campos fríos
(`Option<Vec<Value>>`, constructores, generadores, `finally`) y lógica `Drop`,
ejecutaba doble extensión de `regs` y recargaba `Arc<VerifiedModule>` y banderas
de observabilidad en cada `CALL`/`CALL_METHOD`/`RET`. Además, tras
[ADR-0099](0099-optimizacion-bucle-despacho-t0.md), el marco de pila de
`dispatch_until` retenía `0xda8` bytes por los buffers `Result<_, VmError>` de
`sync_call!`.

## Opciones consideradas

### Opción A: conservar todos los campos dentro de `CallFrame`

- Mantiene `120 B` por marco, pegamento `Drop` y escrituras frías en cada
  llamada ordinaria.

### Opción B: `CallFrame` `Copy` compacto (`<= 48 B`) + `frame_extras` disperso + ruta rápida en mismo módulo

- Reduce `CallFrame` a `Copy` de `48 B` (`size_of::<CallFrame>() <= 48`,
  `!needs_drop::<CallFrame>()`) con `frame_size: u32` y `flags: u8`
  (`FRAME_HAS_EXTRA`, `FRAME_IS_DERIVED_CTOR`, `FRAME_SUPER_PENDING`,
  `FRAME_HAS_CONSTRUCT_OBJ`, `FRAME_HAS_GENERATOR_OBJ`).
- Traslada `construct_obj`, `new_target`, `generator_obj`, `pending` y `args` a
  `frame_extras: Vec<(usize, FrameExtra)>` en `Runner`, `DeoptState` y
  `PausedSession`, trazado en `VmRoots::trace` y `Runner::root_runner_state` y
  podado en cada `pop`/`truncate`/`unwind`/`suspend`.
- Sustituye `extend_from_within` + `extend(repeat_n)` en la ruta rápida de
  `push_call_from_regs_with_nt` por un único `resize` + `copy_within`.
- Resuelve `CALL`/`CALL_METHOD`/`RET` del mismo módulo sin `break 'dispatch`,
  sin `Arc::clone` y sin recargar `step_hooks` cuando `flags == 0`; el resto
  pasa a `#[cold] #[inline(never)] fn finish_ret_slow`.
- Ajusta `sync_call!` para hacer `match` y retorno temprano `Err(e)` sin
  mantener vivos `Result<_, VmError>` en la pila de `dispatch_until`.

## Decisión

Adoptar la Opción B, protegiendo el tamaño y carácter `Copy` mediante
`frame::tests::call_frame_stays_compact_and_copy`.

## Evidencia

### Auditoría de código máquina (`objdump`, `benchmarks/results/stage2-t/asm-audit.txt`)

| Binario | Tamaño (`after-s → after-t`) | `sub %rsp` | `(%rsp)` | `drop_vmerr` |
|---|---|---|---|---:|
| `nano` | `17 729 →` **`15 408 B`** | `0xcd8 →` **`0xe8`** (`-93 %`) | `640 →` **`391`** | **`0`** |
| `negu` | `21 937 →` **`19 709 B`** | `0xda8 →` **`0x1b8`** (`-87 %`) | `873 →` **`621`** | **`0`** |
| `negu-full` | `21 941 →` **`19 704 B`** | `0xda8 →` **`0x1b8`** (`-87 %`) | `873 →` **`621`** | **`0`** |

### Medición emparejada `after-s` → `after-t` (`bytecode`, `15` pares / `50` `startup`, semilla `0x4e45475554300001`, `0` inválidos, `0` regresiones)

- **Nano T0** (`20261229T173046Z_paired_t-nano-vs-s-bc`): `fibonacci`
  **0,831×** (`-16,9 %`), `closures` **0,872×** (`-12,8 %`), `array-ops`
  **0,941×** (`-5,9 %`), `0` regresiones.
- **Core T1** (`20261229T173243Z_paired_t-core-vs-s-bc`): `fibonacci`
  **0,800×** (`68,65 → 54,90 ms`), `deltablue` **0,890×** (`1,130 → 1,006 s`),
  `closures` **0,904×** (`74,04 → 66,92 ms`), `richards` **0,912×**
  (`655,59 → 597,67 ms`), `0` regresiones.
- **Full T1** (`20261229T173421Z_paired_t-full-vs-s-bc`): `fibonacci`
  **0,832×**, `array-ops` **0,895×**, `deltablue` **0,913×**, `0` regresiones.
- **Micro-controles de llamada/closure** (`benchmarks/results/stage2-t/call_micro.txt`,
  mediana de 5 ejecuciones):
  - `call_simple`: Nano `76,1 → 69,6 ms`, Core T1 `94,6 → 73,8 ms` (`-22,0 %`).
  - `call_method`: Nano `112,6 → 102,6 ms`, Core T1 `100,8 → 94,9 ms`, Full T1 `92,9 ms`.
  - `closure_capture`: Nano `90,0 → 69,9 ms` (`-22,3 %`), Core T1 `92,6 → 77,9 ms` (`-15,9 %`), Full T1 `75,4 ms`.

### Verificación adicional

- Pasaron `gc_rooting_zeal`, `audit_au2`, `audit_au3` (debug y release, pila de
  1 MiB), `embedder_safety` (debug y release), `phase5_async_modules_intl`,
  `t0_host_control`, `deopt_contract` y la suite offline de `backends/negu-jit`.

## Consecuencias

- Reduce `2,5×` el tamaño de `CallFrame`, elimina su pegamento `Drop` y lleva
  `dispatch_until` por debajo de `20 KiB` en Core/Full y `16 KiB` en Nano.
- Reduce el marco de pila nativo de `dispatch_until` en un `87–93 %`,
  reforzando el margen de seguridad en pilas de 1 MiB.
- Mantiene trazado preciso de raíces de GC en todos los caminos (VM,
  generadores, depurador y desoptimización) sin cambiar `.nbc`.

