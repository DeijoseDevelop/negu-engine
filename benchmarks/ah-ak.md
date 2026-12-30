# AH–AK · Informe consolidado del núcleo compartido

**Estado:** etapas **AH, AI, AJ y AK completadas** con sus decisiones
propuestas en [ADR-0115](../docs/adr/0115-reducir-copias-y-retencion-del-interprete.md)
(`f5b5178`), [ADR-0116](../docs/adr/0116-memoria-por-instancia-ropes-y-umbral-gc.md)
(`fc16eda`), [ADR-0117](../docs/adr/0117-despacho-llamadas-capturas-y-bucles.md)
(`463b89a`) y [ADR-0118](../docs/adr/0118-propiedades-objetos-ic-y-compilador.md).
Las puertas aspiracionales no alcanzadas sin cambios de ISA o empaquetado se
dejan registradas de forma explícita y pasan a **AL (Nano)**, **AM (Core)** y
**AN (Full)**.

## Resumen de cambios por etapa

- **AH (`ADR-0115`, `f5b5178`):** arranque, bootstrap por lotes e instalación
  de módulos (`context_create_ns −47,0 % / −59,4 % / −60,0 %`; CLI `startup`
  `0,888×` Nano, `0,730–0,747×` Core, `0,750–0,782×` Full; ELF `.text`
  `negu 2 810 363 → 2 641 805 B`, `negu-full 2 912 163 → 2 735 573 B`).
- **AI (`ADR-0116`, `fc16eda`):** `StringEntry::Tail` compacto (`TAIL_BYTES = 10`,
  `size_of <= 32`), aplanado iterativo de derecha a izquierda, `trim`/`slice`/
  `indexOf`/`repeat` directos preservando sustitutos aislados UTF-16, reúso de
  buffer en `JSON.parse` y umbral inicial de GC `384 KiB` (barrido
  `{1024, 512, 384, 256} KiB`).
- **AJ (`ADR-0117`, `463b89a`):** `Tier1State` protegido por `counters.is_some()`,
  `dispatch_until<const HOOKS: bool>`, `acc` en registro local, `slow_neg` fuera
  de línea (sin `vm_roots!` en el bucle caliente), fusiones cortas reversibles,
  cursor `reg_top` en `Runner` (`sequence.rs`, `stdlib1.rs`, `stdlib2.rs`,
  `async_mod.rs`, `debug.rs`, `deopt.rs`, `aot.rs`), `FnAnalysis::captured_by_value`
  seguro y `STORE_GLOBAL` en un único `get_object_mut`.
- **AK (`ADR-0118`):** `GET_PROP`/`SET_PROP` consultando IC antes de `atom_map`,
  `inline_store` de un solo `get_object_mut`, `Intrinsics::object_base_shape`,
  `Heap::try_alloc_ordinary_fast` + `op::NEW_OBJ` caliente sin `vm_roots!`,
  `Heap::try_array_push_fast` para `ARRAY_PUSH` de 1 argumento, escaneo directo
  de propiedad propia en `!tier1_on`, `fxhash.rs` sin dependencias ni `unsafe`,
  `AtomPool::into_entries`, préstamos `&'a str` en `hir.rs` y
  `bump_contextual_ident` sin copia (paridad SHA-256 exacta en 8 `.nbc`).

## Campaña final frente a AG congelado (`benchmarks/results/ak-final/`, `0` inválidos, `0` errores)

Entorno: Linux x86-64, Ryzen 7 7730U, `rustc 1.97.1`, `scripts/limit-load.sh`,
`n = 20` pares (`startup = 40`), semillas S1 `0x4e454755414b0101` y S2
`0x4e454755414b0201`, compilador `ak-final/bins/negu` (`.nbc` idénticos a post-AJ).

