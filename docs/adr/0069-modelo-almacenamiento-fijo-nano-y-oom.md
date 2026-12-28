# ADR-0069: Modelo de almacenamiento fijo por instancia y manejo de OOM en Nano

- **Estado:** aceptado (implementación parcial C1–C2; cierre completo pendiente de verificador acotado D2/D4 y arnés externo C4)
- **Fecha:** 2026-12-27
- **Fase del roadmap:** 5+ (preparación previa a Fase 7, etapas C1 y C2)
- **Especificación v4.0:** §§08, 09, 14, 15, 19, 20

## Contexto

Hasta `ADR-0068`, `Nano::with_fixed_handles` y `Nano::with_fixed_budget` (`crates/negu-gc/src/heap.rs`) únicamente pre-reservaban los vectores de handles (`objects`, `strings`, `shapes`) y los buffers auxiliares del GC. Todo almacenamiento indirecto (`AtomTable`, `Shape` internas, `JsString`, `ArrayStorage`, `overflow` de propiedades, `RootStack`, `modules`, `host_fns`, `InterruptHandle` con `Arc<AtomicBool>`, `Runner` y temporales de `verify` y builtins) continuaba usando el asignador global del proceso.

Las etapas **C1 y C2** del plan maestro exigen:
1. Un inventario completo de reservas, propietarios, vida útil y ruta de liberación.
2. Una ruta adicional que reciba almacenamiento por instancia (búfer propiedad del host), sin reemplazar el asignador global del proceso y manteniendo `unsafe_code = "deny"` en el núcleo.
3. Manejo determinista de falta de memoria (OOM) sin construir cadenas adicionales, diagnóstico hacia un destino del host e inyección de fallos por punto de reserva que pruebe atomicidad de instalación y ausencia de reejecución automática durante la ejecución.

## Opciones consideradas

### Opción A: Regiones tipadas de Rust con `Vec` pre-reservados (`try_reserve_exact`)

- Mantiene structs tipados pero exige pasar un tamaño fijo por cada región y aún deja `AtomTable`/`JsString`/`ArrayStorage`/`Shape` con reservas dinámicas si no se reescriben sobre índices enteros.
- Fragmentación interna por región y menor aprovechamiento cuando una carga necesita más strings que arrays o viceversa.

### Opción B: Búfer único `&'buf mut [u8]` propiedad del host, 100 % seguro (sin `unsafe` ni `alloc`), con slab compactable por deslizamiento

- Particiona el búfer en 5 regiones explícitas alineadas a 8 B.
- Los datos variables (cadenas Latin-1/UTF-16, arrays `UnboxedI32`/`Compact64`, listas de propiedades, upvalues, argumentos `bind`, `atom_map` y `string_consts`) comparten un único slab *bump*.
- Al agotarse el slab, ejecuta GC mark-and-sweep preciso seguido de compactación lineal segura (`slice::copy_within`), actualizando el offset `u32` en cada handle propietario y dejando fragmentación `0 B`.
- Los métodos y nombres esenciales de capa 1 viven en tablas estáticas ROM (`ROM_ATOMS`, tablas por `rom_id`), evitando materializar ~150 funciones nativas al arrancar; las funciones solo se materializan bajo demanda y los `fn.prototype` se crean perezosamente.
- Cero `unsafe`, cero dependencias externas y cero importaciones de `alloc` en los módulos de ejecución (`crates/negu-vm/src/fixed/{arena,builtins,vm,mod}.rs`).
- Compromiso: mayor latencia de despacho que T1 y ordenación de arrays in-place por inserción en Nano fijo; se preserva intacta la ruta dinámica (`Nano::new`, `VmContext`, `Heap`).

### Opción C: Búfer único con punteros crudos y `unsafe`

- Descartada porque viola `unsafe_code = "deny"` en el núcleo sin evidencia de necesidad.

## Decisión

Se adopta la **Opción B** como ruta adicional `FixedNano<'buf, 'img>` bajo el feature aditivo `fixed-handles` (`crates/negu-vm/Cargo.toml` añade `fixed-handles = ["nano"]`, propagado desde `negu-engine/fixed-handles`).

Se mantienen sin cambios `Nano::new`, `Nano::with_fixed_handles`, `Nano::with_fixed_budget`, `VmContext`, `Heap` y la ABI C. Mientras no se integren `verify_borrowed` (D2/D4) y el arnés externo `CountingAlloc` (C4), `FixedHeapStatus` en `compiled_capabilities()` permanece en `FixedHandleTablesOnly` y la entrega se declara **parcial**.

### Inventario completo de reservas y modelo de RAM (C1)

