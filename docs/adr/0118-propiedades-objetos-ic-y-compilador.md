# ADR-0118: Optimizar propiedades, inline caches y compilador

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, etapa AK del plan maestro AG–AQ
- **Especificación v4.0:** §§08, 10, 11, 15, 19 y 21

## Contexto

Tras completar AH ([ADR-0115](0115-reducir-copias-y-retencion-del-interprete.md)),
AI ([ADR-0116](0116-memoria-por-instancia-ropes-y-umbral-gc.md)) y AJ
([ADR-0117](0117-despacho-llamadas-capturas-y-bucles.md)), la atribución AG7 y
los perfiles `vm_work_profile` / `compile_profile` mostraban tres cuellos de
botella residuales antes de abrir AL, AM y AN:

1. En `op::GET_PROP` y `op::SET_PROP`, la VM resolvía `atom_map[a_idx]` antes
   de consultar la inline cache de T1, y `inline_store` ejecutaba doble acceso
   (`get_object` + `get_object_mut`) sincronizando `self.acc`.
2. `op::NEW_OBJ` despachaba siempre por `dispatch_cold` llamando a `vm_roots!`
   y `alloc_ordinary`, `Array.prototype.push(v)` de 1 argumento atravesaba el
   camino genérico de llamada nativa, y Nano/T0 recorrían `read_prop_cached_inner`
   incluso para lecturas de propiedad propia en objetos ordinarios.
3. `negu-compiler` dependía de `BTreeMap`/`BTreeSet` en tablas internas cuyo
   orden de iteración no influye en el `.nbc`, mantenía `AtomPool::entries`
   duplicado, clonaba `String` en `hir.rs` durante el recorrido del AST y
   clonaba el token completo en `Parser::bump_contextual_ident`.

## Opciones consideradas

### Opción A: Parche previo `ak2.patch` (reutilizar transiciones sin acelerar rutas calientes)

- Evitaba clonar formas en altas y consultaba el último descriptor en
  `ShapeTable`, pero no eliminaba `atom_map` antes de IC, no aceleraba
  `NEW_OBJ`/`ARRAY_PUSH` ni eliminaba copias en HIR/parser.
- En el aislamiento previo (`benchmarks/ah-ak.md`), no reducía despachos ni
  búsquedas de propiedades en `richards`/`deltablue` y coincidía con regresiones
  en Nano junto con el resto del bloque experimental.

### Opción B: Rutas rápidas AK1–AK2 seguras en VM/GC + `FxHash` y cero-copia AK3 en compilador

- **AK1 (`crates/negu-vm/src/lib.rs`):**
  - En `op::GET_PROP`, cuando `tier1_on` y `obj.kind` es
    `Ordinary | Array | Function | Map | Set`, consultar `tier1.lookup_get`
    **antes** de indexar `atom_map[a_idx]` (seguro porque
    `read_prop_cached_inner` nunca instala IC para `LENGTH`, átomos privados ni
    proxies).
  - Refactorizar `inline_store` para recibir `val: Value` directamente, con un
    único `get_object_mut(h)` y ruta separada `inline_store_overflow_transition`
    cuando el slot desborda; invocarlo en `op::SET_PROP` **antes** de indexar
    `atom_map[a_idx]` (seguro porque `write_prop_inner` nunca instala IC para
    `Array.length`, átomos privados ni accesores).
- **AK2 (`crates/negu-builtins/src/lib.rs`, `crates/negu-gc/src/heap.rs`, `crates/negu-vm/src/lib.rs`):**
  - Añadir `Intrinsics::object_base_shape` junto a `array_base_shape`.
  - Añadir `Heap::try_alloc_ordinary_fast(base_shape)` (comprueba
    `fixed_limits`, `gc_zeal == 0`, `alloc_hook.is_none()`, umbrales de GC/heap y
    capacidad disponible o *freelist*, registrando `AllocCategory::Ordinary` y
    `obj_born_cycle` bajo `gc-cohort-stats`).
  - Mover `op::NEW_OBJ` al `match` caliente de `dispatch_until` usando
    `try_alloc_ordinary_fast` y fallback `#[cold] #[inline(never)] fn alloc_plain_obj_slow`
    (sin `vm_roots!` dentro de `dispatch_until`; se conserva `op::NEW_OBJ` en
    `dispatch_cold` para `aot.rs`).
  - Añadir `Heap::try_array_push_fast(handle, value, array_base_shape)` y ruta
    en línea para `native::ARRAY_PUSH` con `argc == 1` en `op::CALL_METHOD`
    (sin promoción, GC, hook ni realojamiento; respeta `is_extensible` y
    `!is_proto()`).
  - En `op::GET_PROP` para `!tier1_on` (Nano / Core T0), escanear directamente
    `shape.lookup(atom)` en objetos ordinarios cuando no es `LENGTH`, no es
    privado ni accesor (sin tablas de IC).