| Carga | Nano S1 / S2 (RSS S1/S2) | Core S1 / S2 (RSS S1/S2) | Full S1 / S2 (RSS S1/S2) |
| --- | --- | --- | --- |
| `startup` | `0,888× / 0,876×` (`0,977/0,960`) | `0,776× / 0,784×` (`1,004/0,993`) | `0,824× / 0,808×` (`0,999/1,010`) |
| `fibonacci` | `0,894× / 0,899×` (`0,985/0,996`) | `0,846× / 0,830×` (`0,978/0,997`) | `0,894× / 0,870×` (`1,015/1,012`) |
| `arithmetic-loop` | `1,038× / 1,059×`\* (`0,986/0,993`) | `0,871× / 0,883×` (`1,011/1,012`) | `0,869× / 0,897×` (`1,020/1,011`) |
| `string-build` | `0,902× / 0,893×` (**`0,615/0,610`**) | `0,859× / 0,822×` (**`0,678/0,676`**) | `0,872× / 0,852×` (**`0,688/0,682`**) |
| `array-ops` | `0,960× / 0,950×` (`1,004/0,991`) | `0,835× / 0,884×` (`0,995/0,992`) | `0,873× / 0,873×` (`0,995/0,992`) |
| `object-shapes` | `0,840× / 0,759×` (`0,989/0,990`) | `0,724× / 0,790×` (`0,990/0,992`) | `0,719× / 0,821×` (`0,987/0,983`) |
| `closures` | `0,921× / 0,941×` (`1,061/1,051`) | `0,867× / 0,850×` (`0,978/0,974`) | `0,887× / 0,909×` (`1,010/0,986`) |
| `app-bundle` | `0,948× / 0,866×` (`1,039/1,033`) | `0,826× / 0,838×` (`0,955/0,942`) | `0,839× / 0,835×` (`0,959/0,978`) |
| `richards` | `0,853× / 0,841×` (`1,017/1,029`) | `0,913× / 0,912×` (`0,976/0,980`) | `0,873× / 0,859×` (`0,967/0,957`) |
| `deltablue` | `0,834× / 0,837×` (**`0,808/0,804`**) | `0,852× / 0,853×` (**`0,818/0,831`**) | `0,852× / 0,850×` (**`0,832/0,835`**) |

\*Compromiso en Nano (`Runner<true>::dispatch_until::<false>` `+1 295 B` por
AK2; S1 inconcluyente). Se conserva AK2 por las ganancias confirmadas S1∧S2 en
`richards`, `deltablue`, `object-shapes` y en Core/Full (`10/10` mejoras).

## Campaña final frente a rivales (bytecode, S1/S2)

| Carga | Nano / `mquickjs` (S1 / S2, RSS) | Core / `quickjs-ng` (S1 / S2, RSS) | Full / `hermes` (S1 / S2, RSS) |
| --- | --- | --- | --- |
| `startup` | `1,461× / 1,457×` (`1,478/1,468`) | `1,275× / 1,299×` (`1,308/1,311`) | **`0,399× / 0,382×`** (`0,447/0,448`) |
| `fibonacci` | `1,164× / 2,721×` (`1,459/1,476`) | `2,228× / 2,200×` (`1,271/1,302`) | `2,820× / 2,824×` (`0,448/0,444`) |
| `arithmetic-loop` | `1,574× / 1,698×` (`1,463/1,468`) | `1,929× / 1,920×` (`1,327/1,318`) | `1,170× / 1,160×` (`0,445/0,445`) |
| `string-build` | **`0,005× / 0,005×`** (`0,060/0,060`) | `1,220× / 1,263×` (`1,462/1,451`) | `1,095× / 1,097×` (`0,458/0,456`) |
| `array-ops` | **`0,586× / 0,576×`** (`0,406/0,405`) | **`0,727× / 0,727×`** (`0,448/0,449`) | **`0,342× / 0,340×`** (`0,646/0,648`) |
| `object-shapes` | `1,454× / 1,466×` (`0,620/0,619`) | **`0,738× / 0,714×`** (`0,661/0,660`) | `1,376× / 1,386×` (`0,685/0,686`) |
| `closures` | `3,225× / 3,192×` (`1,641/1,640`) | `2,665× / 2,617×` (`1,288/1,293`) | `1,444× / 2,570×` (`0,477/0,478`) |
| `app-bundle` | `1,838× / 1,856×` (`1,601/1,582`) | `1,435× / 1,349×` (`1,305/1,277`) | **`0,696× / 0,672×`** (`0,496/0,496`) |
| `richards` | `2,789× / 2,828×` (`1,153/1,146`) | `1,227× / 1,240×` (`1,376/1,394`) | `3,092× / 3,182×` (`0,479/0,478`) |
| `deltablue` | `2,138× / 2,160×` (`0,065/0,065`) | `1,044× / 1,076×` (`1,340/1,323`) | `2,409× / 2,443×` (`0,351/0,348`) |

