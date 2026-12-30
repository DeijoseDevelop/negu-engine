# ADR-0115: Optimizar arranque, bootstrap por lotes e instalación de módulos

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, etapa AH del plan maestro AG–AQ
- **Especificación v4.0:** §§15, 19, 21 y 23

## Contexto

La [línea base AG](../../benchmarks/ag-linea-base.md) explica entre
`96,75 %` y `100,45 %` del tiempo de pared del arranque frío (`--noop` +
`--single-shot`, `n = 100` pares) y muestra que la creación del contexto
(`context_create_ns`: `242,90 µs` Nano, `685,16 µs` Core, `733,59 µs` Full)
domina el coste posterior al arranque del proceso (`empty_host` = `944,5 µs`).
En el perfil de instalación (`install_module`), el instalador copiaba átomos
Latin-1 ya conocidos, dimensionaba `bigint_consts` al tamaño completo del
pool de constantes, y los CLI/hosts copiaban el buffer `.nbc` al verificarlo.
Durante el bootstrap de `negu-builtins`, la deduplicación lineal de nombres,
la clonación de `Shape` al añadir propiedades y los `27` índices
`Box<DictState>` temporales sobre prototipos/namespaces inflaban tanto
latencia como memoria por contexto (`multi_instance` `n = 100` vacíos:
`112,56` Nano / `262,60` Core / `262,64` Full KiB/ctx).

## Opciones consideradas

### Opción A: Materialización diferida de intrínsecos

- Aplazar la creación de `Map`, `Set`, `WeakMap`, `WeakSet`, `Promise`, etc.
  hasta el primer acceso global.
- Compromiso: complica descriptores (`Object.getOwnPropertyDescriptor`,
  `Object.getOwnPropertyNames`), `delete`/`freeze` y reentrancia antes de
  medir si el bootstrap por lotes ya cubre la meta.

### Opción B: Bootstrap por lotes, formas privadas sin índice prematuro, instalación zero-copy y LTO thin

- Pre-reservar tablas en `AtomTable::with_builtins_capacity`,
  `ShapeTable::reserve_exact_bootstrap` y `Heap::reserve_bootstrap`.
- Usar `BootstrapCache` abierto temporal (descartado al finalizar el
  bootstrap), una única `native_fn_shape` compartida y `well_known::*` en
  `negu-builtins`, además de privatizar `Object`/`Array`/`String`/`Number` y
  posponer `rebuild_dict_index()` en formas diccionario mientras
  `properties.len() < DICT_THRESHOLD`.
- Evitar `Shape::clone` al añadir propiedades nuevas en `Heap::define_property`,
  añadir `Heap::mark_is_proto` y `Heap::alloc_native_fn_fast`.
- Reutilizar átomos vía `AtomTable::intern_latin1_slice`, recortar
  `bigint_consts` al último índice `Constant::BigInt`, cargar `.nbc` vía
  `load_nbc_arc(Arc::from(bytes))` y abrir `/dev/urandom` de forma perezosa
  en `negu-cli`.
- Activar `lto = "thin"` y `codegen-units = 1` en `[profile.release]` (sin
  `panic = "abort"` por `catch_unwind` en `negu-ffi`, y sin `strip = true`
  por `check-nano-symbols.sh`).
- Conservar la instalación de `Map`, `Set`, `WeakMap` y `WeakSet` globales
  como propiedades no enumerables (`PropertyAttrs::NON_ENUM`).

### Opción C: Conservar el arranque anterior

- Evita tocar el bootstrap y `[profile.release]`, pero mantiene
  `context_create_ns` y `multi_instance` muy por encima de la competencia.

## Decisión

Se adopta la **Opción B**. Se descarta expresamente la **Opción A**
(materialización diferida de intrínsecos) porque `context_create_ns` ya cae
entre `47,0 %` y `60,0 %` sin introducir riesgos semánticos sobre
descriptores, congelación o reentrancia.

Los cambios quedan distribuidos en `Cargo.toml`,
`crates/negu-runtime/src/{atom.rs,shape.rs}`, `crates/negu-gc/src/heap.rs`,
`crates/negu-builtins/src/{lib.rs,layer2.rs,intl.rs}`,
`crates/negu-vm/src/context.rs`, `crates/negu-cli/src/main.rs` y
`crates/negu-engine/examples/minimal_host.rs`, con pruebas de aislamiento en
`crates/negu-engine/tests/ah_ak.rs` y
`crates/negu-engine/tests/audit_au2.rs`.

## Evidencia

