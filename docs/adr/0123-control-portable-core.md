# ADR-0123: Compartir un control de Core entre Android, Apple y escritorio

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1 y mantenimiento P0
- **Especificación v4.0:** §§16–17, 20–23

## Contexto

El [plan de portabilidad](../planes/plan-maestro-negu-portabilidad.md) necesita separar los fallos de ejecución de los del empaquetado. El ejemplo C de ciclo de vida depende de pthread y del compilador residente.

## Opciones consideradas

### Opción A: un consumidor C11 y un corpus compartido

La misma prueba ejercita la ABI 1.2 y el verificador en cada SO. Hay que mantener un puente para cada lenguaje y distribuir los mismos bytes.

### Opción B: reescribir las pruebas en cada SDK

Permite probar interfaces idiomáticas, pero duplica las reglas y dificulta distinguir fallos del motor y del host.

## Decisión

Adoptar A como contrato de prueba común con controles propios de cada SDK para una ejecución numérica síncrona. Preparar variantes experimentales de Core con y sin compilador por separado, sin JIT. Probar Android primero con JNI y un AAR por variante. En Apple usar una biblioteca estática por destino dentro de un XCFramework. En escritorio comprobar enlace dinámico y estático. Posponer sesiones persistentes hasta validar el cierre y el modelo de hilo.

## Evidencia

El diagnóstico de Linux sobre libnegu preexistente mediante Python reprodujo 21, 42 y 21 y el drenado explícito. La comprobación de sintaxis C pasó con Clang del NDK 28.2.13676358 para API 24 ARM64 y x86-64. El [registro PM0 y PM1](../../platforms/tests/portable/README.md) verifica las dos variantes con enlace estático y dinámico en Linux x86-64, el rechazo de ABI 1.1 por el consumidor nuevo y la compatibilidad de clientes antiguos con el paquete compiler. Se mantiene 1.2 sin extensiones opcionales para el primer control. Ambos AAR superaron la inspección ELF y la instrumentación debug pasó en emuladores Android 15 x86-64 de 4 y 16 KiB. Quedan el consumidor externo, ARM64 físico y Apple. Véase [procedimiento](../../platforms/portable.md).

No hay mediciones comparativas. Antes de distribuir, registrar el coste del puente y el tamaño incremental frente a una aplicación vacía con el protocolo del plan, por arquitectura y variante.

## Consecuencias

El núcleo y la ABI se mantienen. Cada llamada numérica crea y destruye su contexto en el hilo llamador. El coste de creación queda incluido y esta interfaz no sirve para animaciones por frame. No se añade soporte para Nano, Full ni Performance. El control integrado en JNI es provisional y deberá aislarse del producto final.
