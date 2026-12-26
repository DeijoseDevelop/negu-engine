# ADR-0037: Registrar perfiles, niveles y revisión en el laboratorio

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§16, 21 y 22

## Contexto

La revisión local aparecía como `workspace` y el nivel dependía de los
valores por defecto del CLI. El manifiesto describía T0 aunque se usaba T1.

## Opciones consideradas

- Leer HEAD sin reconstruir es rápido, pero puede atribuir un binario antiguo
  al árbol actual.
- Reconstruir antes de medir añade tiempo fuera de las muestras y permite
  seleccionar recetas independientes.

## Decisión

Se reconstruyen los artefactos locales con el lockfile, se registra HEAD,
el estado del árbol, perfil, tier y flags. Full se aísla en otro directorio.
La selección implícita del laboratorio conserva sus cuatro motores. Nano
ejecuta solamente imágenes externas producidas por el CLI Core.

## Evidencia

Las pruebas del laboratorio verifican los argumentos de fuente y bytecode
y la separación de artefactos. Las corridas locales del 25 de diciembre
234924Z, 235104Z, 235336Z y 235542Z conservan muestras, entorno y resumen
en `benchmarks/results/`. Coinciden las salidas de las ocho cargas. Hubo
compilaciones simultáneas y modificaciones locales. Para decisiones de
velocidad se debe repetir en un commit limpio y sin carga concurrente.

## Consecuencias

`measure` necesita Git y Cargo para los motores locales. El script
`benchmarks/experiments/profile-sizes.py` mide por separado los ejecutables
y los archivos con y sin DEBUG. El tamaño del host de ejemplo incluye
servicios diferentes de los del CLI. Quedan pendientes PSS, coste por
feature y referencias adicionales.
