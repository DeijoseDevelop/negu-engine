# ADR-0090: Emitir hojas T2 para Linux ARM64

- **Estado:** propuesto
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7, Q2 y Q3
- **Especificación v4.0:** §07, §10, §11, §21–23

## Contexto

[Q1](0089-comprobar-permisos-por-destino.md) verificó páginas RW y RX en Linux ARM64, pero faltaba ejecutar una función real. El emisor de x86-64 depende de la convención System V y la coherencia de instrucciones de esa arquitectura.

## Opciones consideradas

- Mantener T1 en exclusiva evita publicar páginas y deja pendiente la evaluación nativa.
- Usar el comparador Cranelift de M2 requiere revisar la contabilidad de memoria temporal y los mapas de PC antes de convertirlo en backend de ejecución.
- Emitir directamente desde la MIR verificada comparte las cuotas y el protocolo de retirada. Obliga a comprobar las codificaciones, saltos y guardas de cada arquitectura.

## Decisión

Ensayar la tercera opción con [baseline-aarch64](../../backends/negu-jit/crates/negu-jit/src/baseline_aarch64.rs) solo en Linux de 64 bits little-endian. Una hoja AAPCS64 recibe el estado en x0, usa x1–x9 como temporales y devuelve el motivo en w0. No llama al host, modifica la pila ni usa registros preservados. Los mapas indican desplazamientos en bytes. Las ramas largas se resuelven después de emitir los bloques y se valida su alcance.

Antes de un bloque se comprueba que cabe en la cuota. Cada instrucción completada descuenta una unidad. Una guarda fallida devuelve el PC pendiente con el acumulador y las ranuras sin mutar por esa instrucción. En retrocesos tomados se consulta la cancelación con una carga de adquisición. Operaciones no representables en Int32, incluidos ceros negativos, vuelven a la VM.

El único código unsafe adicional se limita a [wx_mem](../../backends/negu-jit/crates/negu-jit/src/wx_mem.rs). Tras retirar la escritura, el dueño del mapeo sincroniza las líneas de datos e instrucciones según CTR_EL0 antes de entregar la entrada. Se revisó la secuencia de barreras frente a [compiler-rt de LLVM](https://github.com/llvm/llvm-project/blob/main/compiler-rt/lib/builtins/clear_cache.c). La sincronización local evita depender de un símbolo externo ausente al enlazar con rust-lld y musl.

## Evidencia

Base 6b9902ea503aaf818d9f7087d99d2619bcd4786c más este cambio. Rust 1.97.1, Clippy cruzado para aarch64-unknown-linux-gnu, instrucciones fijas ensambladas con llvm-mc 21 y pruebas aarch64-unknown-linux-musl con rust-lld y QEMU user 10.2.1. En emulación se comprobaron paridad con T0/T1, presupuesto, guardas, cancelación, GC, interrupciones, permisos, liberación y 128 alternancias de dos hojas con resultados diferentes. La prueba del host devolvió 42 con una entrada y cero salidas. La emulación no mide rendimiento ni acredita la caché física.

El [flujo nativo](../../.github/workflows/arm64-pilot.yml) comprueba host y permisos, repite las pruebas con el diferencial AOT, verifica el paquete instalado, ejecuta el barrido y repite [P3 y P4](0087-coste-y-amortizacion-t2.md). Conserva las muestras en un artefacto por revisión. Consultar el [estado por destino](../performance.md) antes de interpretar las cifras.

## Consecuencias

Sin dependencias adicionales, cambios del bytecode o ABI C ni activación en Nano, Core o Full. La construcción experimental se separa por arquitectura. Los resultados de una CPU no determinan un umbral para otra. Quedan excluidos Windows y macOS, así como funciones que requieran llamadas, asignaciones o marcos no admitidos.
