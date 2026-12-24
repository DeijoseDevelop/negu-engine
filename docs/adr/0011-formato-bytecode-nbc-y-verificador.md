# ADR-0011: Formato binario `.nbc`, política de versionado y verificador estructural

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 3
- **Especificación v4.0:** secciones 09, 10, 13, 18, 19 y 20

## Contexto

Hasta la Fase 2, `negu-bytecode` solo definía un `Program` en memoria con un
subconjunto mínimo de opcodes aritméticos y de acceso a propiedades. Para
compilar ECMAScript real, compartir bytecode inmutable entre instancias (`Arc` /
`mmap`) y ejecutarlo sin el compilador (`--no-default-features`), la
especificación §09 exige un contenedor binario determinista (`.nbc`),
independiente del layout de structs de Rust, con verificación estructural
obligatoria antes de ejecutarse.

## Opciones consideradas

### Opción A: contenedor `.nbc` propio en little-endian + CRC-64/XZ + prefijo `WIDE` (adoptada)

- Cabecera fija de 34 bytes: `magic` (`b"NEGU"`), `major: u16`, `minor: u16`,
  `features: u64`, `section_count: u16`, `checksum: u64` (CRC-64/XZ),
  `total_len: u64`.
- Directorio de secciones de 20 bytes por entrada (`ATOMS`, `CONSTANTS`,
  `FUNCTIONS`, `CODE`, `EXCEPTIONS`, `MODULES`, `DEBUG` opcional).
- Operandos compactos (`r8`, `k16`, `a16`) con prefijo `op::WIDE` (estilo V8
  Ignition) para ensanchar dinámicamente a `r16`/`u32` sin imponer un techo de
  255 registros.
- Cero dependencias externas y `#![no_std]` completo.

### Opción B: serializar structs de Rust con `serde`/`bincode`

- Prohibida por `AGENTS.md` §3.3 y §3.7: acoplaría el bytecode al layout de
  Rust e introduciría dependencias externas innecesarias.

### Opción C: ancho fijo de 32 bits por operando

- Simplifica la decodificación, pero duplica el tamaño del bytecode en el caso
  común (< 256 registros).

## Decisión

Se adopta la **Opción A**:

- El módulo `negu-bytecode` define `encode`, `decode_and_verify`,
  `VerifiedModule` (construible únicamente por el verificador), `opcodes::spec`
  como fuente única de verdad y `disassemble` para `negu inspect`.
- **Política de versionado** (independiente de la ABI C `libnegu`, §18):
  - `major`: cualquier cambio rompedor en cabecera, opcodes o semántica. El
    cargador rechaza `major != 1`.
  - `minor`: solo extensiones retrocompatibles. Un cargador v1.X acepta
    v1.0..v1.X y rechaza versiones futuras o bits desconocidos en `features`.
- **Sentinels `Compact64` adicionales en `negu-runtime`:**
  `Value::UNINITIALIZED` (TDZ de `let`/`const`) y `Value::HOLE` (huecos en
  arrays) dentro del rango existente `TAG_IMM`, más operaciones de bits y
  exponenciación `no_std`.
- **Regla de seguridad estructural:** `negu-vm` solo ejecutará
  `&VerifiedModule`, impidiendo omitir el verificador por el sistema de tipos
  (`AGENTS.md` §9).

## Evidencia

Suite determinista `crates/negu-bytecode/tests/verifier_fuzz.rs`:

- Roundtrip válido y desensamblado verificado.
- Rechazo sin pánicos de **todos** los truncamientos `0..len` y de **todos**
  los bit-flips de 1 byte.
- Rechazo explícito de `magic`, `major`, `minor`, `features`, saltos a mitad de
  instrucción, handlers `try` cruzados, *upvalues* fuera de rango y
  solapamiento de secciones.
- Vector estándar CRC-64/XZ (`"123456789"` → `0x995DC9BBDF1939FA`).

## Consecuencias

- Se cierra la decisión abierta `Formato binario de .nbc y su política de versionado` en `AGENTS.md` §4.
- `negu-engine` puede cargar y verificar `.nbc` compilado externamente sin
  incluir `negu-compiler`.
- Cualquier evolución futura de la ISA exige actualizar `opcodes::spec` y la
  versión `major`/`minor` según la política fijada.
