# ADR-0092: Adaptar las hojas T2 al piloto experimental de Windows MSVC

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, Q2 y Q3
- **Especificación v4.0:** §10, §11, §16 y §20–23

## Contexto

La comprobación de páginas de Q1 funciona en ambos ejecutores de Windows. Para evaluar transiciones y retirada se necesita una hoja que respete la ABI nativa y un ejecutable independiente del árbol fuente.

## Opciones consideradas

### Opción A. Mantener la exclusión

El intérprete sigue disponible y se evita una nueva frontera de memoria. Esta alternativa deja sin evidencia nativa los dos destinos.

### Opción B. Reutilizar los emisores del piloto y aislar la publicación

Permite compartir la MIR, el presupuesto y las guardias. Exige adaptar la entrada de Win64 y revisar la reserva de páginas por sistema operativo.

## Decisión

Ensayar B en el workspace opcional. En x64 el argumento del estado llega por RCX y la salida fría usa R8 para preservar RSI. En ARM64 las hojas ya utilizan X0 y registros temporales sin tocar X18. No se admiten llamadas externas desde la hoja ni propagación de excepciones nativas a través del código generado.

El módulo wx_mem consulta el tamaño de página y solicita una reserva privada RW. Solo tras copiar el búfer se cambia el permiso a RX y se sincroniza la caché de instrucciones. Una denegación cancela la publicación. La reserva se libera también en salidas parciales. La biblioteca C mantiene desactivado el JIT.

## Evidencia

La compilación cruzada de comprobación con todos los targets del workspace aislado pasó para x86_64-pc-windows-msvc desde Linux con rustc 1.97.1. En Linux x86-64 pasaron las pruebas del workspace JIT, promoción y coste con el limitador del proyecto. Los controles nativos de Q1 documentados en [la matriz](../performance.md) solo acreditan permisos. El [procedimiento de Windows](../../scripts/verify-performance.ps1) requiere el ejecutor de la arquitectura correspondiente, las pruebas de transición, el barrido de promoción y el diagnóstico extraído del paquete. Se comprueban la ABI actual y el cliente heredado. Las ejecuciones de coste son controles funcionales. La inferencia de rendimiento exige repeticiones y restricciones equivalentes a las de ADR-0087.

## Consecuencias

El paquete ordinario se conserva. El archivo experimental añade un diagnóstico voluntario y no se publica como versión estable. Quedan pendientes la evidencia nativa, el diferencial AOT y la amortización por arquitectura antes de cerrar Q2 y Q3. El código generado carece de metadatos de desenrollado para el depurador de Windows.
