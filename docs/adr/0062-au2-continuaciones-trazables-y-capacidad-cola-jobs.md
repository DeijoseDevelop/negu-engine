# ADR-0062: eliminar retención en continuaciones async y ajustar capacidad de cola de jobs

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU2, previa a Fase 7)
- **Especificación v4.0:** §§7, 9, 14, 18, 20

## Contexto

La auditoría inicial (`benchmarks/results/a1-baseline-9cbfc31/audit-repro-before.json`) reprodujo dos fallos distintos en tareas asíncronas:

1. `async function f() { for (let i = 0; i < 100000; i++) await 1 }` agotaba memoria antes de 30 000 esperas tanto con 64 MiB como con 256 MiB. La reproducción instrumentada confirmó que cada `await` añadía tres cierres Rust a `ctx.host_fns` (`asyncResumeOk`, `asyncResumeErr`, `promiseJob`), alcanzando `61 444` entradas a los `20 480` ciclos y desbordando el índice `u16` (`65 535`) con `VmError::OutOfMemory`. Además, `Proxy.revocable` insertaba otro cierre en `ctx.host_fns`.
2. Una ráfaga de `5 000` `Promise.resolve().then(...)` fallaba en el CLI con `JobQueueFull` porque `DEFAULT_MAX_JOBS` en el núcleo es `4 096` y el CLI no permitía configurarlo. Al auditar la cola se detectó además que `VmContext::drain_finalizers_to_jobs` descartaba los finalizadores pendientes restantes si la cola se llenaba tras invocar `take_pending_finalizers()`.

## Opciones consideradas

### Opción A: ampliar `HostFnId` a `u32` y aumentar `DEFAULT_MAX_JOBS` en el núcleo

- Retrasaría el fallo de `await` sin corregir la fuga ni liberar memoria.
- Descartada: viola la política de memoria acotada y retiene callbacks internos indefinidamente.

### Opción B: continuaciones internas sin estado con `NativeFnId` y `upvalues` trazados por GC

- Asignar identificadores `NativeFnId` internos (`554..=567`) para reacciones de `Promise`, `resolve`/`reject` con celda compartida `alreadyResolved`, reanudaciones de `async`/`async*`, getter de namespace de módulos, `finally`, ejecutor de capacidades, combinadores (`all`/`race`/`allSettled`/`any`) y `Proxy.revoke` (limpiando la celda tras revocar).
- Leer los datos capturados desde `ObjectKind::Function(fd).upvalues` en el heap GC (pasando `fn_obj` a `call_native_layer2` y `call_native_async_intl`), y **eliminar `push_host_fn`**. `ctx.host_fns` queda reservado exclusivamente a funciones registradas explícitamente por el host.
- Corregir `drain_finalizers_to_jobs` devolviendo al heap (`restore_pending_finalizers`) los finalizadores que no quepan cuando `self.jobs.len() >= self.max_jobs`.
- Mantener `DEFAULT_MAX_JOBS = 4096` en `negu-vm` y fijar un límite finito mayor en `negu-cli` (`DEFAULT_CLI_MAX_JOBS = 65_536`) junto con la opción explícita `--max-jobs <N>` en `run` y `benchmark`.

### Opción C: drenar microtareas implícitamente dentro del bucle JS

- Descartada: rompe `AGENTS.md` §3.8 (el host controla el bucle de eventos y decide cuándo llamar a `poll_jobs`).

## Decisión

Se adopta la **Opción B**. Las continuaciones internas de promesas, generadores asíncronos, namespaces de módulos y `Proxy.revocable` ya no ocupan `ctx.host_fns`, y `drain_finalizers_to_jobs` preserva el resto de finalizadores pendientes ante `JobQueueFull`. El núcleo conserva `DEFAULT_MAX_JOBS = 4096` y el CLI usa `DEFAULT_CLI_MAX_JOBS = 65_536` con `--max-jobs` configurable.

## Evidencia

- **Reproducción previa (`audit_au2` antes del cambio):** `0/3` aprobadas; `host_fns` creció a `61 444` en `20 480` polls de `await` y de `1` a `5` en el control con un `await` y `Proxy.revocable`.
- **Serie de `100 000 await` (`benchmarks/results/au2-await-series.json`):**
  - `64 MiB`, 3 tandas consecutivas en el mismo contexto sin reinstalar módulo: progreso exacto `100 000` en cada tanda, promesa resuelta y residuales en cero. Tras GC: en mitad de cada tanda `70 148 B`, `491` objetos vivos, `317` strings, `host_fns=1`, `jobs=1`; al cierre de las tandas 1, 2 y 3: exactamente `68 788 B`, `481` objetos vivos, `315` strings, `host_fns=1`, `jobs=0`.
  - `256 MiB`, `100 000 await`: cierre idéntico (`68 788 B`, `481` objetos, `315` strings, `host_fns=1`, `jobs=0`).
- **Límite de cola y finalizadores:** `max_jobs(4096)` acepta `4 095` y `4 096`, rechaza `4 097` con `Error::JobQueueFull`, drena los `4 096` en orden FIFO y preserva ambos finalizadores pendientes (`[101, 202]`) para drenarlos cuando la cola recupera espacio.
- **Ráfaga CLI (`cli_promises`):** `5 000` `Promise.resolve().then(...)` se ejecutan exactamente `5 000` veces en orden FIFO tras el script (`top\n5000 true\n`), y `--max-jobs 4096` devuelve `Cola de trabajos llena`.
- **Verificaciones:** las 5 puertas §6 en verde, `check-nano-symbols.sh` sin símbolos fugados, suite AOT (LLVM y Cranelift) en verde y ratchet Test262 `23048/23048` aprobadas (`0` regresiones).

## Consecuencias

- Las cadenas prolongadas de `await` ya no saturan `ctx.host_fns` ni retienen memoria por iteración una vez recolectadas.
- `ctx.host_fns` refleja estrictamente las capacidades registradas por el host y mantiene su límite `u16`.
- El presupuesto de instrucciones se propaga a través de las reacciones de promesas y continuaciones asíncronas en lugar de reiniciar a `500_000`.
- Los finalizadores pendientes no se pierden si coinciden con una cola llena.
- Sin cambios en ABI C, formato `.nbc` ni tamaño de `ObjectKind`.