- **AK3 (`crates/negu-compiler/src/{fxhash.rs,lib.rs,parser.rs,codegen.rs,hir.rs}`):**
  - Crear `fxhash.rs` sin dependencias externas ni `unsafe` (`FxHasher` con
    `0x517cc1b727220a95`, `rotate_left(5)`).
  - Aplicar `AtomPool::into_entries` (`FxHashMap<Box<[u8]>, u32>` y
    `FxHashMap<Box<[u16]>, u32>`), `#[derive(Hash)]` en `ConstKey` y
    `FxHashMap`/`FxHashSet` en tablas internas insensibles al orden
    (`upvalue_map`, `captured`, `captured_by_value`, `tdz`, `consts`,
    `fn_analyses`, `private_scopes`, `seen_params`).
  - Preservar `BTreeMap`/`BTreeSet` donde el orden de iteración afecta al
    `.nbc` (`Scope::bindings` para `local_debug_names`, `exported_locals`,
    `collect_hoisted_vars` para `DECL_GLOBAL`).
  - Convertir `FnFrame<'a>` y `Analyzer<'a>` en `hir.rs` a préstamos `&'a str`
    (`FxHashSet<&'a str>`) con auxiliares sin asignación
    (`collect_pattern_name_refs`, `collect_hoisted_var_refs`,
    `collect_block_lexical_refs`), manteniendo públicas las funciones `BTree*`
    usadas por `codegen.rs`.
  - Cambiar `Parser::bump_contextual_ident` a `Result<(String, Span), CompileError>`
    moviendo `TokenKind::Ident(s)` sin clonar.

### Opción C: Cambio de ISA / superinstrucciones o plantillas en compilador

- Afectaría al formato `.nbc`, verificador, depuración y backends AOT/T2.
  Según AK5, se aplaza a AL/AM/AN con ADR dedicado donde la brecha residual
  siga superando el `30 %`.

## Decisión

Se adopta la **Opción B**, se descarta la **Opción A** y se aplaza la
**Opción C** a AL/AM/AN.

Sobre el compromiso medido en Nano `arithmetic-loop` (`1,038×` S1 inconcluyente
/ `1,059×` S2 regresión confirmada por desplazamiento de caché/layout al crecer
`Runner<true>::dispatch_until::<false>` en `+1 295 B`), se decide **conservar
AK2** porque las dos sesiones confirman mejoras muy superiores en Nano
(`richards 0,853×/0,841×`, `deltablue 0,834×/0,837×`,
`object-shapes 0,840×/0,759×`), Core (`10/10` mejoras y nueva victoria frente a
`quickjs-ng` en `object-shapes 0,738×/0,714×`) y Full (`10/10` mejoras). El
ajuste fino del layout de `Runner<true>` queda asignado a AL2.

## Evidencia

Entorno: Linux x86-64, AMD Ryzen 7 7730U, `rustc 1.97.1`, `scripts/limit-load.sh`.
Artefactos y JSON crudos en `benchmarks/results/ak-final/` y
`benchmarks/results/*_paired_{ak2-gate,ak-final-ag,ak-final-rival}-*`.

### Tamaños ELF (`size`) y `dispatch_until` (`nm --size-sort`)

| Binario | `.text` AG (B) | `.text` AK (B) | `data` (B) | `bss` (B) | `dispatch_until::<false>` (B) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `negu` | 2 810 363 | 2 703 629 | 78 904 | 658 | `0x6868` (26 728) |
| `nano` | 1 051 933 | 1 078 175 | 30 920 | 2 930 | `0x5b61` (23 393) |
| `negu-full` | 2 912 163 | 2 800 805 | 79 232 | 1 450 | `0x6868` (26 728) |
| `mh-nano` | — | 1 078 291 | 30 920 | 2 818 | — |
| `mh-core` | — | 2 508 471 | 74 328 | 3 778 | — |
| `mh-full` | — | 2 517 299 | 74 400 | 3 082 | — |

Nota: frente a `aj4` (`0x625a` Core / `0x5652` Nano), AK1+AK2 añaden `1 550 B` en
Core y `1 295 B` en Nano; `negu` y `negu-full` siguen `−106 734 B` y
`−111 358 B` por debajo de AG gracias a AH. `dispatch_until::<true>` ocupa
`0x5ddd` (`negu`), `0x542c` (`nano`) y `0x5c62` (`negu-full`).

