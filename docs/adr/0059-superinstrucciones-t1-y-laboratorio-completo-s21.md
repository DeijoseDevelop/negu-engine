# ADR-0059: fusionar operaciones de acumulador y ampliar el laboratorio

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5 y 6
- **Especificación v4.0:** §§10–11, 21–23

## Contexto

El compilador guardaba el operando izquierdo en un temporal antes de cargar
un entero pequeño. Comparar y bifurcar requería dos despachos. En T1, cada
nuevo receptor con una propiedad heredada desplazaba al anterior.

## Opciones consideradas

1. Reescribir secuencias en T1 al cargar. Mantiene el repertorio de NBC,
   pero exige reasignar PC de saltos, manejadores y ubicaciones de depuración.
2. Emitir las formas fusionadas directamente. El verificador genérico
   comprueba operandos y límites y los dos backends comparten la reducción
   a MIR. Requiere actualizar lectores para consumir las nuevas instrucciones.
3. Posponerlo al JIT. Exigiría abrir una fase todavía reservada.

## Decisión

Se elige la segunda opción. NBC 1.2 incorpora ADD_I8, SUB_I8, MUL_I8 y
REM_I8 (0x72–0x75), y LT, LE, GT y GE con salto en falso (0x76–0x79).
Los inmediatos son enteros exactos con signo. El literal -0 conserva su
ruta general. T0 mantiene las conversiones y T1 comprueba el desbordamiento
y el signo del cero. Cada operación fusionada consume una unidad de
presupuesto, también cuando se desdobla en MIR. Los registros locales
se reutilizan solo cuando evaluar la derecha preserva su valor y la
lectura izquierda no requiere comprobar la zona muerta temporal.

Las lecturas heredadas admiten dos receptores por sitio bajo una época
común. Se conserva el límite total de bytes de las cachés. Los fallos
siguen pasando por la búsqueda general.

Boa v0.22 (337a3668a0dc86dd401ea20906e782249a64a228) y Moddable XS
(5ecb509b60e88d3313044f8f2c725e4d14c06b88) se construyen fuera del workspace.
El CLI de Boa activa el objeto Test262 para proporcionar print. XS usa
el modo script de xst. La feature gc-timing permite al host marcar el
inicio de collect. El reloj permanece fuera del núcleo.

## Evidencia

Se aplica scripts/limit-load.sh a cada comando por separado. La cuota
de 0,75 CPU impide comparar directamente con las cifras históricas de
ADR-0055. El límite de memoria es 3 GiB sin swap. Las pausas incluyen
tiempo de desplanificación y usan el percentil de rango más próximo.

La [comparativa](../laboratorio-0059.md) corresponde al código de este ADR
sobre 592fdb8. Se recompiló d8b6302 con la misma cuota. Se verificaron
170 series de los motores actuales y 20 de la referencia histórica.
Las salidas de las diez cargas coinciden. En Core T1 desde fuente
la mediana del bucle aritmético pasó de 1766,51 a 1481,62 ms y la de
Fibonacci de 129,52 a 120,82 ms. Las otras ocho medianas aumentaron,
incluyendo Richards (1220,29 a 1303,28 ms) y DeltaBlue (1906,02 a
1987,83 ms). No se puede atribuir el cambio a una IC concreta. El
experimento pendiente es aislar la política de reemplazo con el resto
de la VM y del compilador fijados.

Se ejecutaron las cinco puertas, el verificador WASM en cinco modos,
el control de símbolos de Nano, las pruebas AOT y 23 048/23 048 de la
lista. Las 68 líneas de QuickJS-ng coinciden con T0, T1, LLVM y Cranelift.
El compilador AOT release mide 8 280 784 B y el archivo estático de
runtime con aot-hooks mide 27 706 376 B.

La corrida local `memory-gc-2026-12-27T005741Z` conserva las muestras CSV.
Para 1, 10 y 50 instancias Nano contabilizó 26 696, 266 960 y 1 334 800 B.
Core y Full registraron 68 083, 680 830 y 3 404 150 B. Cada carga se ejecutó
una vez por perfil. Los percentiles reflejan los ciclos dentro de la carga,
sin inferir diferencias estadísticamente significativas. Richards no disparó
el recolector.

| Perfil | Carga | Ciclos | Mediana (ns) | p95 (ns) | p99 (ns) | Recuperados (B) |
|---|---|---:|---:|---:|---:|---:|
| Core | object-shapes | 5 | 1163536 | 29444518 | 29444518 | 0 |
| Core | array-ops | 1 | 388707 | 388707 | 388707 | 0 |
| Core | deltablue | 26 | 269834 | 460832 | 532265 | 24013171 |
| Full | object-shapes | 5 | 518360 | 2578723 | 2578723 | 0 |
| Full | array-ops | 1 | 698887 | 698887 | 698887 | 0 |
| Full | deltablue | 26 | 315130 | 558654 | 612576 | 24013171 |

## Consecuencias

El bytecode anterior sigue siendo válido. Un lector anterior rechaza
los nuevos opcodes. Cambia la cantidad de trabajo por unidad de presupuesto.
Se pueden comparar las salidas en los mismos programas. Los datos de
arranque multi-instancia suman bytes de heap contabilizados por contexto
y excluyen RSS, cachés del sistema y memoria no registrada por el heap.
