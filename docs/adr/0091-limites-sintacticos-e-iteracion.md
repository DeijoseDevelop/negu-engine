# ADR-0091: Contabilizar la recursión de expresiones y reutilizar los mecanismos de iteración y trabajos

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5, mantenimiento de AU3, H e I
- **Especificación v4.0:** §16, §20 y §21

## Contexto

La eliminación del coste general de asignación en ADR-0063 dejó sin cargo las ramas de un ternario y los cuerpos de flecha sin bloque. Se reprodujo un aborto en un hilo de 1 MiB con 10 000 ternarios. La auditoría posterior también encontró diferencias observables en clases, promesas, colecciones y métodos de biblioteca.

## Opciones consideradas

### Opción A. Reducir el límite global y materializar los resultados de map

Recorta entradas válidas y deja las llamadas sin coste desprotegidas. La evaluación inmediata además adelanta efectos del callback.

### Opción B. Cobrar los descensos recursivos y conservar las continuaciones

Permite sostener los casos legítimos anidados. Requiere proteger cada ruta recursiva y mantener vivos el iterador, los callbacks y los valores pendientes hasta consumirlos.

## Decisión

Aplicar B. Ternarios, asignaciones, yield y cuerpos de flecha con expresión usan el contador compartido. Se conservan los valores por defecto al convertir patrones y se captura el nombre interno de la clase en una celda. El token static puede ser un nombre de miembro. Push comprueba extensibilidad antes de mutar.

Core y Full resuelven los objetos con then invocable mediante un trabajo de la cola existente con callbacks de resolución y rechazo compartidos. Los iteradores síncronos de colecciones incorporan map diferido. Object.fromEntries recibe iterables mediante el mecanismo de spread. Nano conserva la ruta directa sobre arrays. Las mayúsculas usan la conversión Unicode existente y la fecha local usa el calendario UTC del núcleo con formato numérico predeterminado.

## Evidencia

Con el limitador del proyecto, ejecutar audit_au3 y embedder_safety en debug y release. El caso deep_branches_and_arrows_return_syntax_error aisló el SIGABRT antes del cambio. El barrido de los 31 directorios de Test262 en Core recuperó 177 casos sin pérdidas sobre 27 773. El barrido inicial de Nano detectó cinco pérdidas en Object.fromEntries y motivó su ruta independiente. Se recuperaron los cinco y se ampliaron las listas tras comprobar identificadores. Las nuevas aprobaciones se reparten así en la revisión 3bdf15a6e251 de Test262.

| Grupo | Nano | Core y Full por separado |
|---|---:|---:|
| Expresiones | 81 | 96 |
| Sentencias | 4 | 8 |
| Object | 4 | 10 |
| String | 20 | 22 |
| Array | 2 | 2 |
| Promise | Fuera de la selección | 35 |
| Date | Fuera de la selección | 4 |
| Total adicional | 111 | 177 |

Nano aprobó 13 358, falló 2 866 y omitió 15 038. Core y Full aprobaron los mismos 27 950 archivos, fallaron 9 198 y omitieron 1 052 cada uno. No hubo cierres inesperados. Se mantuvieron los denominadores separados de AggregateError y module-code. La reproducción usa los comandos de Test262 del plan maestro con las listas independientes. El entorno local fue Linux x86-64, Rust 1.97.1 y el limitador de la sección 6 de AGENTS.md.

## Consecuencias

Se mantiene la ABI y el formato NBC. La cola y las nuevas propiedades usan memoria del contexto. El adaptador de entradas materializa el iterable, con coste lineal y diferencias posibles en el orden de los efectos. Quedan pendientes la familia completa de helpers y las opciones regionales de ECMA-402. Esta decisión es de corrección funcional. Cualquier conclusión sobre coste requiere volver a medir arranque, heap e iteración con la misma cuota.