| Región / Componente | Propietario | Vida útil | Liberación | Alineación / notas |
|---|---|---|---|---|
| Pila de ejecución (`regs`, `frames`, `roots`, `iters`, `modules`, `host_fns`) | Región 1 del búfer | Instancia (`roots`/`frames`/`iters` por llamada) | Truncado / invalidación por generación al terminar o desinstalar | 8 B (`regs`/`frames`/`roots`/`iters`/`modules`), 4 B (`host_fns`) |
| GC garantizado (bitsets objetos/cadenas, worklist `max_objects * 4 B`) + búfer error `256 B` | Región 2 del búfer | Instancia | Reutilizado en cada ciclo; nunca consumido por datos de usuario | 1 B (bitsets/error), 4 B (worklist) |
| Scratch temporal de verificación `.nbc` | Región 3 del búfer | Llamada a verificación | Sobrescrito/liberado al aceptar o rechazar (D2/D4) | 8 B |
| Átomos dinámicos (entradas `12 B`, hash abierto `4 B`, pool de bytes) | Región 4 del búfer | Instancia (revertido en fallo de instalación) | `restore_atom_checkpoint` en instalación fallida; tabla estática `ROM_ATOMS` en flash/ROM | 4 B (tablas), 1 B (bytes) |
| Tablas de handles (`objects` `64 B/slot`, `strings` `16 B/slot`) | Región 5 del búfer | Instancia | Free-list embebida actualizada en barrido GC | 8 B |
| Slab compactable de payloads (cabecera `12 B` + payload alineado a 8 B) | Región 5 del búfer | Vida del propietario vivo | Compactado con `copy_within` (`0 B` fragmentación tras GC) | 8 B |
| Alineación inicial del búfer (`0..7 B`) | Búfer del host | Instancia | Contabilizada explícitamente en `alignment_waste_bytes` | Contabilizada en `FixedMemoryReport` |
| Imagen `.nbc` externa (`&'img [u8]`) | Host (ROM/flash/RAM inmutable) | Mientras el programa esté instalado | Propiedad del host; la sección `CODE` no se copia | Excluida del búfer mutable |
| Bandera de interrupción (`FixedInterruptFlag`) | Host (`Option<&'buf AtomicBool>`) | Instancia | Prestada del host; elimina `Arc<AtomicBool>` | Excluida del búfer mutable |
| Pila nativa de Rust | Hilo del host | Llamada | Acotada por `max_frames` y profundidad JSON `32` | Pila de CPU del host |
| Callbacks del host (`FixedHostHandler`) y su estado | Host | Llamada | El motor no reserva ni retiene closures del host | Sin `Rc`/`Box` en núcleo |

### Política ante OOM (C2)

- **`FixedError::OutOfMemory`** es `Copy` y jamás reserva ni construye cadenas.
- Las excepciones JS no capturadas escriben su mensaje acotado al búfer pre-reservado de `256 B` (con indicador `msg_truncated`) y pueden volcarse con `write_last_error(&mut dyn core::fmt::Write)` hacia un destino del host.
- **Durante `init` / `install_verified`:** la operación es **atómica**; se guardan `AtomCheckpoint` y se liberan los bloques provisionales del slab si cualquier paso falla, dejando intactos los programas previamente instalados y los contadores de raíces. El integrador puede continuar usando la instancia.
- **Durante `invoke`:** los efectos laterales previos al punto de fallo permanecen observables, se restablecen `frame_len`, `iter_len` y `root_len` al nivel de entrada, se devuelve `Err(FixedError::OutOfMemory)` y **no se reejecuta automáticamente** el script. El integrador puede invocar `collect_garbage()` e intentar operaciones acotadas posteriores, o reiniciar explícitamente la instancia si la semántica de negocio no tolera ejecución parcial.

## Evidencia

- Cero `unsafe` y cero importaciones de `alloc` en `crates/negu-vm/src/fixed/{arena,builtins,vm,mod}.rs`.
- Pruebas C2 en `crates/negu-engine/tests/fixed_nano_runtime.rs` (`cargo test --release -p negu-engine --features "fixed-handles,compiler" --test fixed_nano_runtime`: **3/3 aprobadas**):
  - Paridad byte-a-byte contra `Nano` dinámico sobre imágenes verificadas: `startup`, `arithmetic-loop`, `rules-short`, `host-calls` (en **32 KiB**), `fibonacci`, `service-steady`, `plugin-sandbox`, `json-roundtrip` (en **64 KiB**), `richards`, `deltablue` (en **256 KiB**) y `closures` (en **512 KiB** tras materialización perezosa de `fn.prototype`).
  - OOM sin construir cadena de error y volcado de excepción no capturada hacia `Write` del host.
  - Inyección de fallos por punto de reserva (`set_fail_after_allocs`): `init` falla limpiamente, `install_verified` fallida conserva intacto el primer programa y las raíces permanentes, e `invoke` fallida conserva efectos previos sin reejecución automática.
- Verificación `no_std` / `wasm32-unknown-unknown` con `--no-default-features --features fixed-handles` y aislamiento de símbolos de `nano` sin `fixed-handles`.

## Consecuencias

- **Más fácil:** razonar sobre RAM máxima por instancia desde 32 KiB, eliminar fragmentación del slab mediante compactación segura y auditar cada punto de reserva con `set_fail_after_allocs`.
- **Más difícil / límites:** el despacho de `FixedNano` es más simple y sin ICs/T1; el número de argumentos en llamadas directas fijas está acotado temporalmente (pila local segura). Queda pendiente conectar el verificador acotado `verify_borrowed` (D2/D4) y el arnés externo `CountingAlloc` a cero asignaciones globales (C4).
- **Impacto en perfiles:** únicamente afecta a la nueva ruta `FixedNano` habilitada por `fixed-handles`. Core, Full, Performance, Nano dinámico y la ABI C permanecen inalterados.
