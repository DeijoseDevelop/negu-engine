# ADR-0086: Ensayar promoción por entrada y retirar hojas inestables

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, P1 y P2
- **Especificación v4.0:** §07, §10, §11, §21, §23

## Contexto

Una hoja de siete bytes y un bucle de 37 bytes no acumulan el mismo trabajo por llamada. Una transición de enteros a cadenas también puede hacer que se abandone el código generado en cada entrada.

## Opciones consideradas

### Opción A. Promover solo por número de entradas

Requiere un contador por función. No distingue cuánto se ha ejecutado ni qué coste de compilación sugiere el tamaño de la hoja.

### Opción B. Combinar llamadas, pasos y tamaño

Requiere contar trabajo interpretado. El ensayo separa esa instrumentación de la medición de latencia y conserva la decisión fuera de los perfiles distribuidos.

## Decisión

Se propone B como experimento. Se compila al entrar después de alcanzar el umbral de llamadas terminadas y al menos cuatro instrucciones observadas por byte de la función. El factor cuatro y los dos abandonos antes de retirar son parámetros provisionales. No hay OSR. Un rechazo de compilación se conserva durante la vida de la posición. Una imagen o función distinta invalida el código activo. La instancia conserva un Arc a la imagen verificada y una configuración inmutable. Sustituir la configuración requiere una instancia nueva. El piloto admite una posición por instancia.

## Evidencia

[Ejemplo reproducible](../../backends/negu-jit/crates/negu-jit/examples/promotion.rs), base `9311cfe` y cambios locales. Dos barridos release en Linux x86-64, rustc 1.97.1 y los límites de AGENTS.md produjeron CSV idénticos en `benchmarks/results/promotion-DwkThtLf` y `promotion-93j62ZKS`. Cada barrido comprueba valor y presupuesto contra T0 en 3 845 llamadas distribuidas en veinte combinaciones.

| Caso | Umbrales de llamadas | Primera entrada nativa en cada umbral |
|---|---|---|
| Una llamada | 1, 8, 32, 128, 512 | ninguna |
| Suma de uno | 1, 8, 32, 128, 512 | 11, 11, 33, 129, ninguna |
| Bucle de suma | 1, 8, 32, 128, 512 | 2, 9, 33, 129, ninguna |
| Enteros y luego cadenas | 1, 8, 32, 128, 512 | 11, 11, 33, 129, ninguna |

El caso mixto retiró 4 384 bytes contabilizados tras dos salidas en las cuatro configuraciones que compilaron. Cada una realizó un intento y cero recompilaciones. La prueba de cuota de código cero hizo un intento en 128 llamadas. La sustitución de imagen conservando el índice no ejecutó el código retirado.

## Consecuencias

Los controles instrumentados con captura de T0 acreditan decisiones, resultados y cuota. El contador de depuración y la ejecución del oráculo impiden usar esos tiempos para elegir un umbral de producto. P3 y P4 deberán comparar rutas equivalentes sin esa instrumentación, incluyendo calentamiento, compilación, GC y salidas. Queda pendiente validar una caché de varias funciones antes de ampliar el piloto.