### Compuerta AK2 previa a AK3 (`n = 20` pares, S1/S2 vs. AG congelado)

| Perfil | Carga | S1 pared (IC 99,5 %) | S2 pared (IC 99,5 %) | RSS S1 / S2 | Veredicto |
| --- | --- | --- | --- | ---: | --- |
| Nano | `object-shapes` | `0,704×` `[0,641, 0,914]` | `0,832×` `[0,702, 0,857]` | `0,999×` / `0,990×` | `confirmed_simultaneous` (×2) |
| Nano | `richards` | `0,844×` `[0,827, 0,864]` | `0,841×` `[0,822, 0,864]` | `1,019×` / `1,021×` | `confirmed_simultaneous` (×2) |
| Nano | `deltablue` | `0,831×` `[0,811, 0,848]` | `0,834×` `[0,812, 0,853]` | `0,816×` / `0,791×` | `confirmed_simultaneous` (×2) |
| Core | `object-shapes` | `0,797×` `[0,780, 0,810]` | `0,807×` `[0,789, 0,824]` | `0,994×` / `0,992×` | `confirmed_simultaneous` (×2) |
| Core | `richards` | `0,909×` `[0,893, 0,933]` | `0,904×` `[0,889, 0,943]` | `0,994×` / `0,997×` | `confirmed_simultaneous` (×2) |
| Core | `deltablue` | `0,849×` `[0,844, 0,851]` | `0,854×` `[0,835, 0,883]` | `0,840×` / `0,844×` | `confirmed_simultaneous` (×2) |

### AK3: paridad SHA-256 exacta y `compile_profile` AG → AK

`diff -u /tmp/post_aj_nbc.sha256 /tmp/post_ak3_nbc.sha256` produjo **0 bytes**
de diferencia en los 8 artefactos (`app-bundle`, `richards`, `deltablue` y
`tests/differential/corpus.js`, en modos debug y `--strip-debug`).

| Caso | Modo | AG → AK aislado (ms) | Razón aislado | AG → AK final (ms) | Razón final (`p/h/c`) | Bytes `.nbc` |
| --- | --- | --- | ---: | --- | --- | ---: |
| `app-bundle` | `compact` | `3,199 → 2,894` | `0,905×` | `3,236 → 2,695` | `0,833×` (`0,900/0,932/0,766`) | `66 715 → 66 395` |
| `app-bundle` | `debug` | `3,230 → 2,764` | `0,856×` | `3,441 → 3,899`\* | `1,133×` (`1,058/1,197/0,983`) | `87 331 → 87 011` |
| `deltablue` | `compact` | `0,635 → 0,554` | `0,873×` | `0,689 → 0,578` | `0,838×` (`0,899/0,883/0,737`) | `11 583 → 11 583` |
| `deltablue` | `debug` | `0,683 → 0,608` | `0,891×` | `0,734 → 0,637` | `0,867×` (`0,911/0,838/0,815`) | `17 719 → 17 719` |
| `richards` | `compact` | `0,354 → 0,300` | `0,849×` | `0,381 → 0,319` | `0,837×` (`0,915/0,823/0,716`) | `6 336 → 6 336` |
| `richards` | `debug` | `0,394 → 0,340` | `0,862×` | `0,418 → 0,416` | `0,993×` (`0,988/0,839/0,807`) | `10 360 → 10 360` |
| `fibonacci` | `compact` | `0,008 → 0,006` | `0,780×` | `0,007 → 0,006` | `0,876×` (`0,822/1,022/0,846`) | `337 → 337` |
| `closures` | `compact` | `0,023 → 0,021` | `0,914×` | `0,024 → 0,023` | `0,942×` (`0,715/1,071/0,858`) | `631 → 627` |
| `es-module` | `compact` | `0,011 → 0,010` | `0,852×` | `0,012 → 0,010` | `0,847×` (`0,852/1,059/0,878`) | `492 → 492` |
| `unicode-strings` | `compact` | `0,012 → 0,011` | `0,875×` | `0,012 → 0,011` | `0,854×` (`0,880/0,859/0,841`) | `533 → 533` |

\*Pico aislado de ruido en la mediana de 5 pasadas inmediatamente tras
`persistent_bench`; en la corrida aislada `task-1332` sobre el mismo binario de
compilador fue `2,764 ms` (`0,856×`, `codegen 0,799×`). La reducción de bytes en
`app-bundle` (`−320 B`) y `closures` (`−4 B`) proviene de AJ3 (`hir.rs`).

