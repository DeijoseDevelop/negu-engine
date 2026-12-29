# ADR-0094: Unificar escrituras de índices y respetar los proxies de arrays

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 5, mantenimiento de la biblioteca
- **Especificación v4.0:** §16 y §20

## Contexto

En 387edf6, Immer 9.0.21 y 10.1.1 fallaban al añadir una fila a un borrador. El proxy esperaba que push llamara a sus trampas. Una vez corregido ese paso, escribir el índice numérico durante la finalización podía dejar visible la clave textual anterior con un proxy ya revocado.

## Opciones consideradas

### Opción A. Extraer siempre el destino

Simplifica la operación sobre almacenamiento nativo, pero elimina efectos y comprobaciones del manejador.

### Opción B. Distinguir identificación y mutación

IsArray puede recorrer destinos de forma iterativa. Push necesita leer length, escribir cada índice y volver a escribir length a través del receptor. Mantener la ruta directa de arrays requiere distinguir las claves canónicas de las propiedades ordinarias.

## Decisión

Aplicar B. Compartir las comprobaciones de extensibilidad, congelación y longitud entre índices numéricos e índices canónicos ordinarios. Preservar los descriptores explícitos y las claves como 01. No incorporar APIs de host. En el corpus diferencial, Ajv desactiva su logger y la ejecución en UTC alinea la zona horaria de QuickJS-ng con la de Negu.

## Evidencia

Las tres regresiones de phase5_stdlib_modern fallaron antes de sus respectivas correcciones. Se ejecutan en T0 y T1 sobre el mismo bytecode. La comparación de bibliotecas usa tests/libraries/setup.py y tests/libraries/run_libraries.py con TZ=UTC, un perfil cada vez, bajo scripts/limit-load.sh. El caso de Immer comprueba actualización, conservación del original, identidad de una fila sin cambios, congelación y longitud.

Con Rust 1.97.1 en Linux x86-64 pasaron las 19 bibliotecas en UTC en ambos niveles. En horario local T1 coincidió en 18 de 19 por la fecha de dayjs. En Test262 3bdf15a6e251 se recuperaron built-ins/Array/isArray/proxy.js y proxy-revoked.js. Core y Full aprobaron los mismos 27 952 de 37 148 ejecutados. Nano conservó 13 358 de 16 224. No hubo pérdidas ni cierres inesperados.

## Consecuencias

La ruta de proxies ejecuta los callbacks observables de JavaScript. El cambio se evalúa por sus resultados y efectos, sin objetivo de optimización ni nueva estructura persistente. La ABI y el formato NBC se mantienen. Las pruebas de bibliotecas solo cubren los escenarios fijados en el manifiesto.
