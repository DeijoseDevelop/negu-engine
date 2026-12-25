# ADR-0016: Cola de jobs controlada por el host, cancelación asíncrona y reentrada GC-safe

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 4
- **Especificación v4.0:** §§11, 18, 19, 20 (`AGENTS.md` §3.8)

## Contexto

La Fase 4 exige una frontera de host/FFI robusta (`libnegu`) antes de exponer la
ABI C. Al auditar `negu-vm` se detectaron tres carencias concretas que habrían
provocado bugs de seguridad de memoria lógica y de control de ejecución en
embebidos reales:

1. **Enraizamiento GC incompleto durante callbacks del host:** en
   `Runner::push_call` (`FunctionTarget::Host`), el callback recibía `&mut VmContext`
   mientras `regs`, `frames`, `acc`, `temp` e `iter_stack` vivían en el `Runner`
   externo fuera de `ctx.roots`. Si el host asignaba objetos o invocaba JS y se
   disparaba GC, podía recolectar referencias vivas del marco externo.
2. **Reentrada recursiva rota:** `HostCallback` era `Box<dyn FnMut(...)>` y se
   intercambiaba temporalmente por un closure dummy que devolvía `undefined`,
   rompiendo llamadas recursivas `JS -> host foo() -> JS -> host foo()`.
3. **Ausencia de cola de jobs, cancelación asíncrona y límites de módulos:**
   sin `InterruptHandle`, un bucle infinito solo podía detenerse agotando el
   presupuesto de instrucciones, y el host no tenía `enqueue_job`/`poll_jobs` ni
   tope de módulos cargados por contexto (`max_modules`).

## Opciones consideradas

### Opción A: `Rc<dyn Fn>`, `RootScope` de marco externo, `VecDeque<Job>` y `Arc<AtomicBool>`

- Cambia `HostCallback` a `Rc<dyn Fn(&mut VmContext, Value, &[Value]) -> Result<Value, VmError>>`.
- Antes de invocar un callback del host, copia todas las raíces activas del
  `Runner` externo al `RootStack` dentro de un `RootScope` protegido por un guard
  `Drop` (`HostCallGuard`), que también sincroniza `active_call_depth` y
  `active_budget`.
- Mantiene `jobs: VecDeque<Job>` trazado por `VmRoots` y `ContextRoots`, y
  `InterruptHandle(Arc<AtomicBool>)` consultado en cada frontera de llamada,
  bucles largos de builtins y cada 256 instrucciones del intérprete.
- Todo permanece `#![no_std] + alloc`, cero dependencias externas y cero `unsafe`.

### Opción B: `Rc<RefCell<dyn FnMut>>` + mover `Runner` entero dentro de `VmContext`

- Mantendría closures `FnMut`, pero `RefCell::borrow_mut()` entraría en pánico al
  invocar recursivamente el mismo callback host (`JS -> host foo -> JS -> host foo`).
- Mover `Runner` a una pila en `VmContext` añadía indirección innecesaria al
  bucle caliente de T0.

### Opción C: mantener `Box<dyn FnMut>` y posponer la cola de jobs a Fase 5

- Dejaría un bug real de GC en `negu-ffi` y violaría el invariante de
  `AGENTS.md` §3.8 (el host controla el drenado de microtasks).

## Decisión

Se adopta la **Opción A**:

1. `InterruptHandle(Arc<AtomicBool>)` con `request_interrupt` (`Release`),
   `clear` (`Release`) e `is_interrupted` (`Acquire`), generando
   `VmError::Interrupted` / `Error::Interrupted` no capturable por `try`/`catch`.
2. Cola `VecDeque<Job>` por `VmContext` con límite `max_jobs` (defecto `4096`),
   `enqueue_job`, `pending_jobs`, `clear_jobs` y `poll_jobs` en orden FIFO estricto.
3. Límite `max_modules` por contexto (defecto `1024`), validado en
   `VmContext::load_module` antes de internar átomos o strings.
4. `HostCallback = Rc<dyn Fn(...)>` y `HostCallGuard` con `RootScope` y
   sincronización compartida de `active_call_depth` y `active_budget` entre
   llamadas reentrantes.
5. Helpers seguros de contexto (`validate_value`, `get_global`, `set_global`,
   `alloc_string_utf8`, `collect_garbage`) reutilizables directamente desde
   `negu-ffi`.

Se descarta `RefCell<dyn FnMut>` por romper la reentrada recursiva del mismo
callback host y se descarta posponer `poll_jobs` o `InterruptHandle` a Fase 5.

## Evidencia

La decisión es de corrección semántica, seguridad frente al GC y contrato de
integración (no una optimización especulativa). Verificada mediante
`crates/negu-engine/tests/phase4_host.rs`:

- `poll_jobs_runs_fifo_supports_reenqueue_gc_and_queue_limit`: orden FIFO,
  supervivencia tras `collect_garbage()`, re-encolado desde job y `JobQueueFull`.
- `interrupt_from_another_thread_breaks_try_catch_loop_and_recovers`:
  interrupción desde hilo secundario rompiendo `try { while (true) {} } catch (e) { 42; }`
  con `Error::Interrupted` y recuperación tras `clear()`.
- `module_limit_is_enforced_per_context`: `Error::ModuleLimitExceeded`.
- `recursive_reentrancy_preserves_outer_frame_across_gc`: recursión
  `JS -> host -> GC + JS -> host` conservando objetos y strings en todos los
  marcos externos (`vivo-4|vivo-3|vivo-2|vivo-1|vivo-0`).
- `reentrant_calls_share_instruction_budget_and_stack_limit`: presupuesto y
  límite de pila compartidos sin reinicio a través de reentrada.

Coste en el bucle caliente de T0: una comprobación de máscara `(budget & 0xFF) == 0`
(una rama predecible cada 256 instrucciones) y cero overhead adicional cuando no
se invocan callbacks del host.

## Consecuencias

- `negu-ffi` puede exponer `negu_register_native`, `negu_call`,
  `negu_enqueue_job`, `negu_poll_jobs` y `negu_interrupt` sin bugs de GC ni de
  reentrada.
- Futuras implementaciones de `Promise` (Fase 5) podrán reutilizar directamente
  la cola `jobs` existente.
- Los callbacks de host deben usar interior mutability (`Cell`/`RefCell` o
  `user_data` en C) si necesitan mutar estado propio; el API `make_host_callback`
  pasa de `FnMut` a `Fn`.
- Compatible al 100% con `#![no_std] + alloc` y `wasm32-unknown-unknown`.
