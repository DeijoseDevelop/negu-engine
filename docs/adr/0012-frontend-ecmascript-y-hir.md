# ADR-0012: Frontend ECMAScript en `negu-compiler`

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 3
- **Especificación v4.0:** secciones 07, 08, 09 y 20

## Contexto

El compilador provisional de Fases 0–2 solo aceptaba sumas de enteros sin
signo. Para cerrar la puerta de salida de la Fase 3 se requiere un frontend
ECMAScript real, separable del runtime (`--no-default-features`), que emita
`.nbc` verificable (`ADR-0011`) y soporte closures, excepciones y el núcleo
ES6+ necesario para `benchmarks/workloads/` y la suite inicial Test262.

## Opciones consideradas

### Opción A: `Lexer → Parser/AST → HIR → Codegen (.nbc)` (adoptada)

- Fiel a la arquitectura en capas de la especificación §08.
- Permite análisis de captura preciso (promoviendo solo variables realmente
  referenciadas por closures a `UpvalueCell`), hoisting de `var`/`function`,
  TDZ para `let`/`const` y spans exactos para la sección `DEBUG`.
- Cero dependencias externas, cero `unsafe`.

### Opción B: emisión directa en el parser sin AST ni HIR

- Reduce memoria temporal en compilación, pero dificulta el análisis de
  captura para closures, `try`/`catch`/`finally` anidados y la futura
  incorporación de MIR/SSA (§08).

### Opción C: integrar un parser externo como crate

- Descartada por `AGENTS.md` §3.7 (cero dependencias innecesarias y coste de
  tamaño binario/compilación).

## Decisión

Se adopta la **Opción A**:

- Alcance sintáctico de Fase 3: ES5 completo más núcleo ES6+ esencial
  (`let`/`const` con TDZ, funciones flecha, template literals, destructuring,
  parámetros por defecto y rest/spread, `class`, `for...of`, `??`, `**`,
  asignaciones compuestas, `try`/`catch`/`finally` con `catch` opcional y
  etiquetas `break`/`continue`).
- `MAX_PARSE_DEPTH = 64` para prevenir desbordamiento de pila nativa incluso
  en compilaciones de depuración (§20).
- `eval` y `new Function` se difieren a Fase 5 para mantener `negu-builtins` y
  `negu-vm` desacoplados de `negu-compiler` (`AGENTS.md` §3.1 y §3.4).
- MIR/SSA se pospone a Fase 5+ hasta contar con evidencia de benchmarks (§08).

## Evidencia

Las pruebas unitarias de `negu-compiler` compilan y pasan `decode_and_verify`
sobre los 8 patrones representativos (bucles, recursión, closures, flechas,
template literals, `class`, `try`/`catch`/`finally` y destructuring), además
de rechazar sintaxis inválida y anidamiento > 256 niveles. La cobertura
Test262 se documenta en `ADR-0014`.

## Consecuencias

- `negu-compiler` reemplaza completamente el andamiaje provisional de Fase 0.
- Todos los artefactos emitidos pasan por el verificador `.nbc` (`ADR-0011`).
- La separación estricta respecto al runtime queda intacta.
