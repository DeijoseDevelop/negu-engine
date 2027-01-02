# ADR-0130: Aislar el piloto de retención y costes de Android

- **Estado:** propuesto
- **Fecha:** 2027-01-01
- **Fase del roadmap:** 5+, PM2.5 y PM6
- **Especificación v4.0:** secciones 21 y 23

## Contexto

ADR-0129 observa los contadores JNI y el proceso completo. Faltan controles
de alcanzabilidad en ART y del ciclo de vida de los datos nativos del host.
El tiempo de una sesión Kotlin incluye la cola de su hilo propietario.

## Opciones consideradas

### Opción A. Instrumentar el SDK distribuido

Permitiría observar todas las aplicaciones. Añadiría código y alteraría las
rutas medidas en cada consumidor, incluso fuera del laboratorio.

### Opción B. APK de instrumentación separado

Permite conservar las bibliotecas de la matriz y aislar una sonda de la ABI C.
Requiere dos compilaciones y no representa el arranque de una app release.

### Opción C. Limitarse a los contadores del puente

No añade código pero deja sin comprobar la retención de objetos Kotlin
y la ejecución individual de los finalizadores de objetos del host.

## Decisión

Adoptar B con Gradle optativo para ARM64 y las dos variantes de Core.
Contrastar los binarios y las imágenes con PM2. Separar procesos de tiempos
y memoria. No introducir dependencias de producción ni cambiar la ABI.
Guardar los CSV fuera de Git y rechazar series incompletas.

## Evidencia

[Piloto PM6](../../platforms/android/pm6/README.md). El protocolo es
diagnóstico. Una comparación exige las dos sesiones emparejadas y los
controles de incertidumbre del laboratorio antes de atribuir ventajas.

## Consecuencias

Se distingue la fase de carga del primer uso y se observan objetos
tras el cierre. La carga incluye la verificación. La memoria global del
asignador no identifica por sí sola el origen de una fuga. Los procesos
instrumentados no permiten certificar consumo energético ni arranque en frío
de la aplicación distribuida. El piloto no cambia Nano, Full ni Performance.