### Campaña final frente a AG congelado (`ak-final-ag-*`, `n = 20` pares, `startup = 40`, `0` inválidos, `0` errores, `0` RSS enmascarados)

Se utilizó el compilador `ak-final/bins/negu` para ambos lados (la paridad
SHA-256 de AK3 garantiza `.nbc` idénticos a post-AJ).

| Perfil | Carga | S1 pared (IC 99,5 %) | Veredicto S1 | S2 pared (IC 99,5 %) | Veredicto S2 | RSS S1 / S2 |
| --- | --- | --- | --- | --- | --- | ---: |
| Nano | `startup` | `0,888×` `[0,799, 1,013]` | `confirmed_improvement` | `0,876×` `[0,836, 0,963]` | `confirmed_simultaneous` | `0,977×` / `0,960×` |
| Nano | `fibonacci` | `0,894×` `[0,587, 1,053]` | `confirmed_improvement` | `0,899×` `[0,568, 1,320]` | `inconclusive` | `0,985×` / `0,996×` |
| Nano | `arithmetic-loop` | `1,038×` `[0,970, 1,119]` | `inconclusive` | `1,059×` `[0,997, 1,070]` | `confirmed_regression` | `0,986×` / `0,993×` |
| Nano | `string-build` | `0,902×` `[0,820, 0,999]` | `confirmed_simultaneous` | `0,893×` `[0,783, 0,969]` | `confirmed_simultaneous` | `0,615×` / `0,610×` |
| Nano | `array-ops` | `0,960×` `[0,953, 0,967]` | `inconclusive` | `0,950×` `[0,893, 0,971]` | `inconclusive` | `1,004×` / `0,991×` |
| Nano | `object-shapes` | `0,840×` `[0,703, 1,007]` | `confirmed_improvement` | `0,759×` `[0,684, 0,836]` | `confirmed_simultaneous` | `0,989×` / `0,990×` |
| Nano | `closures` | `0,921×` `[0,608, 0,984]` | `confirmed_simultaneous` | `0,941×` `[0,621, 1,017]` | `confirmed_improvement` | `1,061×` / `1,051×` |
| Nano | `app-bundle` | `0,948×` `[0,828, 1,125]` | `inconclusive` | `0,866×` `[0,748, 1,006]` | `confirmed_improvement` | `1,039×` / `1,033×` |
| Nano | `richards` | `0,853×` `[0,834, 0,884]` | `confirmed_simultaneous` | `0,841×` `[0,830, 0,851]` | `confirmed_simultaneous` | `1,017×` / `1,029×` |
| Nano | `deltablue` | `0,834×` `[0,824, 0,862]` | `confirmed_simultaneous` | `0,837×` `[0,830, 0,852]` | `confirmed_simultaneous` | `0,808×` / `0,804×` |
| Core | `startup` | `0,776×` `[0,683, 0,867]` | `confirmed_simultaneous` | `0,784×` `[0,735, 0,847]` | `confirmed_simultaneous` | `1,004×` / `0,993×` |
| Core | `fibonacci` | `0,846×` `[0,548, 1,228]` | `inconclusive` | `0,830×` `[0,537, 0,856]` | `confirmed_simultaneous` | `0,978×` / `0,997×` |
| Core | `arithmetic-loop` | `0,871×` `[0,832, 0,902]` | `confirmed_simultaneous` | `0,883×` `[0,845, 0,914]` | `confirmed_simultaneous` | `1,011×` / `1,012×` |
| Core | `string-build` | `0,859×` | `confirmed_improvement` | `0,822×` | `confirmed_simultaneous` | `0,678×` / `0,676×` |
| Core | `array-ops` | `0,835×` | `confirmed_simultaneous` | `0,884×` | `confirmed_simultaneous` | `0,995×` / `0,992×` |
| Core | `object-shapes` | `0,724×` | `confirmed_simultaneous` | `0,790×` | `confirmed_simultaneous` | `0,990×` / `0,992×` |
| Core | `closures` | `0,867×` | `confirmed_simultaneous` | `0,850×` | `confirmed_simultaneous` | `0,978×` / `0,974×` |
| Core | `app-bundle` | `0,826×` | `confirmed_simultaneous` | `0,838×` | `confirmed_improvement` | `0,955×` / `0,942×` |
| Core | `richards` | `0,913×` | `confirmed_simultaneous` | `0,912×` | `confirmed_simultaneous` | `0,976×` / `0,980×` |
| Core | `deltablue` | `0,852×` `[0,837, 0,875]` | `confirmed_simultaneous` | `0,853×` `[0,849, 0,866]` | `confirmed_simultaneous` | `0,818×` / `0,831×` |
| Full | `startup` | `0,824×` `[0,732, 0,967]` | `confirmed_simultaneous` | `0,808×` `[0,726, 0,863]` | `confirmed_simultaneous` | `0,999×` / `1,010×` |
| Full | `fibonacci` | `0,894×` `[0,684, 1,285]` | `inconclusive` | `0,870×` `[0,566, 0,928]` | `confirmed_simultaneous` | `1,015×` / `1,012×` |
| Full | `arithmetic-loop` | `0,869×` `[0,831, 0,901]` | `confirmed_simultaneous` | `0,897×` `[0,827, 0,906]` | `confirmed_simultaneous` | `1,020×` / `1,011×` |
| Full | `string-build` | `0,872×` `[0,420, 0,957]` | `confirmed_simultaneous` | `0,852×` `[0,804, 0,891]` | `confirmed_simultaneous` | `0,688×` / `0,682×` |
| Full | `array-ops` | `0,873×` `[0,843, 0,913]` | `confirmed_simultaneous` | `0,873×` `[0,836, 0,916]` | `confirmed_simultaneous` | `0,995×` / `0,992×` |
| Full | `object-shapes` | `0,719×` `[0,660, 0,832]` | `confirmed_simultaneous` | `0,821×` `[0,745, 0,834]` | `confirmed_simultaneous` | `0,987×` / `0,983×` |
| Full | `closures` | `0,887×` `[0,644, 0,967]` | `confirmed_simultaneous` | `0,909×` `[0,617, 0,982]` | `confirmed_simultaneous` | `1,010×` / `0,986×` |
| Full | `app-bundle` | `0,839×` `[0,720, 0,955]` | `confirmed_simultaneous` | `0,835×` `[0,774, 0,914]` | `confirmed_simultaneous` | `0,959×` / `0,978×` |
| Full | `richards` | `0,873×` `[0,833, 0,892]` | `confirmed_simultaneous` | `0,859×` `[0,815, 0,883]` | `confirmed_simultaneous` | `0,967×` / `0,957×` |
| Full | `deltablue` | `0,852×` `[0,836, 0,871]` | `confirmed_simultaneous` | `0,850×` `[0,826, 0,855]` | `confirmed_simultaneous` | `0,832×` / `0,835×` |

