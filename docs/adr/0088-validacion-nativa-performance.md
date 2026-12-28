# ADR-0088: Separar el diagnóstico nativo de Performance de la distribución ordinaria

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, Q1–Q4 parcial
- **Especificación v4.0:** §07, §10, §11, §21–23

## Contexto

El [ensayo de promoción](0087-coste-y-amortizacion-t2.md) solo justifica continuar la investigación en Linux x86-64. El emisor depende de la ABI y la publicación de páginas de este sistema. La [matriz](../performance.md#matriz-de-validación-nativa) requiere distinguir entre compilar un paquete ordinario, ejecutar una hoja de prueba y admitir aplicaciones con T2.

## Opciones consideradas

- Integrar el generador en la biblioteca distribuida ampliaría el alcance de la memoria ejecutable y de las pruebas de ABI antes de disponer de seis informes.
- Añadir un ejecutable independiente aumenta el tamaño del paquete experimental y permite comprobar una entrada real sin cambiar el contrato de la biblioteca.
- Limitarse a compilar todas las arquitecturas detectaría fallos de construcción y dejaría sin comprobar permisos, ejecución y retirada.

## Decisión

Probar la segunda opción en Linux x86-64. El ejecutable solo acepta una carga fija y requiere activación explícita para publicar código. La capacidad compilada y la entrada efectiva se consultan por separado. Un resultado correcto obtenido por retorno al intérprete debe fallar la validación nativa. La CLI ordinaria y la ABI C mantienen sus perfiles previos. No se amplía la superficie de código unsafe ni se añaden dependencias al motor.

La [matriz de distribución](../../.github/workflows/release.yml) comprueba host, arquitectura y grafo por perfil antes del paquete ordinario. La ejecución manual con pilot añade el ensayo aislado fuera del directorio de publicación. Los cinco destinos restantes necesitan emisor o adaptación de ABI, publicación segura y pruebas físicas antes de habilitar T2.

## Evidencia

- Base 03ae3cc0c86eba58dc0f5b57d4b98bb945a0eb44 en Linux Mint 27, kernel 7.0.0-56-generic x86-64, glibc 2.43, Ryzen 7 7730U, rustc 1.97.1 y clang 21. Release predeterminado, un trabajador, 75 % de un núcleo, 2 GiB de presión, máximo 3 GiB sin swap.
- [Repetición de P](../../benchmarks/q-linux-x64.md) con el protocolo de ADR-0087, 408 procesos medidos y otros 102 AOT. Muestras locales en `benchmarks/results/p-cost-20261228T201436.838725Z/`. Solo arithmetic-calls cumple el criterio. Ahorro automático mediano del 80,90 % [80,17 %, 81,92 %] en 256 llamadas y cruce en la 35 frente a la 34 anterior. La estimación del control apagado sigue siendo imprecisa [−153,26 %, 3,48 %]. Se mantienen las restricciones de la campaña anterior.
- [Receta del piloto](../performance.md#reproducción-desde-el-repositorio). Pasaron las pruebas de permisos RW a RX, denegación, retirada bajo presión, GC, cancelación, agotamiento y siete pruebas de transición incluida la diferencial con ambos emisores AOT. La prueba instalada obtuvo 42 en T1 y con una entrada nativa, sin desoptimización. Pasaron el arnés C11, cliente heredado, pkg-config y CMake. La compilación local de la biblioteca incluía un ajuste previo sin publicar de la consulta de Intl, con Intl apagado.
- Tamaños locales en bytes del ejecutable experimental 3 089 176, CLI 3 223 912, biblioteca dinámica 3 033 752 y estática 28 213 686. Solo el primero se añade al paquete junto a la guía. No se altera el bytecode ni la ruta ordinaria de ejecución. Los tiempos del laboratorio corresponden a las cargas de P, no al arranque del diagnóstico.

## Consecuencias

Se puede comprobar un paquete extraído sin el árbol Rust. El resultado del diagnóstico cubre una sola función y no habilita T2 para código arbitrario. Los ejecutores remotos y sus paquetes siguen sin verificar. El cierre requiere seis informes satisfactorios y la aceptación de la decisión.
