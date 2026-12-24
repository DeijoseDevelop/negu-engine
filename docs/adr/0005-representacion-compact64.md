# ADR-0005: Representación de valores `Compact64` (NaN-boxing IEEE 754)

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 1
- **Especificación v4.0:** secciones 13, 16, 20, 23, 24

## Contexto

La representación provisional `enum Value { Number(f64) }` ocupaba 16 bytes
con discriminante (más padding) y no podía codificar inmediatos (`Undefined`,
`Null`, `Bool`), enteros rápidos (`Int32`) ni referencias opacas de 32 bits
(`ObjectHandle`, `StringHandle`, `SymbolId`). La especificación v4.0 (§13)
fija `Compact64` (`#[repr(transparent)] pub struct Value(u64)`) como base
común para comparar los tres prototipos de VM de la Fase 1 y reducir a la
mitad la huella de slots frente a `Tagged 64` (16 B/slot → 8 B/slot).

## Opciones consideradas

### Opción A: NaN-boxing en `u64` con espacio quiet NaN negativo (adoptada)

- Todos los `f64` finitos, `±0.0`, `±Infinity` y el NaN canónico positivo
  (`0x7ff8_0000_0000_0000`) se almacenan sin boxing.
- Cualquier `f64` NaN entrante (sNaN o qNaN con payload arbitrario) se
  canonicaliza a `0x7ff8_0000_0000_0000` mediante `is_nan()`, dejando
  completamente libre `0xfff8_0000_0000_0000..=0xffff_ffff_ffff_ffff` para
  etiquetas de 16 bits superiores y payloads de 32 bits en los bits bajos:
  - `0xfff8`: inmediatos (`Undefined = 0`, `Null = 1`, `False = 2`, `True = 3`).
  - `0xfff9`: `Int32(i32)` (ruta rápida entera sin pérdida).
  - `0xfffa`: `Object(ObjectHandle)` (`u32`).
  - `0xfffb`: `String(StringHandle)` (`u32`).
  - `0xfffc`: `Symbol(SymbolId)` (`u32`).
  - `0xfffd..=0xffff`: reservados.
- 100% seguro en Rust (`f64::to_bits` / `f64::from_bits`, cero `unsafe`),
  `#![no_std]` y `8` bytes exactos garantizados por `assert!` en compilación.
- Compromiso: cada operación que produzca un `f64` paga una comprobación
  `is_nan()` para garantizar la canonicalización.

### Opción B: `enum` etiquetado de 16 bytes (`Tagged 64`)

- Ergonomía nativa de `match` en Rust sin canonicalizar NaN.
- Descartada: duplica el tamaño de la pila, los registros virtuales, los
  arrays densos y las propiedades de objetos (1562.50 KiB vs. 781.25 KiB por
  cada 100 000 slots, especificación §13).

### Opción C: `Compact32` (4 bytes/slot con boxing de `f64`)

- Posible objetivo de investigación futura para perfiles extremos de memoria
  (Negu Nano).
- Descartada como base de Fase 1: obliga a asignar `f64` en el heap,
  acoplando la evaluación de ISA al coste del asignador/GC (aún no
  implementado en Fase 2).

## Decisión

1. Adoptar `Compact64` (Opción A) en `negu-runtime` como `Value(u64)`, junto
   con los tipos transparentes `ObjectHandle(u32)`, `StringHandle(u32)` y
   `SymbolId(u32)`.
2. **No** derivar `PartialEq` sobre `Value`: exponer explícitamente
   `strict_eq` (`===`) y `same_value` (`Object.is`) para distinguir `-0.0`
   vs. `+0.0`, `NaN` vs. `NaN`, y `Int32(n)` vs. `Number(n as f64)`.
3. Centralizar en `negu_runtime::ops` la aritmética (`add`, `sub`, `mul`,
   `div`, `rem`, `neg`) y comparaciones (`lt`, `le`) con ruta rápida `Int32`
   que preserva overflow a `f64`, `-0.0` (incluidos `(-1) * 0`, `(-4) % 2`,
   `-0` e `i32::MIN % -1`) y NaN canónico. Todas las VMs de la Fase 1 usan
   exactamente estas mismas primitivas.

No se decide aquí el significado físico de `ObjectHandle(u32)` (handles
indexados vs. punteros comprimidos), que se resuelve en `ADR-0006`.

## Evidencia

Validación funcional y estructural (sin cambio de throughput aún al no
existir bucles en el intérprete provisional):

- `size_of::<Value>() == 8`, `align_of::<Value>() == 8`,
  `size_of::<ObjectHandle>() == 4` verificados en tiempo de compilación.
- Pruebas unitarias en `negu-runtime` verifican round-trip de subnormales,
  `±0.0`, `2^53 ± 1`, `±Infinity`, NaNs con payloads que solapan `0xfff8..=0xffff`,
  `i32::MIN..=i32::MAX`, handles `u32::MAX`, `strict_eq`/`same_value`,
  signos de cero en `mul`/`rem`/`neg` y `to_bool_primitive`.
- El impacto en rendimiento y código máquina de `Compact64` se mide de
  forma reproducible en los experimentos de `ADR-0006` y `ADR-0007`.

## Consecuencias

- Más fácil: desacoplar el tamaño de `Value` respecto a la arquitectura
  (32/64 bits), compartir exactamente la misma semántica numérica entre las
  tres VMs de Fase 1 y mantener `unsafe_code = "deny"` en todo el núcleo.
- Más difícil: quien construya valores desde `f64` debe pasar siempre por
  `Value::from_f64` (el campo `u64` es privado, así que el compilador hace
  cumplir el invariante). `String` y `BigInt` quedan a la espera de Fase 2.
- Impacto en perfiles: `Compact64` es la base común de Negu Core/Full;
  `Compact32` queda abierto para investigación futura en Nano.
