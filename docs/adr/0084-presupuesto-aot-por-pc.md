# ADR-0084: Cobrar el bytecode ejecutado en LLVM y Cranelift

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, etapa O
- **Especificación v4.0:** §07, §10, §11, §21, §23

## Contexto

La prueba diferencial sobre la base `3a1e31f` reprodujo una desviación con una imagen de 514 bytes. T0 consumió 54 instrucciones y el ejecutable LLVM terminó incluso con 53. El cobro de entrada de [ADR-0079](0079-equivalencia-aot-abi-1-2-sdk-y-paquetes.md) y el de retrocesos dejaban tramos rectos sin contabilizar. La migración entre niveles debe conservar la cuota de la instancia.

## Opciones consideradas

### Opción A. Cobrar el bloque completo al entrar

Reduce comprobaciones pero puede cancelar antes de un efecto que sí cabía en la cuota, o cobrar instrucciones posteriores a una excepción.

### Opción B. Cobrar cada PC al ejecutarlo

Permite interrumpir en el mismo punto que T0 a costa de más instrucciones nativas y código emitido.

## Decisión

Se propone B. El MIR identifica el primer registro de cada PC en el bloque. Una comparación y su salto fusionado comparten coste cuando proceden del mismo PC. Se mantiene el cargo de entrada de `negu_aot_rt_frame_enter` por la primera instrucción. Si un salto vuelve a PC cero se cobra ese destino en la rama tomada. Los demás PC se cobran antes de ejecutar su primera operación. El coste de las llamadas anidadas sigue saliendo del mismo presupuesto. No cambia la ABI del runtime.

## Evidencia

[Prueba diferencial](../../backends/negu-jit/crates/negu-jit/tests/transition.rs) y [receta](../../backends/negu-jit/README.md#diferencial-de-presupuesto). La prueba exige el mismo resultado y traza, entrada T2 acreditada y éxito AOT con la cuota exacta de T0. Al quitar una unidad exige el diagnóstico de presupuesto agotado. Se conservan imágenes, informes de elegibilidad y tabla de resultados en `benchmarks/results/o5-*/` fuera de Git.

En Linux x86-64, LLVM O2 y la misma imagen inicial, el objeto pasó de 4 816 a 8 720 bytes. Son tamaños de objeto de ese caso concreto. La primera corrida fallida y la repetición están en `o5-1798466840403437211` y `o5-1798466909722162864`. Los tamaños son deterministas. Falta medir latencia y rendimiento en una campaña controlada antes de recomendar optimizaciones.

## Consecuencias

Los ejecutables existentes conservan su comportamiento hasta recompilarlos. Una cuota que antes admitía una ejecución AOT puede resultar insuficiente. Los perfiles interpretados y el formato NBC permanecen intactos. Los resultados históricos de rendimiento AOT deben medirse de nuevo con el cobro corregido.