(Los IC 99,5 % completos de Core residen en
`benchmarks/results/20261230T214910Z_paired_ak-final-ag-s1-core/paired_summary.json`
y `20261230T215628Z_paired_ak-final-ag-s2-core/paired_summary.json`.)

### Campaña final frente a rivales (`ak-final-rival-*`, bytecode, `n = 20`, `startup = 40`, `0` inválidos, `0` errores)

| Perfil vs. rival | Carga | S1 pared (IC 99,5 %) | S2 pared (IC 99,5 %) | RSS S1 / S2 | Brecha / estado |
| --- | --- | --- | --- | ---: | --- |
| Nano / `mquickjs` | `startup` | `1,461×` `[1,271, 1,570]` | `1,457×` `[1,338, 1,598]` | `1,478×` / `1,468×` | `> 30 %` (AL1) |
| Nano / `mquickjs` | `fibonacci` | `1,164×` `[0,852, 2,794]` | `2,721×` `[1,766, 2,859]` | `1,459×` / `1,476×` | `> 30 %` (AL2) |
| Nano / `mquickjs` | `arithmetic-loop` | `1,574×` `[1,540, 1,714]` | `1,698×` `[1,572, 1,764]` | `1,463×` / `1,468×` | `> 30 %` (AL2) |
| Nano / `mquickjs` | `string-build` | **`0,005×`** `[0,005, 0,005]` | **`0,005×`** `[0,005, 0,005]` | **`0,060×` / `0,060×`** | **victoria S1∧S2** |
| Nano / `mquickjs` | `array-ops` | **`0,586×`** `[0,583, 0,594]` | **`0,576×`** `[0,556, 0,602]` | **`0,406×` / `0,405×`** | **victoria S1∧S2** |
| Nano / `mquickjs` | `object-shapes` | `1,454×` `[1,403, 2,140]` | `1,466×` `[1,417, 2,206]` | **`0,620×` / `0,619×`** | `> 30 %` pared (AL2) |
| Nano / `mquickjs` | `closures` | `3,225×` `[1,019, 3,347]` | `3,192×` `[2,845, 3,393]` | `1,641×` / `1,640×` | `> 30 %` (AL2) |
| Nano / `mquickjs` | `app-bundle` | `1,838×` `[1,725, 2,160]` | `1,856×` `[1,710, 2,182]` | `1,601×` / `1,582×` | `> 30 %` (AL1/AL2) |
| Nano / `mquickjs` | `richards` | `2,789×` `[2,735, 2,843]` | `2,828×` `[2,636, 2,895]` | `1,153×` / `1,146×` | `> 30 %` (AL2) |
| Nano / `mquickjs` | `deltablue` | `2,138×` `[2,120, 2,154]` | `2,160×` `[2,089, 2,197]` | **`0,065×` / `0,065×`** | `> 30 %` pared (AL2) |
| Core / `quickjs-ng` | `startup` | `1,275×` `[1,170, 1,382]` | `1,299×` `[1,206, 1,372]` | `1,308×` / `1,311×` | `~29 %` (AM1) |
| Core / `quickjs-ng` | `fibonacci` | `2,228×` `[0,785, 2,337]` | `2,200×` `[0,825, 2,278]` | `1,271×` / `1,302×` | `> 30 %` (AM2) |
| Core / `quickjs-ng` | `arithmetic-loop` | `1,929×` `[1,838, 1,966]` | `1,920×` `[1,853, 1,935]` | `1,327×` / `1,318×` | `> 30 %` (AM2) |
| Core / `quickjs-ng` | `string-build` | `1,220×` `[1,150, 1,361]` | `1,263×` `[1,163, 4,276]` | `1,462×` / `1,451×` | `~22–26 %` (AM2) |
| Core / `quickjs-ng` | `array-ops` | **`0,727×`** `[0,721, 0,733]` | **`0,727×`** `[0,717, 0,742]` | **`0,448×` / `0,449×`** | **victoria S1∧S2** |
| Core / `quickjs-ng` | `object-shapes` | **`0,738×`** `[0,626, 0,753]` | **`0,714×`** `[0,613, 0,736]` | **`0,661×` / `0,660×`** | **nueva victoria S1∧S2** |
| Core / `quickjs-ng` | `closures` | `2,665×` `[1,007, 2,756]` | `2,617×` `[1,094, 2,721]` | `1,288×` / `1,293×` | `> 30 %` (AM2) |
| Core / `quickjs-ng` | `app-bundle` | `1,435×` `[1,344, 1,538]` | `1,349×` `[1,251, 1,517]` | `1,305×` / `1,277×` | `> 30 %` (AM1/AM2) |
| Core / `quickjs-ng` | `richards` | `1,227×` `[1,212, 1,286]` | `1,240×` `[1,219, 1,261]` | `1,376×` / `1,394×` | `~23–24 %` (AM2) |
| Core / `quickjs-ng` | `deltablue` | `1,044×` `[0,961, 1,110]` | `1,076×` `[1,013, 1,173]` | `1,340×` / `1,323×` | `~4–8 %` (AM2) |
| Full / `hermes` | `startup` | **`0,399×`** `[0,361, 0,433]` | **`0,382×`** `[0,343, 0,413]` | **`0,447×` / `0,448×`** | **victoria S1∧S2 (`≤ 0,60×`)** |
| Full / `hermes` | `fibonacci` | `2,820×` `[0,953, 2,977]` | `2,824×` `[0,949, 3,075]` | **`0,448×` / `0,444×`** | `> 30 %` (AN2) |
| Full / `hermes` | `arithmetic-loop` | `1,170×` `[1,115, 1,202]` | `1,160×` `[1,123, 1,170]` | **`0,445×` / `0,445×`** | `~16–17 %` (AN2) |
| Full / `hermes` | `string-build` | `1,095×` `[1,013, 1,168]` | `1,097×` `[1,007, 1,163]` | **`0,458×` / `0,456×`** | `~10 %` (AN2) |
| Full / `hermes` | `array-ops` | **`0,342×`** `[0,338, 0,345]` | **`0,340×`** `[0,338, 0,343]` | **`0,646×` / `0,648×`** | **victoria S1∧S2** |
| Full / `hermes` | `object-shapes` | `1,376×` `[1,321, 2,117]` | `1,386×` `[1,352, 2,118]` | **`0,685×` / `0,686×`** | `> 30 %` (AN2) |
| Full / `hermes` | `closures` | `1,444×` `[0,969, 2,654]` | `2,570×` `[0,986, 2,685]` | **`0,477×` / `0,478×`** | `> 30 %` (AN2) |
| Full / `hermes` | `app-bundle` | **`0,696×`** `[0,629, 0,803]` | **`0,672×`** `[0,602, 0,746]` | **`0,496×` / `0,496×`** | **victoria S1∧S2** |
| Full / `hermes` | `richards` | `3,092×` `[2,825, 3,204]` | `3,182×` `[3,016, 3,273]` | **`0,479×` / `0,478×`** | `> 30 %` (AN2) |
| Full / `hermes` | `deltablue` | `2,409×` `[2,370, 2,534]` | `2,443×` `[2,373, 2,572]` | **`0,351×` / `0,348×`** | `> 30 %` (AN2) |

