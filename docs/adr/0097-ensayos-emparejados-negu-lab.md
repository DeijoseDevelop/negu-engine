# ADR-0097: Añadir ensayos emparejados con remuestreo a negu-lab

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, R2
- **Especificación v4.0:** §§21–22

## Contexto

El ejecutor `negu-lab measure` recoge series secuenciales por motor y calcula
medianas, desviación estándar y percentiles p95/p99. Ese diseño sirve para
diagnóstico rápido, pero no controla la deriva térmica o de carga entre dos
ejecuciones consecutivas ni cuantifica la incertidumbre del cociente de
medianas ni las correcciones por comparaciones múltiples al evaluar diez
cargas simultáneamente.

## Opciones consideradas

### Opción A: mantener únicamente series por motor y scripts externos

- Reutiliza `measure` sin cambios en `negu-lab`.
- Deja fuera del binario del laboratorio la validación estricta por par, el
  orden balanceado AB/BA y los intervalos por remuestreo, dificultando la
  reproducción entre sesiones y plataformas.

### Opción B: subcomando `negu-lab paired` sin dependencias externas

- Añade `benchmarks/lab/src/paired.rs` usando únicamente `std` y `rss-run`
  (cero dependencias externas, cero `unsafe`).
- Ejecuta pares completos con orden AB/BA exactamente equilibrado y barajado
  mediante `SplitMix64` con semilla reproducible.
- Valida cada par (códigos de salida, truncamiento, UTF-8, igualdad entre
  extremos y coincidencia con la salida de referencia). Marca explícitamente
  pares incompletos e inválidos y nunca acredita mejoras si hay fallos o
  discrepancias.
- Calcula intervalos de confianza del 95 % y simultáneos con corrección de
  Bonferroni (`1 - 0,05/M`, 99,5 % para 10 cargas) mediante remuestreo de
  pares completos.
- Admite tanto nombres de motor del manifiesto (`mquickjs`, `quickjs-ng`,
  `hermes`, `negu-nano`, `negu:t0|t1`, `negu-full:t0|t1`) como binarios locales
  (`bin:<ruta>[:t0|:t1|:nano]`) que reciben exactamente los mismos bytes `.nbc`
  en modo `bytecode`.
- Añade el filtro repetible `--workload <nombre>` a `measure` y `paired` para
  aislar cargas diagnósticas sin ejecutar conjuntos reservados.

## Decisión

Adoptar la Opción B manteniendo intacto el comportamiento previo de
`negu-lab measure` como herramienta diagnóstica. Conservar el estado
`propuesto` hasta completar las campañas de R1 y AF1.

## Evidencia

Pruebas unitarias en `benchmarks/lab/src/paired.rs`:

1. `paired_identical_data_not_confirmed`: datos idénticos dan cociente 1,0 e
   IC que cubre 1,0 (`inconclusive`).
2. `paired_known_speedup_confirmed`: mejora sintética del 20 % devuelve
   cociente 0,80 e IC 95 % / 99,5 % inferiores a 1,0 (`confirmed_simultaneous`).
3. `paired_mismatched_output_marked_invalid`: discrepancia de salida invalida
   el veredicto con `stdout_mismatch`.
4. `paired_incomplete_pair_recorded_and_excluded`: fallo de un extremo queda
   registrado en `n_invalid` y se excluye del cálculo sin acreditar mejora.
5. `paired_schedule_is_balanced_and_seed_deterministic`: orden AB/BA equilibrado
   y reproducible por semilla.

## Consecuencias

- Facilita comparar candidato vs. base con los mismos bytes `.nbc` y parejas
  Negu vs. referencia bajo el protocolo de R2 y AF2.
- Mantiene cero dependencias externas, cero `unsafe` y compatibilidad con los
  perfiles existentes.
- No sustituye la separación por plataforma, cuota o familia de entrada, que
  sigue siendo obligatoria en cada informe.

