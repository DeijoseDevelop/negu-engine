# ADR-0039: Exponer inspección síncrona opcional en Full

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§11, 16 y 20

## Contexto

El muestreo de Observer omite instrucciones entre muestras. Depurar un
programa exige observar el estado antes de un punto concreto.

## Opciones consideradas

- Muestreo periódico, de menor frecuencia, sin garantía de parada en un PC.
- Callback opcional por instrucción con préstamos acotados y control del host.

## Decisión

Full activa `debug`. El callback recibe el módulo, función, PC relativo,
profundidad, registros y acumulador. Puede consultar DEBUG bajo demanda,
continuar o interrumpir. El host gestiona puntos de parada y la interacción
con el desarrollador. El núcleo permanece independiente de transporte e IO.

## Evidencia

Las pruebas cubren T0 y T1, llamadas anidadas, interrupción, retirada del
callback y ausencia de ubicación en imágenes compactas. La corrida 235542Z
del ADR-0037 utiliza Full sin callback instalado. Falta medir el coste de
una sesión activa antes de recomendar una frecuencia de inspección.

## Consecuencias

Core excluye el código de inspección cuando se compila solo. El callback
puede pausar dentro de la llamada. Interrumpir finaliza la ejecución. Quedan
pendientes continuaciones reanudables, mapas externos y variables por nombre.
