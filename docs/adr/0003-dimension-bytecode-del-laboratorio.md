# ADR-0003: Dimensión bytecode del laboratorio comparativo

- Estado: aceptado
- Fecha: 2026-12-24
- Reemplaza a: —
- Reemplazado por: —

## Contexto

La especificación (sección 21) exige comparar «fuente contra fuente y
precompilado contra precompilado; nunca mezclar arquitecturas en una cifra
agregada». La primera línea base de ADR-0002 solo medía el modo fuente, lo
cual distorsionaba la comparación en contra de Hermes: Hermes está diseñado
para ejecutar bytecode precompilado (`.hbc`) en producción — su pipeline de
fuente JavaScript existe pero no es el camino rápido. La evidencia lo
confirmó en la primera medición dual: `app-bundle` (60 KiB de payload
estilo framework) tarda **34.16 ms en modo fuente** y **3.98 ms en modo
precompilado** — 8.6 veces más rápido por su camino de diseño.

Las tres referencias soportan bytecode precompilado, pero con ergonomías
muy distintas:

- **Hermes**: `hermesc -emit-binary -O` produce `.hbc`; el CLI `hermes`
  lo ejecuta directamente.
- **MicroQuickJS**: `mqjs -o x.bc` compila; `mqjs --allow-bytecode x.bc`
  ejecuta. Soportado de serie.
- **QuickJS-ng**: `qjsc -b -s` produce bytecode crudo, pero el CLI `qjs`
  **no puede ejecutarlo** — el bytecode crudo solo es consumible a través
  de la API C (`js_std_eval_binary`), que es exactamente como lo usa un
  embedder en producción.

## Opciones consideradas

1. **Medir solo modo fuente** — descartado: viola la sección 21 y
   misrepresenta a Hermes (y parcialmente a QuickJS-ng, cuyo caso de uso
   embebido típico también es precompilado).
2. **Medir bytecode de QuickJS-ng con un cargador propio (`qjs-bcrun`)** —
   ~60 líneas de C sobre `libqjs.a` con la secuencia `js_std_init_handlers` →
   `JS_NewRuntime` → `JS_ReadObject(JS_READ_OBJ_BYTECODE)` →
   `JS_EvalFunction` — la misma que `js_std_eval_binary` de
   quickjs-libc realiza internamente. Es la vía que usa cualquier
   embedder real.
3. **Parchear qjs.c para aceptar `.bc`** — descartado: modificar la
   referencia invalida la comparación; el laboratorio mide los motores
   tal como se distribuyen.
4. **Transpilar a ES5 antes de hermesc (como hace Elur Universal)** —
   descartado para el laboratorio: cambiar la entrada de un solo motor
   rompe la comparación. En su lugar, las cargas del laboratorio se
   escriben deliberadamente en el subconjunto ES5-compatible común
   (`var`, `function`, sin sintaxis moderna) para que **todos** los motores
   reciban exactamente la misma entrada. Las cargas con sintaxis moderna
   llegarán cuando Negu las soporte y se documentará entonces la política.

## Decisión

1. Toda carga se mide en dos series independientes: sin sufijo (fuente) y
   con sufijo `@hbc`/`@bc` (precompilado). Nunca se agregan juntas.
2. La compilación a bytecode se mide por separado (mediana de 3 ejecuciones)
   y **no** forma parte del tiempo de ejecución precompilada: en producción
   se compila en tiempo de build, no en el arranque.
3. `qjs-bcrun` se construye en el setup del laboratorio contra `libqjs.a`
   del propio build fijado de QuickJS-ng. Su secuencia de API es la misma
   que `qjs.c` usa internamente, por lo que la medición es
   producción-equivalente; la diferencia de superficie (sin REPL, sin
   flags) es irrelevante para las cargas no interactivas del laboratorio.
