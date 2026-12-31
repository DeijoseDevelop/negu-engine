# ADR-0125: Compartir libnegu entre JNI y consumidores nativos con Prefab

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1, PM2.2
- **Especificación v4.0:** §§16–17, 20–23

## Contexto

El [consumidor minificado](0124-consumidor-android-externo.md) solo accedía a Kotlin. El mismo proceso debe poder integrar clientes C11, C++17 y otras bibliotecas del host sin cargar dos motores por ABI ni confundir el perfil seleccionado.

## Opciones consideradas

### Opción A. Módulo Prefab de cabeceras con enlace CMake a jni/

Prefab publica las cabeceras oficiales. Un archivo CMake incluido en el módulo enlaza con la biblioteca de la arquitectura que Gradle extrae del AAR. Conserva un único binario y requiere una inclusión adicional en el consumidor. Hay que validar el diseño del AAR extraído con cada actualización de AGP.

### Opción B. Repetir la biblioteca en prefab/ y jni/

Simplifica el enlace desde CMake, pero duplica bytes en el AAR y obliga a comprobar que ambos archivos coincidan y que el empaquetador no los mezcle.

## Decisión

Adoptar A, sin añadir símbolos a la ABI C. Conservar símbolos de depuración por variante fuera del AAR. El consumidor externo usa el mismo módulo verificado desde C y C++ y carga otra biblioteca Rust independiente. Esta sonda aislada usa el nombre JNI reservado para su método sin desreferenciar punteros ni depender del núcleo.

## Evidencia

[Procedimiento de Android](../../platforms/portable.md) y [consumidor externo](../../platforms/tests/android-app/README.md). Pasaron las comprobaciones de cabeceras, arquitectura, alineación ELF, enlace a libnegu y unicidad en los dos AAB y sus APK universales. La ejecución se registra por destino. La primera app con argumentos de CMake idénticos empaquetó la biblioteca con compilador en la variante runtime. El verificador rechazó ese AAB por diferencia de bytes con el AAR, confirmada en ARM64. Separar los modelos con el argumento NEGU_VARIANT evita reutilizar la dependencia nativa equivocada. No hay cambios de algoritmos ni mediciones de rendimiento. El peso de cada archivo es un inventario del paquete.

## Consecuencias

Cada contexto mantiene sus propias instalaciones. Compartir un módulo no autoriza a intercambiar identificadores ni valores mutables. Las aplicaciones Kotlin que prescinden de CMake siguen usando el mismo AAR.
