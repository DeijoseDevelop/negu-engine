# ADR-0124: Verificar el AAR de Core desde una aplicación Android independiente

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1, PM2.2 y PM2.5
- **Especificación v4.0:** §§16–17, 20–23

## Contexto

El [control de Core](0123-control-portable-core.md) se ejecutó dentro de los APK de instrumentación de la biblioteca. Esa instalación deja sin probar la resolución de una dependencia AAR local, la conservación de las entradas JNI por R8 y el empaquetado del consumidor desde un AAB.

## Opciones consideradas

### Opción A. Aplicación temporal que importa los AAR

Copiar un proyecto Kotlin mínimo, las dos imágenes y los AAR a un directorio fuera del árbol. Una variante por dependencia permite verificar que cada aplicación cargue exactamente una biblioteca del motor por arquitectura. Requiere construir dos bundles y mantener la receta de Gradle.

### Opción B. Dependencia de proyecto en el mismo build de Gradle

Facilita depurar Kotlin y reutilizar las salidas intermedias. Puede ocultar archivos que faltan en el AAR y no representa la instalación de una aplicación externa.

## Decisión

Usar A como prueba de distribución. Generar los APK universales con bundletool a partir de los AAB minificados. Comprobar firma de prueba, alineación, recuperación tras error y resultado de la ejecución en AVD temporales. Mantener las pruebas de instrumentación para el desarrollo del puente. No cambiar el núcleo, la cabecera ni el versionado de la ABI.

## Evidencia

En Android 15 x86-64 con páginas de 4 y 16 KiB, ambos APK minificados pasaron 100 controles por combinación y devolvieron 42 tras rechazar una imagen truncada. Las bibliotecas y las imágenes coincidieron con los originales en los AAB y APK. [Procedimiento y resultados](../../platforms/portable.md#aplicación-externa-minificada). Es una prueba funcional de empaquetado. No mide rendimiento, memoria ni tamaño incremental de una aplicación.

## Consecuencias

Los mapas R8, paquetes y registros quedan en el directorio de artefactos ignorado. Los APK de prueba no se publican. La matriz de hardware, la instalación de APK divididos por dispositivo, Prefab y las pruebas de ciclo de vida siguen siendo independientes.
