# ADR-0098: Caché global por módulo y sondeo lineal en cachés IC

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, V
- **Especificación v4.0:** §§10–11 y §21–22

## Contexto

El diagnóstico [R1–R6](../../benchmarks/r-diagnostico.md) identificó dos costes
dominantes en `V`:

1. En `arithmetic-loop` (10 M iteraciones), pasar los acumuladores de global a
   local redujo el tiempo un **78,2 %** en Nano T0 (`2 012 → 438 ms`),
   **85,8 %** en Core T0 (`3 972 → 563 ms`) y **37,3 %** en Core T1
   (`903 → 566 ms`), porque T0 carecía de caché global y T1 ejecutaba hashing en
   `Tier1State` en cada iteración.
2. En `richards` y `deltablue`, T1 registró **2,65 M + 1,22 M** y
   **2,10 M + 0,49 M** fallos de IC respectivamente con `megamorphic_sites = 0`,
   atribuibles a una tabla directa de 1 slot sin sondeo lineal y al corte de
   crecimiento por colisiones en `cap < 1024`. Además, `dispatch_until`
   repetía `lookup_get`/`lookup_set` al caer a las rutas lentas.

## Opciones consideradas

### Opción A: ampliar únicamente el presupuesto de `Tier1State`

- No beneficia a Nano T0 ni a Core T0.
- Mantiene hashing por iteración para `LOAD_GLOBAL`/`STORE_GLOBAL` en T1 y
  no resuelve las colisiones entre sitios con el mismo cubo inicial.

### Opción B: caché directo de slots globales en `LoadedModule` + sondeo lineal de 4 slots en `Tier1State`

- Añade en `LoadedModule` una tabla lateral perezosa (`0 B` si el módulo no
  accede a globales): `(global_cache_shape, global_cache_epoch, global_slots: Vec<u32>)`
  indexada por `a_idx`, con bit alto `GLOBAL_SLOT_WRITABLE`.
- Solo almacena propiedades propias de datos del objeto global ordinario (nunca
  proxies, accessors, heredadas ni ausentes). Se invalida automáticamente al
  cambiar `global_obj.shape` o `heap.proto_epoch()`.
- Garantiza en `Heap::set_property_attrs_checked` que añadir una propiedad a
  un objeto en modo diccionario también incrementa `proto_epoch`.
- Beneficia a **Nano T0, Core T0, Core T1 y Full T1** sin añadir tablas
  adaptativas T1 a Nano ni cambiar el formato `.nbc`.
- En `Tier1State`, introduce sondeo lineal acotado (`PROBE_LEN = 4`), permite
  redimensionado por colisiones (`collisions >= 256`) hasta `max_cap` y evita
  el doble `lookup_get`/`lookup_set` en las rutas de fallo de `dispatch_until`.
  Mantiene `size_of::<PropIcSlot>() <= 48`.

## Decisión

Adoptar la Opción B, validada con pruebas estrictas de invalidación global
(getters/setters, `writable: false`, `delete`/`ReferenceError`/`typeof`, TDZ,
modo diccionario con `eval` y `Object.freeze(globalThis)`) y de coexistencia
ante colisiones en `Tier1State`.

## Evidencia

Medición emparejada `r1-base` vs `after-v` tras el ajuste de contornos fríos en
`tier1.rs` (paso 0 en línea, sondeo `1..PROBE_LEN` y bucles polimórficos en
`#[cold] #[inline(never)]`) y `lib.rs` (`global_slots` ajustado a `a_idx + 1`,
solo propiedades de datos propias existentes y `store_global_slow` fuera de
línea). Ensayos en modo `bytecode`, `15` pares (`50` en `startup`), semilla
`0x4e45475556300001`, `0` pares inválidos y `0` errores de salida:

- **Nano T0** (`20261229T165616Z_paired_vtune-nano-bc`): `arithmetic-loop`
  **0,302×** (`-69,8 %`), `string-build` **0,418×** (`-58,2 %`), `closures`
  **0,511×** (`-48,9 %`), `object-shapes` **0,576×** (`-42,4 %`), `array-ops`
  **0,734×** (`-26,6 %`), `fibonacci` **0,842×** (`-15,8 %`), `richards`
  **0,866×** (`-13,4 %`), todos `confirmed_simultaneous`; `deltablue` `0,952×`,
  `app-bundle` `0,978×` y `startup` `1,079×` inconclusos.
- **Core T1** (`20261229T165910Z_paired_vtune-core-bc`): victorias confirmadas
  en `arithmetic-loop` **0,871×**, `string-build` **0,925×**, `object-shapes`
  **0,893×** y `richards` **0,946×**; inconclusos en `startup` `0,994×`,
  `array-ops` `1,006×`, `closures` `0,958×`, `app-bundle` `0,956×`; regresiones
  temporales en `fibonacci` `1,092×` y `deltablue` `1,044×`.
- **Full T1** (`20261229T170129Z_paired_vtune-full-bc`): sin victorias
  confirmadas; regresiones temporales en `fibonacci` `1,200×`, `array-ops`
  `1,069×`, `closures` `1,099×`, `richards` `1,148×` y `deltablue` `1,180×`.
- **Fallos de IC (`vm_work_profile`, Core T1)**:
  - `richards` (`instructions_executed = 119 305 822`): `get_misses` bajó de
    `~2,65 M → 643` (**-99,98 %**) y `set_misses` de `~1,22 M → 2 638`
    (**-99,78 %**).
  - `deltablue` (`instructions_executed = 172 239 908`): `get_misses` bajó de
    `2 104 118 → 1 592` (**-99,92 %**) y `set_misses` de `492 130 → 132 778`
    (**-73,0 %**). Los `132 778` fallos restantes corresponden a transiciones
    hacia slots de desbordamiento (`slot >= INLINE_SLOTS`) rechazadas por
    `inline_store` y se difieren a `AA`.
- **Tamaño de slot**: `size_of::<PropIcSlot>() <= 48` verificado por test
  unitario en `tier1::tests::slot_stays_compact`.
- **Diagnóstico de máquina (`objdump`) de las regresiones T1/Full**: la causa
  no es algorítmica sino presión de registros y tamaño en
  `Runner<false>::dispatch_until`: `r1-base/negu` ya reservaba `0x2a8` bytes
  (`680 B`) de pila con `1 110` accesos `(%rsp)`; en `after-v/negu` (`0x607b` =
  `24 699 B`) las llamadas a `drop_glue::<VmError>` subieron de `5 → 70` y en
  `after-v/negu-full` (`0x62da` = `25 306 B`) el propio `self` se derramó a
  `0x18(%rsp)` mientras LLVM dejó de inlinear `inline_store` y
  `push_call_from_regs_with_nt`. Esto se resuelve de inmediato en `ADR-0099`
  (paquete `S`), evaluando `V+S` de forma conjunta frente a `r1-base`.

## Consecuencias

- Elimina la búsqueda en forma/diccionario y el hashing T1 en accesos globales
  estables en todos los perfiles.
- Reduce la tasa de expulsiones por colisión en `richards` y `deltablue`
  respetando `ic_budget_bytes`.
- Mantiene `no_std + alloc`, cero dependencias externas y compatibilidad total
  de `.nbc`.
