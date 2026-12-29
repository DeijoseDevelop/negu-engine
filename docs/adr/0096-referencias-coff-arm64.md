# ADR-0096: Usar referencias de datos de 64 bits en COFF ARM64

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 7, Q2
- **Especificación v4.0:** §16 y §20–23

## Contexto

En [Windows ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52527836480/job/162513334019) sobre 6059c7b, LLVM enlazó la primera imagen. Cranelift 0.138.2 falló al emitir el objeto. Su escritor admite Aarch64AdrPrelPgHi21 y Aarch64AddAbsLo12Nc para ELF y Mach-O, pero carece de las variantes COFF. El acceso de main al bytecode y a la tabla de funciones genera ese par de reubicaciones cuando los datos están marcados como próximos.

## Opciones consideradas

### Opción A. Mantener un escritor COFF propio

Traducir el par de reubicaciones permitiría conservar el direccionamiento relativo. Requiere mantener una variante del emisor y probar sus correspondencias al actualizar Cranelift.

### Opción B. Cambiar la distancia de las dos referencias

Una referencia lejana sin PIC produce una carga literal con reubicación Abs8, representable mediante IMAGE_REL_ARM64_ADDR64. Añade un literal por referencia y conserva el enlace local de los símbolos.

## Decisión

Aplicar B solo a las referencias del punto de entrada en objetos COFF AArch64. El enlazador resuelve las direcciones. Conservar los dos emisores, las once imágenes y los controles de presupuesto. La opción coff-arm64-test permite probar la emisión desde Linux sin incorporar dependencias al motor.

## Evidencia

Reproducir desde la raíz bajo las cuotas de AGENTS.md.

```sh
scripts/limit-load.sh env CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked --manifest-path backends/negu-aot/Cargo.toml -p negu-aot --lib --features coff-arm64-test emits_arm64_coff
```

En Linux x86-64 con Rust 1.97.1 la prueba reprodujo el pánico en backend.rs:1010 antes del cambio y pasó después. La prueba construye un módulo con dos funciones nativas y comprueba la arquitectura del objeto y la presencia del bytecode completo. El control nativo de scripts/verify-performance.ps1 exige además enlazar y ejecutar las 22 combinaciones. La emisión cruzada no demuestra por sí misma que el binario funcione.

## Consecuencias

El cambio afecta a la preparación de main en Windows ARM64. No cambia el código de las funciones JavaScript, la ABI, los perfiles predeterminados ni el contrato NBC. No se infiere una ventaja de rendimiento. Si Cranelift incorpora reubicaciones de página para COFF se podrá reconsiderar la adaptación.
