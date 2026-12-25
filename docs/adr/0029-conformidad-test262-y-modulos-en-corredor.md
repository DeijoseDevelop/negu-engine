# ADR-0029: Conformidad Test262 base, corrección de registros y módulos ES en el corredor

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre de deudas de conformidad Test262)
- **Especificación v4.0:** secciones 15, 19, 20 y 22

## Contexto

El muestreo de fallos de `tc39/test262` (`3bdf15a6e251`) tras `ADR-0025`
evidenció cuatro causas transversales de fallo que afectaban a cientos de
pruebas simultáneamente:

1. `InvalidRegisterIndex` en `ExprKind::New` (`codegen.rs`) al invocar
   `new Foo()` con `argc == 0`, porque `alloc_contiguous(0)` devolvía
   `next_reg == frame_size`, rechazado por el verificador `.nbc`.
2. `Runner::unwind` solo leía `name`/`message` de `ObjectKind::Error`,
   convirtiendo objetos ordinarios como `Test262Error` en
   `Error: [object Object]`.
3. Brechas de especificación en capa 1: propiedades propias `length`/`name` en
   funciones (`CONFIGURABLE`), `Boolean.prototype` como objeto ordinario en
   lugar de `PrimitiveWrapper(false)`, etiquetas incompletas en
   `Object.prototype.toString` sin `[Symbol.toStringTag]`, ausencia de
   `toLocaleString` y `Number.prototype.{toFixed,toPrecision,toExponential}`, y
   sobrescritura de atributos previos en `Object.defineProperty`.
4. `negu-test262` omitía todos los tests con `flags: [module]` y
   `conformance/test262.toml` mantenía en `unsupported_features` las 15
   características implementadas en `ADR-0028`.

## Opciones consideradas

### Opción A: correcciones puntuales de alto impacto + `Test262ModuleLoader`

- Corrige `ExprKind::New` (`call_base = if argc == 0 { callee_reg } else { base }`),
  auditando todos los sitios de `CALL`, `CALL_METHOD` y `CONSTRUCT` en
  `codegen.rs`.
- Actualiza `Runner::unwind` para leer `.name`/`.message` de cualquier objeto
  lanzado.
- Define `length`/`name` propios (`PropertyAttrs::CONFIGURABLE`) en
  `def_native` y `op::MAKE_CLOSURE` (junto con `Function.prototype.constructor = Function`
  de `ADR-0028`).
- Inicializa `Boolean.prototype` como `PrimitiveWrapper(Value::FALSE)` con
  validación estricta de receptor en `toString`/`valueOf`.
- Amplía `Object.prototype.toString` a todas las etiquetas de capa 1 y capa 2 y
  consulta `[Symbol.toStringTag]`.
- Implementa `toLocaleString` mínimo en `Object`/`Array`/`Number` y
  `Number.prototype.{toFixed,toPrecision,toExponential}` (`#![no_std]`, con
  validación `RangeError` y receptor numérico).
- Ajusta `Object.defineProperty` para preservar atributos existentes en
  actualizaciones parciales, validar redefiniciones incompatibles de
  propiedades no configurables (lanzando `TypeError`) y permitir actualizar el
  valor de propiedades no configurables que sí son `writable`.
- Añade `Test262ModuleLoader` (confinado dentro de `conformance/vendor/test262`)
  y soporte de `flags: [module]` (incluyendo `module` + `async` con `$DONE` y
  `poll_jobs`) en `negu-test262`, retirando las 15 etiquetas ya implementadas
  de `unsupported_features` en `conformance/test262.toml` (manteniendo solo
  `tail-call-optimization`, `Intl`, `dynamic-import`, `import-assertions`,
  `import-attributes` y `top-level-await`).

### Opción B: reescribir el subsistema de descriptores y prototipos antes de medir Test262

- Descartada porque introduce cambios amplios innecesarios antes de aislar el
  impacto real en la corrida completa de `ADR-0031`.

## Decisión

Se adopta la **Opción A**. Se confirma además que los separadores numéricos
(`1_000`, `0xff_ff`, `1_000n`) ya estaban implementados en
`crates/negu-compiler/src/lexer.rs` y quedan cubiertos en la prueba de
regresión.

## Evidencia

- Suite `crates/negu-engine/tests/phase5_es_core.rs`: 5/5 pruebas pasan en T0
  y T1 (incluye `test262_core_conformance_fixes` y verificación directa de
  `UncaughtException { name: "Test262Error", message: "fallo" }`).
- Pruebas unitarias `negu-test262`: 2/2 pasan (`loads_dirs_and_features_from_test262_toml`
  y `module_loader_blocks_escape_outside_vendor_root`).
- Los 5 comandos de `AGENTS.md` §6 pasan con 0 warnings y 0 errores.
- Muestreo rápido `--release` (`negu-test262 run --filter ...`, commit
  `3bdf15a6e251`):

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Boolean` | `26` | `25` | `0` | `0` |
| `built-ins/Object` | `1113` | `2302` | `0` | `0` |

La corrida completa de los 17 directorios base y los 30 directorios ampliados
(con las 15 etiquetas recién habilitadas y módulos ES activos) se publicará en
`ADR-0031`.

## Consecuencias

- Desaparece el fallo estructural `InvalidRegisterIndex` en `new Foo()` sin
  argumentos.
- Los mensajes de excepción en errores personalizados (`Test262Error`) son
  diagnósticos reales y no `[object Object]`.
- `negu-test262` ahora ejecuta tests de módulos ES y las características de
  `ADR-0028` sin omitirlas ni escapar del árbol de `vendor/test262`.
- La compatibilidad de `Object.defineProperty`, `length`/`name`,
  `Object.prototype.toString`, `Boolean.prototype` y `Number.prototype` mejora
  la conformidad del núcleo sin dependencias externas ni cambios en `.nbc`.
