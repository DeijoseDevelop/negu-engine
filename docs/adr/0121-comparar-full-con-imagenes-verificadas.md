# ADR-0121: Verificar imágenes y muestras por modo en las sondas de Full

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5 y 6, AN
- **Especificación v4.0:** §§11, 19 y 21

## Contexto

El ensayo J1 compilaba por perfil y publicaba resúmenes. La depuración
emplea menos repeticiones en dos cargas y la cifra global ocultaba esa diferencia.

## Opciones consideradas

### A. Conservar únicamente el resumen por perfil

Reduce el espacio de archivo. Dificulta comprobar las colas y la identidad
del bytecode al interpretar diferencias pequeñas.

### B. Comparar bytes y archivar cada serie

Exige espacio y una carpeta común de imágenes. Permite detectar una diferencia
antes de comparar tiempos y reconstruir los percentiles por modo.

## Decisión

Añadir `--images` y `--t1` al ejemplo. La primera ejecución escribe las
imágenes y las siguientes comprueban igualdad exacta. Registrar muestras,
calentamiento y repeticiones por fila. Mantener la comparación persistente
en hosts externos y los emisores nativos en un experimento separado.

## Evidencia

[AN](../../benchmarks/al-ao.md#an-full) recoge el diagnóstico y la validación
de pausa, reanudación y retirada. Las sondas quedan fuera de la biblioteca.

## Consecuencias

Los consumidores anteriores conservan las claves existentes. Para repetir
con otro compilador se necesita otra carpeta de imágenes. Los tiempos de
depuración y la amortización AOT no se agregan a los de Full en reposo.
