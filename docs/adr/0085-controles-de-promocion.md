# ADR-0085: Separar las cargas de promoción del conjunto base

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, etapa P5
- **Especificación v4.0:** §21, §22, §23

## Contexto

El bucle aritmético original se ejecuta una sola vez en el nivel superior. Una política de promoción en la siguiente llamada necesita observar nuevas entradas.

## Opciones consideradas

### Opción A. Sustituir arithmetic-loop

Permitiría medir llamadas repetidas, pero perdería el control negativo y la continuidad de las series históricas.

### Opción B. Ofrecer una selección independiente

Mantiene las series originales y permite contrastar casos favorables y desfavorables. Exige verificar que la función que se desea medir sea elegible.

## Decisión

Se propone la selección explícita `--suite promotion` de negu-lab. Se conservan las suites base y extended. El laboratorio registra el nombre de la selección en environment.json. Las cargas adicionales usan el subconjunto común de JavaScript y una salida determinista.

## Evidencia

[Controles y reproducción](../../benchmarks/README.md#controles-de-promoción). La [prueba de elegibilidad](../../backends/negu-jit/crates/negu-jit/tests/pilot_m.rs) verifica la hoja de cada nueva carga. Los resultados de referencia se obtienen con el JIT desactivado y no acreditan aceleración nativa.

## Consecuencias

La nueva selección no activa T2 ni altera el protocolo de las dos suites previas. Un aumento del tiempo de ejecución de las llamadas en frío debe incluirse al decidir si compensa promover una función.
