# ADR-0089: Comprobar permisos y retorno al intérprete por destino

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, Q1
- **Especificación v4.0:** §10, §11, §23

## Contexto

La [matriz de paquetes](../performance.md#verificación-de-paquetes-en-github-actions) identifica procesos nativos disponibles en Linux y Windows. La ABI instalada no requiere páginas de código dinámico. Hace falta evidencia independiente sobre sus permisos antes de extender el emisor.

## Opciones consideradas

- Esperar al emisor de cada ABI retrasa la detección de restricciones del sistema.
- Separar una prueba C de permisos y una prueba Rust de rechazo ofrece un diagnóstico reproducible sin incorporar dependencias al motor. Quedan pendientes las pruebas específicas del código emitido.

## Decisión

Ejecutar en serie las cuatro combinaciones de Linux y Windows. Comprobar el inventario, observar una página RW, cambiar a RX, sincronizar la caché, comprobar permisos y liberar. Repetir 128 veces sin ejecutar la página. Ante cualquier fallo se detiene la prueba. Verificar también que el motor con JIT apagado, o solicitado en un destino sin backend, informa del motivo, llama una vez a T1 y conserva en cero las entradas y los bytes nativos.

macOS queda fuera del CI de push por disponibilidad de ejecutores. Conserva las comprobaciones ordinarias en solicitudes de cambio, programación y activación manual. La distribución mantiene ambas arquitecturas.

## Evidencia

Prueba local en Linux x86-64 sobre 850ed10 más este cambio. Pasaron los 128 ciclos y el caso de JIT desactivado. El chequeo cruzado de Rust para x86_64-pc-windows-msvc solo verifica compilación. La [prueba C](../../platforms/tests/page_permissions.c) y el [contrato de retorno](../../backends/negu-jit/crates/negu-jit/tests/platform.rs) se reproducen con los pasos de verify-native-policy en [CI](../../.github/workflows/ci.yml).

## Consecuencias

La prueba es independiente del paquete y no modifica el código de producción, el rendimiento ni el tamaño del motor. Una página RX no demuestra que un emisor respete la ABI, que el código esté autorizado a ejecutarse o que haya beneficio de rendimiento. Q2 y Q3 siguen exigiendo pruebas nativas del backend.
