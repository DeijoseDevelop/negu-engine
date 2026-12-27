# ADR-0060: delimitar ámbitos, memoria y reanudación en T0 antes de la fase 7

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5–6, revisión previa a 7
- **Especificación v4.0:** §§11, 14, 19–23

## Contexto

Un nombre podía identificar registros distintos en bloques anidados. Las
reservas de las tablas de Nano no incluían los vectores que contienen
sus objetos. Performance necesita una prueba reproducible de transición
y trazado antes de considerar memoria ejecutable.

## Opciones consideradas

1. Serializar marcos y metadatos adicionales en NBC. Requeriría otra
   versión y un protocolo de identidad de instancias para los handles.
2. Mantener intervalos externos y capturar un estado exclusivo del contexto.
   Permite reutilizar el trazador de T0. Impide ejecutar otro programa sobre
   la instancia mientras existe una pausa.
3. Conservar únicamente el hook de inspección. Su préstamo termina al
   salir del callback y no permite verificar una reanudación posterior.

## Decisión

Adoptamos la segunda opción. Las variables locales se describen mediante
intervalos de PC semiabiertos del ámbito léxico, incluida la zona muerta.
Las coincidencias se resuelven en orden de cierre de ámbitos.

En depuración se acepta una pausa en una frontera del bucle principal T0.
La tabla deriva del módulo verificado y considera trazables todos los
registros etiquetados del marco. La captura conserva marcos, registros,
argumentos, acumulador, temporales, objetos pendientes, iteradores y
presupuesto. Su préstamo mutable impide transferir handles a otro heap.
El consumo de la captura reanuda en la instrucción pendiente y conserva
el contador de presupuesto. Las reentradas nativas quedan fuera del contrato.

La memoria de código futura deberá alternar entre escritura sin ejecución
y ejecución sin escritura. Para volver a escribir se exige que no haya
ejecutores activos. Publicar exige sincronización de caché, incluida la
invalidación de instrucciones en AArch64. En Linux se exigirán transiciones
de protección de página, en Windows protección y vaciado de caché de
instrucciones, y en macOS las autorizaciones y protección por hilo exigidas
por el sistema. El contrato lógico no concede permisos ni asigna páginas.

## Evidencia

Se verificaron las cinco puertas del workspace, Clippy con todas las features,
los cinco modos de wasm32, los símbolos de Nano y la paridad AOT. La lista
de Test262 pasó 23 048 de 23 048 casos sin regresiones.

Con `cargo test -p negu-engine --features nano,full,fixed-handles --test
profiles --test debug --test fixed_handles --test deopt_contract -- --nocapture`
pasan 20 pruebas. El caso de sombreado observa 1, 2 y 1 en ese orden.
En los programas de bucles, recursión, cierres y excepciones se captura la
primera visita de cada PC ejecutado, se recolecta y se reconstruye el Runner.
Coinciden el valor y el presupuesto restante respecto de la ejecución T0
continua. Una prueba de interrupción durante la pausa falló inicialmente.
Se comprueba la cancelación al entrar y al reanudar.

En Linux x86_64 y rustc 1.97.1 la prueba de 512 handles de objetos,
512 de cadenas y 1024 shapes mantiene 185 344 B de tablas y marcado.
La parte indirecta medida sube de 66 096 a 67 928 B al ejecutar el
programa con un array y un objeto de seis propiedades. Se miden capacidades
deterministas. Estos contadores se solapan con bytes vivos del heap y no
deben sumarse a ellos. El recorrido de diagnóstico es lineal en las tablas.
La instrumentación se consulta bajo demanda. No se extraen conclusiones
de velocidad a partir de las pruebas funcionales.

## Consecuencias

Nano expone la capacidad de tablas y marcado por separado de los buffers de
cadenas planas, overflow, arrays y shapes. Para mapas se mide el contenido
útil, excluyendo la sobrecarga de los nodos. Quedan fuera átomos, estructuras
del host, arenas del asignador y otros payloads de biblioteca. Se mantiene
el carácter dinámico de esas reservas. La transición es una prueba en T0.
La validación de código máquina en plataformas P0 queda pendiente.
