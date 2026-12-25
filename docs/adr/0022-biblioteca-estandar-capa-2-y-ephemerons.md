# ADR-0022: Biblioteca estándar de capa 2, `BigInt`, `RegExp` acotado y ephemerons

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Especificación:** v4.0 §§09, 14, 15, 20 y 24
- **Relacionado:** `ADR-0006`, `ADR-0009`, `ADR-0011`, `ADR-0020`, `ADR-0021`

## 1. Contexto

Al cerrar `ADR-0021`, la capa 1 de ECMAScript (`Object`, `Array`, `String`,
`Number`, `Boolean`, `Math`, `JSON`, `Error`, constructores y descriptores)
quedó operativa, pero el motor todavía carecía de los tipos y colecciones de
capa 2 exigidos por el ecosistema moderno y por la suite ampliada de Test262:
`Symbol`, `Map`, `Set`, `WeakMap`, `WeakSet`, `BigInt`, `ArrayBuffer`,
`DataView`, las 9 vistas `TypedArray`, `Proxy`, `Reflect` y `RegExp`.

Además, dos requisitos de seguridad no negociables (`AGENTS.md` §3 y §9)
condicionan esta incorporación:

1. **Cero dependencias externas y núcleo `#![no_std]` + `alloc`**, sin
   introducir `unsafe` fuera de `negu-ffi`.
2. **Defensa contra DoS** en expresiones regulares (ReDoS), aritmética `BigInt`
   (desplazamientos/exponentes enormes) y retención de memoria en colecciones
   débiles (`WeakMap`/`WeakSet`).

## 2. Opciones consideradas

### A. Colecciones débiles
1. **Rastreo fuerte simple** (descartado): filtraría memoria cuando las claves
   mueren y rompería la semántica de `WeakMap`/`WeakSet`.
2. **Punto fijo de ephemerons iterativo en `Heap::collect`** (adoptado): durante
   el marcado principal los `WeakMap` vivos se anotan en `live_weak_maps` sin
   trazar sus valores; después se ejecuta un bucle iterativo que marca los
   valores cuyas claves ya están marcadas hasta alcanzar punto fijo, y en sweep
   se podan las entradas con claves muertas.

### B. `BigInt` y `RegExp`
1. **Crates externos (`num-bigint`, `regex`)** (descartado): rompería la política
   de cero dependencias externas y además `regex` no admite backreferences ni
   lookaheads de ECMAScript.
2. **Implementaciones propias `#![no_std]` acotadas** (adoptado): `JsBigInt`
   en `negu-runtime` (signo-magnitud base $2^{32}$, límite `MAX_BIGINT_BITS`)
   y motor `RegExp` en `negu-builtins::regexp` con presupuesto de pasos,
   interrupción atómica `InterruptHandle` y ruta iterativa `O(1)` en pila Rust
   para repeticiones simples.

## 3. Decisión

Se adopta la implementación completa de capa 2 con los siguientes cambios:

1. **`negu-runtime`:** etiqueta `TAG_BIGINT` (`0xfffd_0000_0000_0000`),
   `BigIntHandle(u32)`, `JsBigInt` (`MAX_BIGINT_BITS = 1 << 20`), `Ord` para
   `SymbolId` y tabla inversa `atom_symbol: Vec<Option<SymbolId>>` en
   `AtomTable` para aislar claves símbolo de `Object.keys`/`for..in` y
   exponerlas en `Object.getOwnPropertySymbols` y `Reflect.ownKeys`.
2. **`negu-gc`:** variantes `ObjectKind::{Map, Set, WeakMap, WeakSet,
   ArrayBuffer, TypedArray, DataView, Proxy, RegExp}`, tabla de `bigints` con
   free-list y marcado preciso, y bucle iterativo de ephemerons en `collect`.
3. **`.nbc` v1.1 (compatible con v1.0):** `NBC_MINOR = 1` (el verificador
   acepta `minor <= NBC_MINOR`), `Constant::BigInt(atom_idx)` y opcode
   `op::NEW_REGEXP(pat_atom, flags_atom)`.
4. **`negu-compiler`:** literales `BigInt` (`123n`, `0xffn`, `0b101n`, `0o77n`;
   rechaza decimales/exponentes) y literales `RegExp` (`/pat/flags`) mediante
   `Lexer::scan_regex` llamado explícitamente desde posición primaria.
5. **`negu-builtins` y `negu-vm` (`stdlib2.rs`):** registro y despacho de
   `Symbol`, `Map`, `Set`, `WeakMap`, `WeakSet`, `BigInt`, `ArrayBuffer`,
   `DataView`, las 9 vistas `TypedArray`, `Proxy` (incl. `Proxy.revocable` y
   bypass automático de los ICs T1 al no pertenecer a `is_fast_kind`),
   `Reflect` (13 traps) y `RegExp` (integrado con `match`/`search`/`replace`/
   `replaceAll`/`split`).

Quedan explícitamente fuera de este ADR los escalados `SharedArrayBuffer`,
`Atomics`, escapes de propiedades Unicode (`\p{...}`), grupos nombrados y
lookbehind en `RegExp`, que se posponen a fases posteriores.

## 4. Evidencia

- Pruebas unitarias en `negu-runtime` (`big_int_arithmetic_and_bitwise`),
  `negu-builtins` (`matches_groups_backrefs_lookahead_and_redos_budget`),
  `negu-bytecode` (`verifier_fuzz` validando v1.0 y v1.1 y rechazando v1.2).
- Pruebas de estrés GC con ephemerons en `crates/negu-gc/tests/gc_stress.rs`
  (`weak_map_ephemerons_release_dead_keys_and_cycles` y cadena en orden
  inverso hasta punto fijo).
- Pruebas de integración extremo a extremo y paridad T0 vs T1 en
  `crates/negu-engine/tests/phase5_stdlib_modern.rs` (incluyendo corte ReDoS
  por presupuesto y recolección GC de `WeakMap` desde JS).
- Verificación completa `fmt`, `clippy -D warnings`, `test --workspace`,
  `test -p negu-engine --no-default-features` y `wasm32-unknown-unknown`
  sin dependencias externas ni bloques `unsafe` nuevos.

## 5. Consecuencias

- **Más fácil:** implementar `Promise`, `[Symbol.iterator]`, generadores,
  `async`/`await` y módulos ES sobre símbolos y colecciones reales (`ADR-0023`),
  así como habilitar los directorios de capa 2 en Test262 (`ADR-0025`).
- **Más difícil:** los ICs de T1 excluyen `Proxy` y vistas tipadas por
  seguridad; cualquier ruta rápida futura para `TypedArray` deberá validar
  `byte_offset` y `length` explícitamente.
- **Compromiso:** `BigInt` usa división binaria sencilla y `Map`/`Set` usan
  vector con orden de inserción (óptimo para tamaños pequeños/medios en
  embebidos; tablas hash dedicadas pueden añadirse en Fase 6 si los perfiles
  de `negu-lab` lo justifican).
