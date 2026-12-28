# ADR-0073: Instrumentación del compilador, internado rápido y plegado puro de constantes

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 3, etapa E: `E1`–`E5`)
- **Especificación v4.0:** §§08, 09, 21

## Contexto

Con el formato `.nbc` y la ruta fija de Nano consolidados (`ADR-0071`, `ADR-0072`), el compilador (`crates/negu-compiler`) presentaba trabajo repetido medible antes de optimizar el intérprete:
- `AtomPool::intern_str` convertía cada identificador y literal ASCII a `Vec<u16>` antes de consultar `BTreeMap<Vec<u16>, u32>`.
- `Lexer::read_ident_or_keyword` decodificaba UTF-8 carácter por carácter incluso para identificadores puramente ASCII.
- `compile_inner` construía `LineIndex::new(source)` aun cuando `emit_debug == false`.
- Expresiones constantes puras (aritmética, bit a bit, comparaciones estrictas, `typeof` de literales, concatenación de strings cortos, ternarios y ramas `if` muertas sin hoisting) emitían código redundante y temporales innecesarios.

## Opciones consideradas

### Opción A: Introducir nuevos opcodes fusionados y optimizaciones agresivas sobre HIR

- Altera la ISA `.nbc`, exige actualizar verificador, desensamblador, depuración, VM y ambos backends AOT, y modifica el contrato de contabilidad de presupuesto entre imágenes distintas (`E5`). Descartado por ahora.

### Opción B: Instrumentar por fase, reducir trabajo repetido en lexer/AtomPool/LineIndex y aplicar plegado puro verificable contra variante de referencia

- Mantiene intacta la ISA `.nbc` v1.2, el contrato de presupuesto por operación lógica entre T0, T1 y AOT (`E5`), y `CompileOptions { emit_debug: bool }`.
- Conserva `compile_to_nbc_reference` (sin plegado) como oráculo diferencial de `compile_to_nbc`.

## Decisión

Se adopta la **Opción B**:

1. **E1 (`crates/negu-compiler/src/lib.rs`, `crates/negu-engine/examples/compile_profile.rs`):**
   - `CompileStageMetrics` y `compile_with_metrics(source, opts, is_module)` miden por separado `parse_ns`, `hir_ns`, `codegen_ns`, `total_ns`, tamaños y conteos de instrucciones/átomos/constantes/registros.
2. **E2 (`crates/negu-compiler/src/{span.rs, lexer.rs, codegen.rs}`):**
   - `AtomPool` incorpora `latin1_map: BTreeMap<Box<[u8]>, u32>` con consulta directa sobre `&[u8]` para `is_ascii()` (`0` asignaciones en hit), sincronizado con `intern_utf16` cuando todas las unidades son `<= 0xFF`.
   - `Lexer::read_ident_or_keyword` añade fast-path ASCII (`b < 0x80` / `is_ascii_alphanumeric`) preservando escapes Unicode, ubicaciones, directivas estrictas y ASI.
   - `compile_inner_opt` evita construir `LineIndex::new(source)` cuando `!opts.emit_debug` (y se añade `LineIndex::empty()` por seguridad).
3. **E3 & E4 (`crates/negu-compiler/src/{lib.rs, codegen.rs}`):**
   - `compile_to_nbc_reference` compila con `optimize = false`; `compile_to_nbc` y `compile_module_to_nbc` usan `optimize = true`.
   - `try_eval_const_expr` pliega expresiones estrictamente puras sobre `Undefined`/`Null`/`Bool`/`Number`/`String` (límite de profundidad `64`, IEEE 754 exacto para `-0.0`, `NaN`, `Infinity`, `1 ** NaN`, `ToInt32`/`ToUint32`, concatenación de strings `<= 256` unidades, lógicos y ternarios).
   - `StmtKind::If` omite ramas muertas sólo cuando `cond` es constante pura y `hir::collect_hoisted_vars` confirma ausencia de `var`/`function` hoisted en la rama descartada.
