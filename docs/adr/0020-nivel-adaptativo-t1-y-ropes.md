# ADR-0020: Nivel adaptativo T1, ropes iterativos en `negu-gc` y bucle caliente optimizado

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5
- **Especificación v4.0:** §§10, 11, 14, 15, 19, 21

## Contexto

La línea base de 4 motores de Fase 3 (`ADR-0015`) expuso seis cuellos de
botella claros en el intérprete T0:

- `string-build`: `1 127 ms` fuente / `736.66 ms` `@nbc` por concatenación
  $O(N^2)$ de `JsString` plano.
- `arithmetic-loop`: `2 696 ms` por despacho y operaciones genéricas sin ruta
  rápida `Int32`.
- `fibonacci`: `166.87 ms` por clonar `args.to_vec()` en cada llamada aunque
  no se usase `arguments`.
- `closures`: `198.66 ms`, `object-shapes`: `192.48 ms`, `array-ops`:
  `780.67 ms` por lectura de propiedades sin cachés inline (ICs) y recarga de
  metadatos de `CallFrame` en cada instrucción.

## Opciones consideradas

### Opción A: ropes iterativos en `negu-gc` + tablas laterales T1 acotadas + llamadas sin clonado

- Mantiene `.nbc` 100% inmutable y compartible entre hilos (`Arc<VerifiedModule>`).
- Sustituye el almacenamiento interno de `Heap::strings` por
  `StringEntry::Flat | Cons` (nodos rope cuando `len_a + len_b >= 32`), trazado
  iterativo (`str_worklist` en `Tracer`) y aplanado iterativo OOM-safe
  (`Heap::flatten_string`) para evitar recursión nativa en cadenas de profundidad
  100 000.
- Añade `Tier1State` lateral por `VmContext` (`PropIcTable` de acceso directo
  O(1) acotada estrictamente por `ic_budget_bytes`, defecto `256 KiB`), con
  ICs polimórficas (hasta 4 shapes own, 1 proto con `proto_epoch` en `Heap`,
  sobrescritura own y transición inline), rutas rápidas `Int32` y arrays densos
  `UnboxedI32`/`Compact64`.
- Añade `fn_flags::USES_ARGS` en `.nbc` y `CallFrame::args: Option<Vec<Value>>`
  para eliminar asignaciones `Vec` en llamadas JS normales (`push_call_from_regs`).
- Conserva `ExecutionTier::T0` como oráculo diferencial (`--tier t0|t1`).

### Opción B: emitir opcodes especializados directamente dentro de `.nbc`

- Rompería la inmutabilidad/compartición de `Arc<VerifiedModule>` entre
  contextos y acoplaría el formato `.nbc` a heurísticas de perfilado.

## Decisión

Se adopta la **Opción A**:

1. Ropes `StringEntry::Cons` con `str_worklist` iterativa y `flatten_string`
   iterativo en `negu-gc`.
2. `proto_epoch: u64` e `is_proto: bool` en `Heap` para invalidar al instante
   las ICs de prototipo ante mutaciones sin penalizar objetos ordinarios.
3. `ExecutionTier::{T0, T1}` (defecto `T1`) y `ic_budget_bytes` (defecto
   `256 KiB`) en `VmContext`, `EngineBuilder` y CLI (`--tier t0|t1`).
4. `push_call_from_regs` + caché local de `mod_id`/`fn_idx`/`reg_base`/`pc` en
   `Runner::run_until_depth`.

## Evidencia

### Entorno y datos crudos

- Commit base: `2310a894fb8680a15111ec6f701a7ac37cbdd555`
- `rustc 1.97.1`, `AMD Ryzen 7 7730U`, `Linux 7.0.0-56-generic x86_64`
- Datos crudos (ignorados por git): `benchmarks/results/fase5_t1_20261225/`
- Medición `negu benchmark --mode bytecode --runs 5 --warmup 1 --tier t0|t1`:

| Carga | Fase 3 T0 (`ADR-0015`) | Fase 5 T0 (ropes + calls) | Fase 5 T1 (ICs + `Int32`) | Mejora vs. Fase 3 | Mejora T1 vs. T0 | Peak Heap | GC |
|---|---:|---:|---:|---:|---:|---:|---:|
| `string-build` | 736.66 ms (`@nbc`) | 18.900 ms | **15.192 ms** | **48.5× más rápido** | −19.6% | 5 005 513 B | 3 |
| `arithmetic-loop` | 2 696 ms | 2 164.512 ms | **1 785.866 ms** | **−33.8%** | −17.5% | 5 544 B | 0 |
| `fibonacci` | 166.87 ms | 117.894 ms | **108.287 ms** | **−35.1%** | −8.2% | 5 664 B | 0 |
| `closures` | 198.66 ms | 162.484 ms | **126.210 ms** | **−36.5%** | −22.3% | 157 768 B | 0 |
| `object-shapes` | 192.48 ms | 154.350 ms | **127.086 ms** | **−34.0%** | −17.7% | 14 406 242 B | 4 |
| `array-ops` | 780.67 ms | 637.926 ms | **556.181 ms** | **−28.8%** | −12.8% | 4 006 555 B | 1 |

Verificación diferencial: `crates/negu-engine/tests/phase5_tier1.rs` comprueba
equivalencia exacta `T0` / `T1 (ic_budget=0)` / `T1 (256 KiB)` en overflow
`Int32`, ICs monomórficas/polimórficas/megamórficas, invalidación por
`proto_epoch` y ropes profundos sobrevivientes a `collect_garbage()`.

## Consecuencias

- `string-build` deja de ser cuadrático y pasa de `736.66 ms` (`@nbc`) a
  `15.192 ms` (**48.5×**), sin `unsafe` y con GC iterativo acotado.
- Todas las cargas medidas mejoran entre **28.8% y 97.9%** frente a Fase 3,
  manteniendo `ExecutionTier::T0` intacto como oráculo diferencial.
- Las ICs ya filtran por `ObjectKind` rápido (`Ordinary`/`Array`/`Function`) e
  `is_proto`, listas para convivir con `Accessor` (`ADR-0021`) y `Proxy`
  (`ADR-0022`).
- Sigue siendo `#![no_std] + alloc`, cero dependencias externas y compatible con
  `wasm32-unknown-unknown`.
