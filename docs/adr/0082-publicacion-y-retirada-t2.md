# ADR-0082: Aislar la publicación y retirada de hojas T2

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, etapa N
- **Especificación v4.0:** §07, §10, §11, §21, §23, §24

## Contexto

El piloto de [ADR-0081](0081-seleccion-backend-t2-y-aislamiento-negu-jit.md) reutilizaba el índice cero después de retirar la tabla. La prueba de regresión obtuvo dos identificadores iguales. Además, la API pública permitía publicar bytes sin pasar por la verificación del módulo.

## Opciones consideradas

### Opción A. Compartir páginas con contadores de ejecutores

Permite ejecución concurrente a costa de sincronización y reclamación diferida. El piloto no necesita despachar desde varios hilos.

### Opción B. Propiedad exclusiva por instancia

Un préstamo mutable impide retirar una función activa. El propietario del mapeo existe desde la reserva inicial. Cada publicación recibe un número irrepetible comprobado junto al índice.

## Decisión

Se propone B para Linux x86-64 LP64. El módulo privado rechaza una personalidad con READ_IMPLIES_EXEC o que no pueda consultar. Publica únicamente tras completar referencias y recibir éxito de mprotect al cambiar RW a RX. La caché de instrucciones es coherente en el destino del piloto. La retirada desacopla la tabla antes de destruir sus páginas y vectores. El contador global usa incremento comprobado y falla si se agota.

El límite temporal de baseline se comprueba antes de construir MIR. La cota usa el tamaño de instrucción mínimo de un byte, tablas densas por PC y reservas falibles para bloques, instrucciones, mapas, parches, código y trampolines. El presupuesto retenido cobra las capacidades de mapas y la entrada de despacho. El de código cobra páginas completas. El almacenamiento del asignador, la pila y el compilador comparativo Cranelift quedan fuera de esta contabilidad. Un rechazo por recursos o permisos suspende nuevas compilaciones baseline hasta retirar la tabla. Las funciones ya publicadas permanecen válidas.

## Evidencia

[Informe y reproducción](../../backends/negu-jit/README.md#validación-del-piloto-n-y-o). El ensayo comprueba permisos efectivos en /proc/self/maps y simula fallos después de RW y RX. La prueba de presión comprueba 128 ejecuciones y retiradas. El ensayo evalúa límites deterministas, sin conclusión estadística sobre velocidad. Falta una medición comparativa de memoria de proceso y latencia con los nuevos tamaños antes de recomendar la configuración.

## Consecuencias

La activación sigue siendo explícita. El host recibe el motivo del rechazo antes de ejecutar el intérprete. La suspensión por instancia también puede aplazar funciones más pequeñas. El código de publicación queda fuera de Nano, Core, Full y libnegu. Se mantienen pendientes la revisión de los límites y las demás plataformas.