4. **E5 (Presupuesto):** sin nuevos opcodes fusionados; sobre la misma imagen `.nbc`, T0, T1 y AOT cobran exactamente la misma operación lógica.

## Evidencia

`crates/negu-engine/examples/compile_profile.rs` en `release` (mediana de 5 corridas tras 1 calentamiento, `benchmarks/results/e-compiler/before.json` → `after.json`):

| Caso | Modo | Total antes (µs) | Total después (µs) | Delta | Codegen antes → después (µs) | `.nbc` (B) | Insns |
|---|---|---:|---:|---:|---:|---:|---:|
| `startup` | `compact` | 3.4 | 3.4 | +1.2 % | 1.9 → 1.9 | 246 → **244** | 16 → **15** |
| `fibonacci` | `compact` | 6.9 | 6.7 | -2.8 % | 3.3 → 3.1 | 341 → 341 | 42 → 42 |
| `closures` | `compact` | 24.1 | 24.3 | +0.6 % | 9.8 → 9.6 | 658 → 658 | 115 → 115 |
| `richards` | `debug` | 488.8 | 454.7 | **-7.0 %** | 192.1 → 171.5 | 10 478 → 10 478 | 1 545 → 1 545 |
| `richards` | `compact` | 409.4 | 387.2 | **-5.4 %** | 155.3 → 138.5 | 6 454 → 6 454 | 1 545 → 1 545 |
| `deltablue` | `compact` | 726.2 | 691.3 | **-4.8 %** | 296.9 → **251.2** | 12 046 → 12 046 | 3 058 → 3 058 |
| `app-bundle` | `compact` | 3 396.4 | 3 039.8 | **-10.5 %** | 1 312.0 → 1 347.1 | 68 728 → 68 728 | 16 751 → 16 751 |
| `es-module` | `debug` | 13.6 | 12.1 | **-10.7 %** | 8.5 → 7.8 | 666 → 666 | 42 → 42 |
| `es-module` | `compact` | 10.9 | 10.2 | **-6.0 %** | 6.6 → 6.1 | 498 → 498 | 42 → 42 |
| `unicode-strings` | `compact` | 11.4 | 11.1 | -2.6 % | 6.1 → 6.0 | 537 → 537 | 60 → 60 |
| `deep-blocks` | `compact` | 11.0 | 11.1 | +0.5 % | 3.3 → 3.2 | 241 → **209** | 25 → **9** |

Nota: en `app-bundle debug` el total pasó de `3 466.0` a `3 584.0 µs` (+3.4 %, dentro de la variabilidad de una carga de 3.5 ms bajo cuota del 75 % de 1 núcleo).

Pruebas diferenciales: `crates/negu-engine/tests/compiler_opt_differential.rs` (`--release`) **2/2** aprobadas (`compile_to_nbc` vs `compile_to_nbc_reference` en T0 y T1 sobre las 16 cargas y casos borde `-0`, `NaN`, `Infinity`, `1 ** NaN`, bit a bit, `typeof`, `if (false) { var hoisted }`, `eval`, TDZ y excepciones estrictas). En `debug` se ejecutan los casos borde y las 5 cargas rápidas (`startup`, `rules-short`, `host-calls`, `plugin-sandbox`, `service-steady`); las 16 completas se verifican en `--release`.

## Consecuencias

- **Más fácil:** menor tiempo de compilación en módulos y aplicaciones medianas (`-5 %` a `-10.7 %`), menor código en expresiones constantes puras y oráculo de referencia permanente (`compile_to_nbc_reference`).
- **Más difícil / límites:** el plegado no cubre todavía propiedades constantes ni propagación de copias sobre HIR (no se justificó añadir complejidad sin evidencia previa de impacto).
- **Compatibilidad:** `.nbc` v1.2, `CompileOptions`, VM, depuración y AOT no sufren cambios incompatibles.
