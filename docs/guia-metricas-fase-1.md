# Guía de métricas y experimentos — Fase 1

Explicación directa de qué mide cada caso, métrica y arquitectura evaluada en
la Fase 1 (`ADR-0005`, `ADR-0006` y `ADR-0007`), sin jerga innecesaria.

## 1. Qué son las tres máquinas virtuales comparadas (`ADR-0007`)

Usando como ejemplo el cálculo `d = (a + b) * c`:

- **`stack` (pila):** no usa nombres para temporales; apila operandos y opera
  siempre con lo de arriba (`push a; push b; add; push c; mul; store d`).
  Produce el bytecode más pequeño, pero ejecuta muchos pasos.
- **`register` (registros):** cada instrucción indica explícitamente qué lee y
  dónde guarda (`add r3, r0, r1; mul r4, r3, r2`). Ejecuta menos pasos, pero
  las instrucciones son más anchas y las funciones necesitan más espacio.
- **`accumulator` (acumulador, elegida):** tiene un único registro implícito
  (`acc`) donde queda el último resultado (`lda a; add b; mul c; sta d`).
  Es el punto intermedio que usa V8 Ignition.

## 2. Qué simula cada carga de prueba (`ADR-0007`)

Cada carga ejercita una parte distinta del motor. En todas, **menos
milisegundos significa mayor velocidad**:

| Carga | Qué simula | Qué mide en realidad |
|---|---|---|
| `arithmetic-loop` | Un bucle `for` de 10 millones de vueltas con sumas, multiplicaciones y `%` | Velocidad bruta del bucle de la VM (poca memoria, mucha repetición) |
| `fibonacci` | `fib(28)` recursivo (~1 millón de llamadas) | Qué tan barato es **llamar y retornar funciones** |
| `closures` | 1000 funciones que recuerdan una variable (`value += step`), llamadas 500 veces cada una | Coste de **variables capturadas** (closures) y llamadas constantes |
| `object-shapes` | Crear 200 000 objetos `{ x, y, z }` y leer sus propiedades | Coste de **crear objetos y leer campos** |
| `array-ops` | Insertar 500 000 números en un array, sumarlos y ordenarlos (`sort`) con comparador | Indexación de arrays y llamadas de callback desde código nativo |
| `expr-bundle` | 80 funciones con fórmulas y ramas `if/else` | Principalmente **cuánto pesa el bytecode** (como un bundle JS real) |

## 3. Qué significa cada métrica técnica

| Métrica | En palabras simples | Por qué importa |
|---|---|---|
| **Bytecode total** | Cuántos bytes ocupa el programa compilado | Menor tamaño = carga más rápida, menos RAM/flash y mejor uso de caché |
| **Despachos totales** | Cuántas instrucciones interpretó la VM (iteraciones del `match` principal) | Cada despacho tiene un coste fijo; en bucles puros favorece a `register` |
| **Bucle máquina LLVM** | Cuánto pesa el código binario compilado del bucle principal de `negu-vm` | Más pequeño = binario más ligero y mejor encaje en la caché L1 de instrucciones |
| **Referencias a `%rsp`** | Cuántas veces la CPU tuvo que volcar o leer temporales en la pila nativa por falta de registros | Menos accesos a `%rsp` implica menor presión de registros y código más limpio |
| **Max frame slots** | Cuántas casillas de 8 bytes (`Compact64`) necesita cada función activa en memoria | Clave en recursión profunda y al ejecutar muchas instancias simultáneas |
| **Pico RSS** | Memoria RAM física máxima usada por el proceso (medida vía `rss-run`) | Menor RSS es crítico en móviles, plugins y dispositivos embebidos |

## 4. Qué miden los casos de referencias de heap (`ADR-0006`)

Comparan **handles indexados** (`handle_raw`, `4 B/objeto` de tabla) frente a
handles generacionales (`handle_gen`, `8 B/objeto`) y **punteros comprimidos**
(`compressed_ptr`, sin tabla pero con `unsafe` y reserva virtual contigua):

| Caso | Qué simula | Qué mostró |
|---|---|---|
| `seq_rw` | Recorrer objetos en orden secuencial | `handle_raw` y `compressed_ptr` empatan (`~3.0 ms` en `1M` objetos) |
| `rand_chase` | Saltar entre objetos al azar (rompe la caché de CPU) | Peor caso para `handle_raw`: paga `1.42×–1.90×` por consultar la tabla de índices |
| `mark_sim` | Recorrer todo el grafo vivo (simula fase *mark* del GC) | Mismo patrón que `rand_chase`: más indirecciones implican más fallos de caché |
| `compact_25` | Mover el 25% de los objetos para desfragmentar la RAM | **`handle_raw` es `1.38×–3.10×` más rápido**: solo actualiza la tabla, sin escanear todo el grafo |

## 5. Conclusión rápida de Fase 1

- **`register`** gana en cuentas y accesos seguidos (`arithmetic-loop`,
  `object-shapes`), pero engorda el bucle LLVM (`+36.6%`), aumenta la presión
  de registros (`+47.6%` referencias a `%rsp`), usa frames más grandes y pierde
  en llamadas (`fibonacci`, `closures`).
- **`stack`** logra el bytecode más compacto (`0.79×`), pero hace `1.51×` más
  despachos y es más lenta que `accumulator` en casi todas las cargas.
- **`accumulator`** ofrece el mejor equilibrio general: más rápida en llamadas
  y `array-ops`, frames más compactos (`3–7` slots), bucle LLVM más pequeño
  (`6851 B`), menor presión de registros (`206` `%rsp`) y bytecode `-10.1%` más
  chico que `register` — manteniendo cero `unsafe` y buena base para
  superinstrucciones en T1.

Nota: las mediciones de Fase 1 son de prototipos sin parser ECMAScript,
shapes, strings, builtins ni GC, por lo que **no** acreditan ventaja frente
a QuickJS-ng, MicroQuickJS o Hermes (`AGENTS.md` §1 y §9).