Mediciones en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`,
`scripts/limit-load.sh`) frente a los binarios congelados de AG en
`benchmarks/results/ag-baseline/bins/`. Resumen estructurado en
`benchmarks/results/ah-verify/summary.json` y series crudas en
`benchmarks/results/20261230T1927*_paired_ah-s?-*` y
`20261230T1928*_paired_ah-s?-*`.

### Tamaños ELF (`size`)

| Binario | `.text` AG (B) | `.text` AH (B) | Δ `.text` | `.data` AH (B) | `.bss` AH (B) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `nano` | 1 051 933 | 1 028 055 | −2,27 % | 25 832 | 786 |
| `negu` (Core) | 2 810 363 | 2 641 805 | −6,00 % | 68 016 | 3 738 |
| `negu-full` | 2 912 163 | 2 735 573 | −6,06 % | 68 320 | 3 882 |

`minimal_host` (`size`): `mh-nano` `.text` `1 028 171 B`, `mh-core`
`1 688 720 B`, `mh-full` `1 691 852 B`. `check-nano-symbols.sh` sale con `0`
tanto en `nano` como en `mh-nano`.

### Fases de arranque y memoria por instancia

- `phase_bench --single-shot` (`context_create_ns`, mediana de 30 corridas):
  - Nano: `242,90 → 128,65 µs` (`−47,0 %`), `main_us` `302,93 → 186,90 µs`.
  - Core: `685,16 → 277,89 µs` (`−59,4 %`), `main_us` `771,50 → 383,99 µs`.
  - Full: `733,59 → 293,23 µs` (`−60,0 %`), `main_us` `834,56 → 404,25 µs`.
- `multi_instance` `n = 100` vacíos (`Private_Dirty`/ctx):
  - Nano: `112,56 → 61,92 KiB/ctx` (`−45,0 %`, ciclo 2: `62,20 KiB/ctx`, `45,192 → 6,789 ms`, `6,66×` más rápido).
  - Core: `262,60 → 155,48 KiB/ctx` (`−40,8 %`, ciclo 2: `160,40 KiB/ctx`, `87,682 → 21,903 ms`, `4,00×` más rápido; mejora la referencia de `quickjs-ng` de `165,68 KiB/ctx` y cumple la meta `≤ 200 KiB/ctx` de AI).
  - Full: `262,64 → 155,44 KiB/ctx` (`−40,8 %`, ciclo 2: `160,32 KiB/ctx`, `59,441 → 45,549 ms`).
- `minimal_host` (`rss-run`, 15 corridas):
  - `mh-nano`: `1 213,9 → 1 136,3 µs` (`−6,4 %`), RSS `2 956 → 2 852 KiB` (`−104 KiB`).
  - `mh-core`: `1 753,5 → 1 277,9 µs` (`−27,1 %`), RSS `3 720 → 3 292 KiB` (`−428 KiB`, `−11,5 %`).
  - `mh-full`: `1 794,5 → 1 304,8 µs` (`−27,3 %`), RSS `3 596 → 3 328 KiB` (`−268 KiB`, `−7,5 %`).

### Corridas emparejadas S1/S2 (`negu-lab paired`)

`n = 100` pares para `startup`, `n = 30` pares para `app-bundle`, `0`
inválidos y `0` errores de salida en las 8 corridas:

| Comparación | Carga | Sesión | Pared AG → AH (ns) | Ratio pared (IC 99,5 % Bonf.) | RSS AG → AH (KiB) | Ratio RSS (IC 99,5 % Bonf.) | Veredicto RSS |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Nano / AG | `startup` | S1 | 1 185 070 → 1 051 766 | `0,888×` `[0,828, 0,954]` | 2 948 → 2 860 | `0,970×` `[0,942, 0,976]` | `inconclusive` |
| Nano / AG | `startup` | S2 | 1 190 576 → 1 060 598 | `0,891×` `[0,823, 0,945]` | 2 962 → 2 844 | `0,960×` `[0,937, 0,971]` | `inconclusive` |
| Nano / AG | `app-bundle` | S1 | 2 543 750 → 2 364 745 | `0,930×` `[0,808, 1,016]` | 3 448 → 3 464 | `1,005×` `[0,981, 1,029]` | `inconclusive` |
| Nano / AG | `app-bundle` | S2 | 2 693 698 → 2 365 780 | `0,878×` `[0,744, 1,005]` | 3 446 → 3 442 | `0,999×` `[0,977, 1,027]` | `inconclusive` |
| Core / AG | `startup` | S1 | 2 391 096 → 1 787 341 | `0,747×` `[0,660, 0,855]` | 4 210 → 4 386 | `1,042×` `[1,030, 1,050]` | `confirmed_regression` |
| Core / AG | `startup` | S2 | 1 927 671 → 1 406 736 | `0,730×` `[0,681, 0,804]` | 4 226 → 4 366 | `1,033×` `[1,019, 1,044]` | `confirmed_regression` |
| Core / AG | `app-bundle` | S1 | 3 517 827 → 3 126 916 | `0,889×` `[0,757, 1,118]` | 4 936 → 4 854 | `0,983×` `[0,968, 1,005]` | `inconclusive` |
| Core / AG | `app-bundle` | S2 | 3 659 054 → 2 927 076 | `0,800×` `[0,688, 0,915]` | 4 904 → 4 868 | `0,993×` `[0,986, 1,008]` | `inconclusive` |
| Full / AG | `startup` | S1 | 2 045 670 → 1 534 308 | `0,750×` `[0,697, 0,801]` | 4 260 → 4 386 | `1,030×` `[1,017, 1,052]` | `inconclusive` |
| Full / AG | `startup` | S2 | 1 836 396 → 1 435 916 | `0,782×` `[0,705, 0,860]` | 4 300 → 4 296 | `0,999×` `[0,990, 1,013]` | `inconclusive` |
| Full / AG | `app-bundle` | S1 | 3 447 762 → 2 929 318 | `0,850×` `[0,660, 1,038]` | 5 018 → 4 888 | `0,974×` `[0,945, 1,004]` | `inconclusive` |
| Full / AG | `app-bundle` | S2 | 3 423 785 → 2 759 137 | `0,806×` `[0,727, 0,934]` | 5 036 → 4 790 | `0,951×` `[0,933, 0,971]` | `inconclusive` |
| Full / Hermes | `startup` | S1 | 3 837 968 → 1 417 927 | `0,369×` `[0,346, 0,396]` | 9 544 → 4 372 | `0,458×` `[0,451, 0,466]` | `confirmed_simultaneous` |
| Full / Hermes | `startup` | S2 | 4 240 014 → 1 635 350 | `0,386×` `[0,331, 0,444]` | 9 488 → 4 292 | `0,452×` `[0,449, 0,456]` | `confirmed_simultaneous` |

Nota: `rules-short` no forma parte de `--suite base` (vive en
`--suite extended`), por lo que no se incluyó en las corridas `ah-s1/s2-*`; en
el tamiz previo de 5 corridas frente a AG marcó `0,797×` (Nano), `0,846×`
(Core) y `0,691×` (Full).

### Diagnóstico del `ru_maxrss` en `negu` CLI `startup`

La subida aparente de `+140..+176 KiB` (`1,033×–1,042×`) en `ru_maxrss` del
CLI `negu` (Core) con `startup` no procede de crecimiento de heap sino del
*read-ahead* de páginas respaldadas por fichero en `.text` tras `lto = "thin"`:
- Todas las secciones ELF principales se redujeron (`size -A`: `.text -105 KiB`,
  `.rodata -4,2 KiB`, `.rela.dyn -3,1 KiB`, `.data.rel.ro -0,9 KiB`, `.data` y
  `.bss` idénticos respecto al binario sin cambios de layout).
- `LD_DEBUG=statistics` redujo los ciclos del cargador dinámico
  `141 192 → 94 392` y las reubicaciones relativas `3 380 → 3 252`.
- `/usr/bin/time -v` (10 corridas) redujo los *minor page faults*
  `218,0 → 191,5` (`−12,2 %`).
- `phase_bench` `smaps_rollup` bajó `PSS 2 825 → 2 678 KiB` (`−147 KiB`) y
  `Private_Dirty 500 → 424 KiB` (`−76 KiB`), y `mh-core`/`mh-full`/`mh-nano`
  bajaron `−428` / `−268` / `−104 KiB` respectivamente.

### Primera respuesta persistente (`persistent_bench`, 15 corridas, ratio AH/AG)

| Carga | Nano | Core | Full |
| --- | ---: | ---: | ---: |
| `dev-rules-batch.js` | `1,011×` (`818,0 → 827,0 µs`) | `1,042×` (`793,3 → 826,6 µs`) | `1,001×` (`695,4 → 696,4 µs`) |
| `dev-json-batch.js` | `1,129×` (`1 092,0 → 1 232,8 µs`) | `0,909×` (`1 457,2 → 1 324,6 µs`) | `0,925×` (`1 369,8 → 1 266,9 µs`) |
| `dev-plugin-events.js` | `0,970×` (`415,2 → 402,8 µs`) | `0,958×` (`369,9 → 354,2 µs`) | `0,898×` (`385,0 → 345,5 µs`) |
| `dev-host-bridge.js` | `0,900×` (`342,9 → 308,7 µs`) | `0,972×` (`377,5 → 366,9 µs`) | `0,927×` (`371,7 → 344,6 µs`) |

### Nota abierta de empaquetado (AH1)

El suelo de `empty_host` en este host es `944,5 µs`; el CLI `negu` en Nano
queda en `1 051,8–1 060,6 µs`, a sólo `~107–116 µs` del piso del proceso. Las
mejoras adicionales sobre el arranque frío del CLI Nano/Core requerirán
trabajo de empaquetado o enlace estático en etapas posteriores, no en el
bootstrap del motor.

## Consecuencias

- Se reducen entre `47 %` y `60 %` el tiempo de creación de contexto, entre
  `40,8 %` y `45,0 %` la memoria `Private_Dirty` por instancia vacía y entre
  `25 %` y `27 %` el arranque frío del CLI en Core/Full (`61–63 %` frente a
  Static Hermes, cumpliendo `≤ 0,60×`).
- Se conservan ABI C `1.2.0`, formato `.nbc` v1.2, cero dependencias externas,
  `unsafe_code = "deny"` y el soporte `no_std` en el núcleo.
- `bootstrap_layer2` y `bootstrap_intl` pasan a `pub(crate)` al recibir el
  `BootstrapCache` interno.
- La subida de `ru_maxrss` en el CLI `negu` Core (`startup`) queda registrada
  como artefacto de *read-ahead* de fichero y se vigilará en AI–AK.
