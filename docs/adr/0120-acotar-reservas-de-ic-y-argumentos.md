# ADR-0120: Acotar las reservas iniciales de IC y los argumentos síncronos

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 5, AM
- **Especificación v4.0:** §§10, 11, 19 y 21

## Contexto

Un solo sitio activo provoca la reserva de 64 entradas de IC. En la ABI 1.2,
`negu_call` y los callbacks C convierten los valores a través de vectores
temporales aunque solo crucen uno o dos argumentos.

## Opciones consideradas

### A. Conservar las reservas de AK

Evita crecimientos tempranos de la tabla y mantiene el tamaño de los marcos
nativos. Cada llamada con argumentos paga la reserva temporal.

### B. Reservar por demanda y prestar almacenamiento del marco

Empezar con 16 entradas, siempre dentro del presupuesto, y prestar cuatro
valores locales por dirección. Añade hasta 32 bytes de valores por conversión
y puede aumentar los fallos de IC cuando la tabla crece y se repuebla.

## Decisión

Evaluar B de forma provisional. Conservar el sondeo y las guardas de forma
y época. Validar cada valor antes de llamar. Usar almacenamiento dinámico
para listas mayores. Los trabajos encolados siguen siendo propietarios de
sus argumentos. Se descarta reinterpretar un puntero C como una referencia Rust.

## Evidencia

[AM](../../benchmarks/al-ao.md#am-core) describe el contraste de frontera.
Las pruebas cubren el límite 4/5, valores inválidos, reentrada, presión de
colisiones, polimorfismo y presupuesto cero. Falta aislar el coste de repoblar
las IC en sesiones completas antes de aceptar el cambio.

## Consecuencias

La primera tabla reserva una cuarta parte de las entradas de AK cuando
el presupuesto permite ambas capacidades. T0 y Nano mantienen las IC
desactivadas. La ABI y los clientes heredados no requieren recompilación.
Se pueden revertir por separado la constante y las dos conversiones.