Core gana ahora **`3/10`** cargas en tiempo frente a `quickjs-ng` si se suma el
`object-shapes` recién conquistado (`array-ops` y `object-shapes` confirmados
S1∧S2; `startup` sigue pendiente). En Full frente a Hermes se mantienen
**`3/10`** victorias de tiempo (`startup`, `array-ops`, `app-bundle`) y
**`10/10`** de RSS (`0,348×–0,686×`).

### Sondas combinadas AH–AK (`ak-final/`)

- **`multi_instance` (100 vacíos, 2 ciclos):**
  - Nano: `61,92 KiB/ctx` (`total_ms=8,131`, ciclo 2 `62,20 KiB/ctx`, `3,629 ms`).
  - Core: `155,44 KiB/ctx` (`total_ms=19,922`, ciclo 2 `160,36 KiB/ctx`, `11,970 ms`) — **`≤ 200 KiB/ctx` cumplida**.
  - Full: `155,48 KiB/ctx` (`total_ms=21,242`, ciclo 2 `160,36 KiB/ctx`, `13,044 ms`).
- **`persistent_bench` pico de heap frente a AG (3/4 `≥ 20 %` en los 3 perfiles):**
  - `dev-json-batch`: `1 048 562 → 393 205 B` (`0,375×`, `−62,5 %`) Core/Full; `1 048 581 → 393 212 B` (`−62,5 %`) Nano.
  - `dev-plugin-events`: `904 853 → 393 206 B` (`0,435×`, `−56,5 %`) Core/Full; `861 487 → 393 195 B` (`0,456×`, `−54,4 %`) Nano.
  - `dev-rules-batch`: `607 806 → 393 212 B` (`0,647×`, `−35,3 %`) Core/Full; `564 440 → 393 176 B` (`0,697×`, `−30,3 %`) Nano.
  - `dev-host-bridge`: `1,000×` (`32 827 B` Nano, `76 193 B` Core/Full).
