# ADR-0093: Acotar la pila de expresiones primarias en el parser

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 3, mantenimiento del frontend
- **Especificación v4.0:** §20

## Contexto

El presupuesto de ADR-0063 y las guardias de ADR-0091 permiten que en release se acumulen hasta 192 primarias. Cada agrupación conserva los marcos del análisis de operadores. El tamaño de esos marcos cambia con el compilador. En Linux x86-64 con Rust 1.100.1, 798aa31 abortó en audit_au3 y embedder_safety al ejecutar las pruebas con 1 MiB de pila.

## Opciones consideradas

### Opción A. Bajar el límite global

Reduciría también las declaraciones y otras rutas más ligeras. Aumentar la pila del host trasladaría el coste a cada hilo y rompería la prueba de integración.

### Opción B. Contar las primarias activas y separar el despacho

Añade un contador usize al parser y dos fronteras de compilación para evitar que los temporales de otros tokens ocupen la pila de los grupos.

## Decisión

Aplicar B con un máximo adicional de 120 primarias activas. Mantener el presupuesto global y el coste de depuración. El exceso devuelve SyntaxError. Conservar las 55 expresiones de función anidadas válidas y la pila original en las pruebas.

## Evidencia

Sobre Linux x86-64 con scripts/limit-load.sh, repetir para cada versión de Rust con el perfil release.

```sh
scripts/limit-load.sh cargo +1.97.1 test --locked --release -p negu-engine --test audit_au3 --test embedder_safety --no-fail-fast
scripts/limit-load.sh cargo +1.100.1 test --locked --release -p negu-engine --test audit_au3 --test embedder_safety --no-fail-fast
```

En 798aa31 con 1.100.1 se registró SIGABRT en au3_12 y cyclic_structures_deep_syntax. Tras el cambio pasaron 17 y 4 pruebas respectivamente en ambas versiones, incluida au3_13 con subprocesos. La medida es binaria sobre una pila fija. No se infieren latencia ni consumo máximo a partir de ella. CI repite el caso optimizado con 1.100.1.

## Consecuencias

Un programa extremadamente anidado puede rechazarse antes en todos los perfiles que compilan fuente. No cambia la ABI ni el formato NBC. La cota requiere revalidación al cambiar de compilador o arquitectura.
