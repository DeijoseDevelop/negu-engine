# ADR-0095: Enlazar el diferencial AOT del piloto con MSVC

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, Q2
- **Especificación v4.0:** §16 y §20–23

## Contexto

La campaña de 387edf6 cubre promoción y amortización en Windows x86-64 y ARM64. La prueba de cuota diferencial usaba nombres de archivos de Linux y dependía del enlazador cc. En Windows el runtime estático de Rust se distribuye como negu_aot_rt.lib.

## Opciones consideradas

### Opción A. Comparar solo T0, T1 y T2

Evita compilar el workspace opcional. Dejaría sin comprobar la paridad de las excepciones y el coste de instrucciones de los dos emisores nativos.

### Opción B. Compartir el diferencial y adaptar el enlace

Reutiliza las once imágenes de prueba y sus resultados esperados. Requiere clang, el SDK de Windows y el entorno MSVC de la arquitectura del ejecutor.

## Decisión

Ensayar B exclusivamente en el backend opcional y en CI. Fijar la arquitectura de destino del IR, la compilación LLVM y el enlace según el proceso Rust. Cranelift usa la arquitectura del host. Resolver el archivo estático y el sufijo del ejecutable por plataforma. Conservar el flujo anterior de Linux.

## Evidencia

El listado de dependencias nativas de rustc 1.97.1 para x86_64-pc-windows-msvc incluye kernel32, ntdll, userenv, ws2_32, dbghelp y el CRT dinámico. El control reproduce differential_same_image_and_budget con la cuota exacta y una instrucción menos. En cada ejecutor se exigen 22 filas para once imágenes por dos emisores. La prueba se ejecuta mediante scripts/verify-performance.ps1. Los resultados nativos se registran en la matriz de Q tras revisar los artefactos. La compilación cruzada por sí sola no acredita el destino.

## Consecuencias

El control añade tiempo de construcción al piloto. No cambia el motor predeterminado, el formato NBC ni la ABI C. La comparación verifica resultados y cuotas, sin inferir rendimiento AOT de Windows.