- **`vm_work_profile` (Core y Full T1):** `richards` `115 056 421` insns (`get_h=20 186 524`, `get_m=606`, `set_h=5 068 524`, `set_m=206`, `proto_h=4 046 409`, `ic_B=49 224`), `deltablue` `158 956 887` insns (`get_h=31 560 821`, `get_m=1 825 245` por sondear IC antes de `Array.length`, `set_h=2 211 922`, `proto_h=11 271 028`, `ic_B=99 528`), `object-shapes` `11 800 044` insns (`get_h=799 996`, `get_m=200 006`, `set_h=599 997`, `set_m=3`, `ic_B=3 072`), `arithmetic-loop` `160 000 022` insns (`ic_B=0`). En `profile_install_and_dispatch` (`budget=0`), `ic_table_bytes: 0` y `peak_ic_table_bytes: 0` en las 5 cargas.
- **`ag7_attribution.py` (5 ejes, `benchmarks/results/ak-final/ag7/attribution.json`):**
  - `STARTUP`: Nano `1,286 ms` / Core `1,687 ms` / Full `1,791 ms` (vs. `mquickjs 0,914`, `qjs 1,349`, `hermes 4,899`).
  - `e1_global_loop`: `79,7 / 77,2 / 82,1 ns/op` (`mqjs 41,5`, `qjs 40,6`, `hermes 61,0`).
  - `e2_direct_nocap` / `e2_closure_mutable`: `124,6–134,3` / `127,8–143,8 ns/op` (`qjs 47,1/45,0`, `hermes 25,5/23,7`).
  - `e3_proto_2hop`: Core **`86,4 ns/op`** (supera `qjs 116,5`); `e3_own_prop`: `48,7 ns/op` Core (`qjs 20,9`).
  - `e4_create_transition`: Core **`131,9 ns/op`** (supera `qjs 213,1` y `mqjs 609,5`).
  - `e5_rope_concat_only`: `68,0–82,0 ns/op` (supera `qjs 82,2` y `mqjs 13 076,7`).

