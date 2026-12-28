# ADR-0087: Medir el coste acumulado y la amortización de T2

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, P3 y P4
- **Especificación v4.0:** §07, §10, §11, §21–23

## Contexto

El [barrido de P1 y P2](0086-promocion-por-entrada.md) verifica la política con un oráculo por llamada. Para evaluar el coste que pagaría el host hace falta separar esa verificación del intervalo medido y conservar los rechazos, la retirada y el GC.

## Opciones consideradas

- Cronometrar el barrido directamente conserva el oráculo, pero incluye la captura de depuración y la segunda ejecución.
- Compartir la entrada de una hoja entre la captura y el host exige probar cuota, cancelación y reanudación en ambas rutas. Permite comparar cuatro modos dentro del mismo ejecutable.
- Medir solo el cuerpo nativo abarata el ensayo y oculta el calentamiento, la compilación y el retorno a la VM.

## Decisión

Usar la segunda opción en el laboratorio. El host experimental entra por `jit-hooks` y comparte validaciones y recursos con la VM. T1 llama directamente. El modo `off` ensaya la entrada de Performance con T2 apagado y retorno inmediato al intérprete. Es un control experimental porque Performance sigue reservado. El modo `forced` intenta compilar en la primera entrada elegible. El modo `auto` exige 32 llamadas completadas y al menos cuatro pasos acumulados por byte. Ambos retiran la única posición tras dos fallos de guarda. No activar la promoción general ni seleccionar un umbral de producto.

## Evidencia

[Tablas y curvas por carga](../../benchmarks/p-cost-linux-x64.md) y [receta](../../benchmarks/README.md#coste-y-amortización-de-t2). Campaña local `benchmarks/results/p-cost-20261228T142432.340028Z/` sobre ff58df4 más los cambios del piloto. Linux x86-64, Ryzen 7 7730U, glibc 2.43, rustc 1.97.1, clang 21, release, un trabajador al 75 % de un núcleo, 2 GiB de presión y 3 GiB máximos sin swap. El archivo environment.json conserva versiones, límites y hashes. Se excluyó la ronda cero. El orden rota con desplazamientos 0, 1, 3, 2. Son 408 procesos medidos en cuatro modos y 102 procesos AOT independientes. Se verificaron las salidas y la cuota acumulada por llamada entre los cuatro modos.

La primera llamada comienza después de la instalación. El host usa la declaración de cada carga con entradas controladas. Ejecuta addOne una vez en frío, 4096 veces con enteros o con tipos alternados después de 1024 enteros, 256 sumas de 1000 términos o 128 llamadas a fib(10). Los dos programas de nivel superior se ejecutan completos sin OSR ni intervención del sitio. La curva suma intervalos de llamada con observación, publicación, guardas y GC entre cuartos. Excluye el oráculo, el registro de muestras y la E/S. AOT compila y enlaza una vez por carga y ejecuta el programa JS original con arranque. Sus cifras tienen otro alcance.

El criterio previo exige al menos 5 % de ahorro mediano emparejado al final y límite inferior positivo del IC del 95 %. Se remuestrean pares de procesos por ronda 4000 veces con semilla 86087. Para estimar régimen estable exigimos al menos 64 llamadas, entradas nativas sin retirada ni salidas y límite inferior positivo para la diferencia de medianas del último cuarto. Se divide la mediana de compilación y publicación por ese ahorro por llamada, se redondea hacia arriba y se suma el calentamiento. El cruce confirmado es la primera entrada desde la promoción con ventaja acumulada mediana estricta hasta el final e intervalo final favorable. La estimación y el cruce usan pares, por lo que pueden diferir de la resta de medianas de las tablas.

- En arithmetic-calls, 31,619 µs de compilación automática y 61,143 µs de ahorro estable predicen una llamada adicional. El cruce se confirmó en la 34 frente a la 33 prevista. Hubo 224 entradas sin salida, tres GC y 5176 bytes de código y metadatos. Ahorro final del 79,69 % [79,12 %, 80,96 %]. Forzar recuperó el coste en la primera llamada.
- En tiny-calls se estimó la llamada 2484 en automático. El ahorro final del 5,44 % [−1,48 %, 9,41 %] deja la amortización sin confirmar. En frío forzar costó 25,231 µs en total. En type-switch se retiraron 4384 bytes tras dos salidas en 996 entradas automáticas. Fibonacci fue rechazado por opcode 0x0e. Ninguno de estos casos ni los controles de nivel superior acredita amortización.
- El modo apagado sufrió una regresión del 144,01 % en la suma repetida. Se observaron pausas cercanas a 27 ms tanto allí como en type-switch automático. Los máximos de pared incluyen planificación y límites de CPU. La medición no permite atribuir esas pausas al compilador. Se conservaron todas las muestras.

## Consecuencias

El único beneficio confirmado corresponde a sumas repetidas en esta máquina. Antes de ampliar el piloto habría que repetir esa familia aislando las pausas del sistema y medir el coste del modo apagado en la integración real. La entrada experimental y los ejemplos mantienen el generador fuera de Nano, Core y Full. Se conserva la ABI C y el formato de bytecode.