4. Se añade la carga `app-bundle` (60 KiB, 80 módulos estilo framework,
   determinista, sin `eval`): representa el arranque de aplicación real,
   donde domina el parseo — el escenario que la dimensión bytecode existe
   para medir.
5. El reporte incluye tabla de artefactos (tamaño, ratio artefacto/fuente,
   tiempo de compilación) y validación cruzada automática de salidas por
   carga, agrupando ambos modos: una discrepancia invalida la comparación
   de esa carga.

## Evidencia

Medición del 2026-12-24 (host: Ryzen 7 7730U, 16 núcleos, gcc 15.2,
datos crudos en `benchmarks/results/20261224T203638Z_*/`; reproducible con
`negu-lab setup && negu-lab measure`):

**Arranque de aplicación (`app-bundle`, 60 KiB, mediana de pared):**

| Motor | Fuente | Precompilado | Speedup |
|---|---|---|---|
| hermes | 34.16 ms | 3.98 ms | 8.6× |
| mquickjs | 22.30 ms | 1.31 ms | 17.0× |
| quickjs-ng | 7.86 ms | 1.63 ms | 4.8× |

**Artefactos del mismo payload (fuente: 60 280 B):**

| Motor | Artefacto | Ratio | Compilación |
|---|---|---|---|
| hermes `.hbc` | 43 738 B | 0.73× | 31.8 ms |
| quickjs-ng `.bc` | 53 747 B | 0.89× | 7.5 ms |
| mquickjs `.bc` | 160 720 B | 2.66× | 22.3 ms |

**Cargas dominadas por cómputo** (fibonacci, arithmetic-loop, closures):
fuente y precompilado difieren dentro del ruido — valida que la dimensión
bytecode solo importa donde hay parseo que amortizar, exactamente como
predice el modelo.

**Memoria base**: el modo precompilado reduce el pico RSS de arranque en
todos los motores (hermes 11.84→9.65 MiB; quickjs-ng 3.43→3.26 MiB): el
parser/compilador nunca se activa. MicroQuickJS permanece plano en
2.54 MiB en ambos modos — su diseño minimalista ya no tiene nada que
recortar, pero paga con límites estrictos (`object-shapes` agota su
memoria en ambos modos y se omite correctamente).

**Validación cruzada**: salidas idénticas por carga entre motores y entre
modos (p. ej. `app-bundle` → `426718` en las 6 series). Las series `@bc`
producen los mismos resultados que las de fuente — los pipelines de
bytecode son semánticamente correctos.

Observación metodológica honesta: la medición es a nivel de proceso
completo (incluye spawn). Elur Universal reporta inicialización in-process
de 2.6 ms para hermes-hbc; nuestro proceso completo tarda 4.16 ms en
`startup@hbc`. La diferencia es el coste de proceso/intérprete CLI, no del
motor embebido. La medición in-process queda como trabajo futuro anotado
en ADR-0002.

## Consecuencias

- El laboratorio cumple ahora la sección 21 completa en su dimensión de
  modos de ejecución.
- El tiempo total de medición se duplica aproximadamente (aceptable:
  corre con `nice` y no bloquea la estación de trabajo).
- El diseño de `.nbc` (ADR futuro, sección 24) ya tiene puntos de
  referencia cuantitativos: ratio artefacto/fuente entre 0.73× (Hermes,
  con formato binario denso) y 2.66× (MicroQuickJS, formato ingenuo) —
  un formato de bytecode puede ser *más pequeño* que la fuente, y ese
  debe ser el objetivo de Negu.
- `qjs-bcrun` es código C de soporte del laboratorio (no del motor);
  queda documentado aquí como excepción a «todo el tooling en Rust»,
  inevitable por tratarse de la API C de la referencia medida.
- Las cargas actuales son subconjunto ES5 por diseño; cuando Negu crezca
  hacia sintaxis moderna se necesitará decisión sobre transpilación o
  cargas diferenciadas por capacidad — pendiente para el ADR que introduzca
  esas cargas.