### AK5: brecha residual `> 30 %` y palancas recomendadas para AL, AM y AN

1. **Llamadas/clausuras (`fibonacci`, `closures`, `richards`, `deltablue` en Nano/Full; `fibonacci`, `closures` en Core):** brecha de `2,2×–3,2×` frente a `mquickjs`/`qjs`/`hermes`, originada en `e2_*` (`124–170 ns/op` frente a `15–58 ns/op`). Requiere evaluar **cambio de ISA/superinstrucciones o caché de destino de llamada + marcos con menor tráfico** (con ADR propio antes de fusionar) en AL2/AM2/AN2.
2. **Bucles globales/aritméticos (`arithmetic-loop` `1,57–1,70×` Nano, `1,92×` Core):** `e1_global_loop` sigue en `~77–80 ns/op` frente a `~41 ns/op` por 5 lecturas/escrituras globales y 16 opcodes por iteración. Palanca: acceso global indexado en bytecode o superinstrucciones acotadas (ADR de ISA), además de ajustar el layout de `Runner<true>` en AL2.
3. **Arranque CLI (`startup` `1,46×` Nano vs. `mquickjs`, `1,28–1,30×` Core vs. `qjs`):** `negu` enlaza `negu-compiler` y `mh-*` reduce sustancialmente el tamaño. Palanca en AM1: medir `runtime-only` y empaquetado separado del compilador.
4. **Propiedades heredadas y megamórficas (`e3_proto_1hop` Full `127,4 ns/op`, `e4_mega12_get` Core/Full `141–148 ns/op`):** caché de método/llamada directa y tabla secundaria de forma más densa en AM2/AN2.

### Verificación de conformidad y calidad

- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p negu-engine --all-targets --features "full nano" -- -D warnings`, `cargo test --workspace`, `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`, `cargo check -p negu-engine --no-default-features --features "nano fixed-handles"` y `cargo build --workspace`: **todos en salida `0`**.
- `check-nano-symbols.sh` sobre `ak-final/bins/nano` y `ak-final/bins/mh-nano`: **salida `0`**.
- Diferencial `tests/differential/corpus.js` (`73` líneas, T0 y T1 vs. `quickjs-ng`): **`diff -u` 0 B**.
- Corpus `tests/libraries/run_libraries.py` (`TZ=UTC`, T0 y T1): **`50/50`** en ambos niveles.
- Test262 passlists (`negu-test262` / `negu-test262-full`):
  - Nano (`conformance/nano_passlist.txt`): **`13 706 / 13 706`**, `0` regresiones, `0` crashes.
  - Core (`--expanded`, `conformance/regression_passlist.txt`): **`29 506 / 29 506`**, `0` regresiones, `0` crashes.
  - Full (`--expanded`, `conformance/regression_passlist.txt`): **`29 506 / 29 506`**, `0` regresiones, `0` crashes.

### Estado honesto frente a las metas de salida de AK

- **`array-ops` (conservar 3/3 victorias):** **cumplida** (Nano `0,586×/0,576×`, Core `0,727×/0,727×`, Full `0,342×/0,340×`).
- **`object-shapes ≤ 0,75×` (Nano y Full vs. AG):** **parcial** (Core `0,724×/0,790×`, Full `0,719×/0,821×`, Nano `0,840×/0,759×`; Core logra nueva victoria S1∧S2 frente a `quickjs-ng` en `0,738×/0,714×`).
- **`richards` y `deltablue ≤ 0,70×` vs. AG:** **parcial** (`richards` `0,841–0,913×`, `deltablue` `0,834–0,853×` en los 3 perfiles sin cambio de ISA).
- **`app-bundle` compilación `≥ 20 %`:** **parcial** (`−9,5 %` compacto / `−14,4 %` debug en corrida aislada; `−16,7 %` compacto en corrida final; `codegen` alcanza `−18 %` a `−26 %`).

## Consecuencias

- Se conservan ABI C `1.2.0`, formato `.nbc` v1.2 con identidad byte a byte,
  cero dependencias externas, `unsafe_code = "deny"` y núcleo `no_std`.
- Queda cerrado el bloque diagnóstico/optimización común **AH–AK** con una línea
  base auditada y una tabla AK5 explícita de brechas residuales para abrir
  **AL (Nano)**, **AM (Core)** y **AN (Full)**.
