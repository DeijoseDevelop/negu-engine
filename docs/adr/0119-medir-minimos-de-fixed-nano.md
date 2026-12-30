# ADR-0119: Buscar el primer buffer compatible por carga de FixedNano

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, AL
- **Especificación v4.0:** §§19 y 21

## Contexto

Los cinco tamaños de C4 dejan hasta 255 KiB entre dos puntos. La partición
del buffer cambia con el tamaño. Una ejecución que termina con otro resultado
tampoco demuestra que el buffer sea suficiente.

## Opciones consideradas

### A. Bisección

Requiere menos ejecuciones, pero presupone que el éxito es monótono incluso
cuando cambian los límites de las distintas regiones.

### B. Barrido ascendente

Prueba cada KiB hasta la primera salida que coincide con Nano dinámico.
Consume más tiempo de laboratorio y conserva los cinco controles históricos.

## Decisión

Añadir la opción B mediante `fixed_nano_sweep --minimum`. Mantener la
invocación sin argumentos para C4. Separar el área de verificación interna,
la imagen prestada y la capacidad del vector de salida del host. El reloj
pertenece al ejemplo de escritorio. La sonda dinámica
vm_work_profile comparte la recogida de muestras de los otros perfiles
y selecciona explícitamente el ejecutor Nano con T0. Los perfiles y la
ABI permanecen iguales.

## Evidencia

[AL3](../../benchmarks/al-ao.md#al-nano) registra 11 cargas con paridad,
recuperación tras OOM y comprobaciones de asignación independientes. Las
observaciones individuales de duración se guardan solo para diagnóstico.

## Consecuencias

Se puede reproducir el primer éxito desde 32 KiB. Un éxito en el primer punto
es una cota superior. No se certifican placas, pila máxima ni el mínimo en bytes.
