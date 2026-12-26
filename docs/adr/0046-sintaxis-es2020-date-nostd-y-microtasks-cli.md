# ADR-0046: Optional chaining, asignación destructuring, tagged templates, `Date` `#![no_std]` y `poll_jobs` en CLI

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Autoría:** equipo de Negu Engine

## Contexto

Para completar las carencias de uso cotidiano señaladas en la evaluación
externa antes de la Fase 7 quedaban pendientes:

1. Encadenamiento opcional (`?.`, `?.[k]`, `?.()`, `delete a?.b`).
2. Asignación destructuring (`[a, b] = [b, a]`, `({ a = 1, b: c, ...r } = obj)`).
3. Tagged templates con cadenas cocidas y `strings.raw`.
4. `Date` básico sin introducir `std` en el núcleo `#![no_std]` ni inflar
   `ObjectKind` más allá de `16 B` ni alterar el perfil Nano.
5. Drenado automático de microtasks pendientes (`Promise.resolve().then(...)`)
   en `negu run`.

## Opciones consideradas

1. **Añadir `std::time` al núcleo o una nueva variante pesada en `ObjectKind`:**
   - Ventaja: menos fontanería en los hosts.
   - Coste: rompe los invariantes `#![no_std]` (`AGENTS.md` §3.2) y de tamaño
     `ObjectKind <= 16 B` (`ADR-0027`).
2. **Aritmética civil `#![no_std]` en `negu-builtins/src/date.rs`, reloj
   inyectado en `VmContext`, `date_proto` dentro de `ModernIntrinsics` sobre
   `ObjectKind::PrimitiveWrapper`, soporte sintáctico sin opcodes nuevos y
   `poll_jobs` explícito en `negu-cli`:**
   - Ventaja: preserva `#![no_std]`, cero dependencias externas,
     `ObjectKind <= 16 B`, cero cambios en `.nbc`, Nano intacto y reloj
     determinista controlable por el host.
   - Coste: `Date` opera en UTC-0 (sin base de zonas horarias IANA/tzdata).

## Decisión

Se adopta la **opción 2**:

- **Optional chaining:** `TokenKind::QuestionDot` (distinguiendo `a ? .5 : 1`),
  `ExprKind::OptionalChain` con `OptionalOp`, cortocircuito mediante
  `op::JMP_NULLISH` preservando `this` en `obj?.m()` y `a?.b.m()`, y soporte
  en `delete a?.b` / `delete a?.[k]`.
- **Asignación destructuring:** gramática de cobertura para `{ a = 1 }` en
  `parser.rs` y `emit_destructure_assign` / `emit_assign_target` en
  `codegen.rs` evaluando primero el RHS y dejándolo en el acumulador, con
  valores por defecto, `...rest` (excluyendo claves literales extraídas en
  objetos) y destinos anidados (`Ident`/`Member`/`PrivateMember`/`Index`).
- **Tagged templates:** el lexer emite `(cooked, raw)` normalizando
  `\r\n`/`\r` a `\n`; `ExprKind::TaggedTemplate` crea el array `strings` con
  su propiedad `raw` y llama al tag preservando `this` en llamadas de método.
- **`Date` `#![no_std]` y reloj de host:** `crates/negu-builtins/src/date.rs`
  implementa `time_clip`, aritmética civil de Howard Hinnant, parseo ISO-8601
  y básico, getters/setters y formateadores en UTC-0. `date_proto` reside solo
  en `ModernIntrinsics` y el timestamp vive en `ObjectKind::PrimitiveWrapper`.
  `VmContext` añade `clock: Option<Rc<dyn Fn() -> f64>>` (por defecto `0.0`),
  expuesto en `negu_engine::Context::set_clock`; `negu-cli`, `negu-aot-rt` y
  `negu-test262` inyectan `SystemTime::UNIX_EPOCH`.
- **`poll_jobs` en CLI:** `negu-cli` drena `engine.poll_jobs(&mut ctx, usize::MAX)`
  tras evaluar script/módulo/`.nbc` y antes de imprimir el valor final.

## Evidencia

`crates/negu-engine/tests/semantics_regression.rs` valida `?.` (incl. `delete`,
receptor `this` y ternario `? .5 : 1`), `[a, b] = [b, a]` con anidamiento/
defaults/rest, tagged templates (cocidas, `raw` y receptor `this`), `Date` con
reloj inyectado (incl. años bisiestos, `Date.UTC`, `setUTCFullYear`,
`Invalid Date`, `RangeError` en `toISOString` y `size_of::<ObjectKind>() <= 16`).
`crates/negu-cli/tests/cli_promises.rs` verifica que `negu run` imprime `42`
para `Promise.resolve(42).then(v => print(v))`. La verificación cubre
`wasm32-unknown-unknown` con `--no-default-features`, `--features nano` e
`--features intl`, perfiles `nano`/`full`/`fixed-handles` y `backends/negu-aot`.

## Consecuencias

- **Más fácil:** ejecutar scripts modernos y utilidades que usan `?.`,
  intercambio por destructuring, tagged templates, `Date` determinista y
  promesas de nivel superior en `negu run`.
- **Más difícil:** `Date` opera en UTC-0 y no incluye zonas horarias locales
  del SO ni parsers de formatos históricos ambiguos de RFC.
- **Límites conocidos:** la medición diferencial contra QuickJS-ng, el ratchet
  de Test262 (incluyendo `built-ins/Date`) y la auditoría honesta de
  conformidad se consolidan en `ADR-0047`.
