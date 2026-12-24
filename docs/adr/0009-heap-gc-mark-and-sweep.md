# ADR-0009: Heap administrado, GC Mark-and-Sweep preciso y política de evolución

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 2
- **Especificación v4.0:** secciones 14, 19, 20, 23, 24

## Contexto

La Fase 2 requiere un heap administrado sobre los handles indexados elegidos
en `ADR-0006` (`handle_raw`), recolección precisa de grafos cíclicos,
raíces seguras en Rust y fallo controlado ante OOM (`AGENTS.md` §5,
especificación §14 y §20). Además, la sección 24 de la especificación pide
documentar explícitamente la política de evolución del GC.

## Opciones consideradas

### Opción A: Mark-and-Sweep preciso e iterativo sobre `handle_raw` (adoptada)

- Tabla de handles con reciclaje `O(1)` mediante *free-list* (`HandleSlot`),
  separando objetos (`ObjectHandle`) y strings (`StringHandle`).
- Marcado **iterativo** con *worklist* explícita (evita desbordar la pila
  nativa en grafos profundos).
- Contabilidad estricta de bytes (`allocated_bytes`, `peak_bytes`,
  `heap_limit_bytes`) con `try_reserve` en los vectores de respaldo: ante
  presión se dispara GC y, si sigue sin caber, se devuelve
  `Err(GcError::OutOfMemory)` sin `panic!`.
- Hooks de *write barrier* (`Heap::write_barrier`) presentes desde el inicio
  (no-op en Fase 2) para habilitar evolución futura sin reescribir la VM ni
  los builtins.
- 100% seguro en Rust (`unsafe_code = "deny"`), `#![no_std]` + `alloc`.

### Opción B: Conteo de referencias + detector de ciclos (estilo QuickJS-ng)

- Liberación determinista de temporales sin pausas de barrido.
- Descartada para el núcleo inicial: encarece cada copia/asignación de slot
  en la VM, requiere un detector de ciclos separado y dificulta la futura
  compactación/barreras de Fase 8.

### Opción C: GC generacional o concurrente desde Fase 2

- Descartada: viola la regla de la especificación (§14 y §24) de no
  introducir complejidad incremental/generacional sin trazas y mediciones
  reales que lo justifiquen.

## Decisión

1. Adoptar **Mark-and-Sweep preciso, monohilo e iterativo** (Opción A) en
   `negu-gc` con `RootStack`/`HandleScope` y el trait `TraceRoots`.
2. Establecer como **contrato de OOM** que toda asignación del heap
   verifique `heap_limit_bytes` mediante aritmética comprobada y
   `try_reserve`, devolviendo `GcError::OutOfMemory` sin abortar el host.
3. **Política de evolución del GC (puertas empíricas):**
   - **Etapa actual (Nano/Core, Fase 2–5):** Mark-and-Sweep preciso
     iterativo con `growth_factor_pct = 200` (2.0×) y `free-list` de
     handles.
   - **Promoción a incremental tricolor (Fase 8):** solo si cargas reales
     muestran pausas **p99 > 8 ms** en escritorio o **> 16 ms** en móvil.
   - **Promoción a generacional (nursery + remembered sets):** solo si el
     perfil de asignación muestra > 70% de mortalidad joven causando sobrecoste
     de barrido > 15% del tiempo total.
   - **Promoción a compactador:** solo si la fragmentación sostenida supera
     el **30%** en procesos de larga duración (`handle_raw` ya permite
     compactar sin reescribir referencias en frames/campos).

## Evidencia

Validación funcional en `crates/negu-gc/tests/gc_stress.rs`:

- Recolección completa de ciclos (`live_objects` y `allocated_bytes` caen a
  `0` al soltar raíces).
- Marcado iterativo de grafos de `50 000` objetos encadenados sin stack
  overflow.
- Barrido de inyección de OOM (`heap_limit` de `0` a `2048 B`): cero
  pánicos y preservación íntegra de objetos enraizados.
- Reciclaje de handles: `20 000` objetos temporales mantienen
  `handle_capacity < 512`.

## Consecuencias

- Más fácil: añadir shapes, strings y builtins en Fase 2 con seguridad de
  memoria garantizada por Rust (`unsafe_code = "deny"`), compilar a
  `wasm32-unknown-unknown` y probar inyección de OOM determinista.
- Más difícil: pausas *stop-the-world* proporcionales al grafo vivo hasta
  que una futura fase habilite marcado incremental/generacional.
- Impacto en perfiles: Nano usa el mismo colector con `heap_limit_bytes`
  acotado; Core/Full ajustan umbrales por configuración.
