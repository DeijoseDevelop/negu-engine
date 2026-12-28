# ADR-0083: Reanudar una hoja T2 en el marco capturado de T0

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, etapa O
- **Especificación v4.0:** §07, §10, §11, §23

## Contexto

El contrato de [ADR-0060](0060-contrato-desoptimizacion-safepoints-y-puerta-fase-7.md) conserva el llamador y sus raíces. Tras ejecutar parte de una hoja puede fallar una guarda de tipo. Deben preservarse efectos y presupuesto.

## Opciones consideradas

### Opción A. Reiniciar la función

Simplifica el despacho pero duplica instrucciones y puede repetir efectos. Solo es válida la selección previa a la entrada.

### Opción B. Conservar el marco interpretado

Mantiene la pila y permite reanudar por PC. Introduce una copia acotada de hasta 64 valores y exige validar la salida.

## Decisión

Se propone B para pruebas mediante la característica aditiva `jit-hooks`, que requiere `debug`. La VM no enlaza un emisor. El adaptador reside en la prueba aislada. Se captura T0 en PC cero, se compila desde el módulo del propio marco y se entrega la cuota restante. Se excluyen constructores, generadores y marcos complejos. MIR rechaza operaciones de host, asignaciones de heap, cierres con capturas y manejadores locales.

| Estado | Ubicación durante la hoja y al salir |
|---|---|
| Módulo, función, PC y base | CallFrame conserva identidad y base. El mapa nativo relaciona inicio de operación, PC, máscara conservadora y coste previo del bloque. |
| Registros | RBP apunta a la copia acotada de ranuras. T0 conserva originales. En salida parcial se validan longitud y procedencia de referencias antes de copiarlas. |
| Acumulador y cuota | R12 y R13 se vuelcan a JitExecState. El PC de reanudación aún no está cobrado. RET ya se cobró y retira la hoja. |
| Temporales, argumentos, cierre, receptor, excepción y finalización | DeoptState conserva temp, frames, last_thrown, iteradores y uniones activas. VmRoots traza los valores del llamador y de la captura. |
| Cancelación | Bandera de la instancia a la entrada, en retrocesos y al salir. No se convierte en excepción JS. |

La hoja no asigna objetos ni entra en el runtime. Solo se fuerza GC con el estado materializado. Las referencias nuevas solo pueden proceder del acumulador o de registros originales. El préstamo del motor conserva los mapas mientras se ejecuta el código nativo. La integración de despacho automático queda pendiente.

## Evidencia

[Pruebas de transición](../../backends/negu-jit/crates/negu-jit/tests/transition.rs). La comparación de cadenas producidas por coerción descubrió que Object.is comparaba handles en T0. La VM usa ahora igualdad por contenido en primitivas no numéricas y conserva SameValue para números. Se prueba la misma imagen en T0, T1 y la hoja forzada. Se comprueban el agotamiento del heap en el llamador tras el retorno nativo y la cancelación en un retroceso. La prueba de excepciones fuerza GC antes de la coerción en T0.

## Consecuencias

Se mantiene el ABI C. Faltan la inyección exhaustiva de GC e interrupción en puntos seguros, la comparación AOT y la evaluación de coste. La prueba solo cubre hojas síncronas y un llamador interpretado.