## Memoria, persistencia, compilación y atribución (`ak-final/`)

- **`multi_instance` (100 vacíos, ciclo 1 / ciclo 2):** Nano `61,92 / 62,20 KiB/ctx`, Core `155,44 / 160,36 KiB/ctx`, Full `155,48 / 160,36 KiB/ctx`.
- **`persistent_bench` pico de heap vs. AG:** `dev-json-batch −62,5 %` (3 perfiles), `dev-plugin-events −54,4 %` Nano / `−56,5 %` Core y Full, `dev-rules-batch −30,3 %` Nano / `−35,3 %` Core y Full, `dev-host-bridge 1,000×`.
- **`compile_profile` aislado AG → AK:** `app-bundle` compact `3,199 → 2,894 ms` (`0,905×`, codegen `0,818×`), debug `3,230 → 2,764 ms` (`0,856×`, codegen `0,799×`); `deltablue 0,873×/0,891×`; `richards 0,849×/0,862×`; `fibonacci 0,780×/0,829×`.
- **`ag7_attribution.py` (`ak-final/ag7/attribution.json`):** `e4_create_transition` Core `131,9 ns/op` (supera `qjs 213,1` y `mqjs 609,5`), `e3_proto_2hop` Core `86,4 ns/op` (supera `qjs 116,5`), `e5_rope_concat_only 68,0–82,0 ns/op` (supera `qjs 82,2` y `mqjs 13 076,7`), `e1_global_loop 77,2–82,1 ns/op`.
- **Verificación integral:** 8 comprobaciones Cargo, `check-nano-symbols.sh` (`nano` y `mh-nano`), diferencial `73/73` (T0/T1), bibliotecas `50/50` (`TZ=UTC`, T0/T1) y Test262 passlists (`Nano 13 706/13 706`, `Core 29 506/29 506`, `Full 29 506/29 506`, `0` regresiones, `0` crashes).

## Cumplimiento de metas AH–AK

| Etapa | Metas cumplidas | Metas parciales / pendientes para AL–AN |
| --- | --- | --- |
| AH | Creación+instalación (`−47 %` a `−60 %`), Full `startup ≤ 0,60×` Hermes (`0,382–0,399×`). | Arranque CLI total: Nano `−11 %` a `−12 %` (meta `−25 %`), Core `−22 %` (meta `−35 %`). |
| AI | `multi_instance` 100 Core vacíos `155,44 KiB/ctx ≤ 200`, `string-build` RSS Core `0,676–0,678×` (`≥ 25 %`), 3/4 persistentes `−30,3 %` a `−62,5 %`, retención `ai4_await_four_windows 0,00 %`. | Prueba larga de 5 min (`stationary_rules`, `#[ignore]`) pendiente de ejecución dedicada. |
| AJ | Mejoras reproducibles sin regresiones de pared en los 5 ejes (`−1 %` a `−44 %`) y `budget=0` con `0 B` de tablas IC. | `fibonacci`/`closures ≤ 0,75×`, `arithmetic-loop ≤ 0,80×`, `richards`/`deltablue ≤ 0,85×` (sin cambio de ISA). |
| AK | `array-ops` 3/3 victorias, nueva victoria Core `object-shapes` vs. `quickjs-ng` (`0,738×/0,714×`), paridad SHA-256 en 8 `.nbc`, tabla AK5 publicada. | `richards`/`deltablue ≤ 0,70×`, `object-shapes ≤ 0,75×` S1∧S2 en Nano/Full, `app-bundle` compile `≥ 20 %`; Nano `arithmetic-loop` `+3,8/+5,9 %` por layout. |

## Reproducción

Los binarios congelados de AG están en `benchmarks/results/ag-baseline/bins/` y
los de cierre AK en `benchmarks/results/ak-final/bins/`. Desde la raíz:

```bash
scripts/limit-load.sh bash benchmarks/experiments/ah-ak-pairs.sh \
  benchmarks/results/ag-baseline/bins benchmarks/results/ak-final/bins s1
scripts/limit-load.sh python3 benchmarks/experiments/ag7_attribution.py \
  --bins-dir benchmarks/results/ak-final/bins --out-dir benchmarks/results/ak-final/ag7 --runs 7
scripts/limit-load.sh benchmarks/results/ak-final/bins/negu-test262 \
  run --profile core --expanded --check-passlist conformance/regression_passlist.txt
```
