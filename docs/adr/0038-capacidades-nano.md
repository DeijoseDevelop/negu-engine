# ADR-0038: Inferir los requisitos del bytecode para Nano

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§9, 15, 16 y 20

## Contexto

Las imágenes v1.0 a v1.2 pueden contener instrucciones modernas con una
máscara de capacidades vacía. Una función anidada puede depender de ellas
aunque la entrada ejecute primero efectos observables.

## Opciones consideradas

- Exigir una nueva versión con máscara obligatoria simplificaría la selección,
  pero obligaría a regenerar imágenes y comprobar la veracidad de la máscara.
- Aprovechar el recorrido de verificación permite examinar instrucciones
  decodificadas y tablas sin una segunda pasada por el código.

## Decisión

El módulo verificado conserva un indicador derivado de literales BigInt,
RegExp, indicadores de funciones async y generadoras, instrucciones modernas
y enlaces ES. Nano rechaza esos módulos antes de registrarlos. Se comprueba
también un módulo previamente verificado en Core. Los nombres de globales se
resuelven dinámicamente. Se mantienen el formato y el código compartido por Arc.

## Evidencia

Las pruebas de perfiles cubren la ejecución de closures y JSON, ausencia de
globales, rechazo antes de efectos, enlaces ES, interrupción y presupuesto.
La corrida de Nano 235336Z del ADR-0037 ejercita bytecode de las ocho cargas.
El coste marginal del indicador y el arranque se evaluarán aisladamente.

## Consecuencias

Una función incompatible sin llamadas también provoca rechazo. No hay
detección estática de todos los usos dinámicos. La biblioteca esencial omite
el registro de capa 2, Intl y eval. Las raíces de prototipos internos siguen
compartiendo la implementación de Core.
