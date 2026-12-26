# ADR-0040: Reservar los prototipos modernos sólo cuando se instala la capa 2

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§14–16, 19 y 21

## Contexto

Nano omitía el registro de globales modernos pero mantenía vivos sus
prototipos en cada instancia. Las raíces y el indicador de disponibilidad
de la biblioteca se gestionaban por separado.

## Opciones consideradas

- Mantener los prototipos vacíos simplifica los accesos directos, a costa de
  reservar y trazar objetos que Nano nunca instala.
- Agrupar las raíces modernas en un bloque opcional exige comprobar su
  presencia en los consumidores. Permite omitir las asignaciones y su trazado.

## Decisión

Se agrupan los handles en `Option<ModernIntrinsics>`. Se construyen sólo
al instalar la capa 2, incluidos los de Intl cuando corresponda. El GC traza
el grupo presente y la VM consulta su disponibilidad al admitir bytecode.
Se descarta rellenar campos ausentes con handles ficticios o alias de
Object.prototype.

## Evidencia

Ensayo local de 30 construcciones por configuración desde la revisión
`312e2c0175f7ec90d9ef2d0cd4c010722c03d6ed` y con el cambio de este ADR,
Linux x86_64, AMD Ryzen 7 7730U, rustc 1.97.1, Cargo release sin compilador.
Se consulta HeapDiagnostics inmediatamente después de crear cada contexto,
sin cargar programas. En cada serie se repitió el mismo valor en las 30
muestras (desviación cero, mediana, p95 y p99 coincidentes).

| Configuración | Objetos vivos antes | Después | Bytes contabilizados antes | Después |
|---|---:|---:|---:|---:|
| Nano | 190 | 166 | 28 002 | 26 082 |
| Core sin compilador | 347 | 347 | 51 711 | 51 711 |

Los datos locales quedan en `benchmarks/results/nano-heap-{before,after}.txt`.
Para repetir, usar el mismo arnés de este ADR en ambas revisiones.

```sh
cargo build --release --locked --target-dir target/nano-check -p negu-engine --no-default-features --features nano
rustc --edition=2024 -O benchmarks/experiments/profile-heap.rs \
  --extern negu_engine=target/nano-check/release/libnegu_engine.rlib \
  -L dependency=target/nano-check/release/deps -o target/nano-check/count
target/nano-check/count
```

El ensayo cuantifica el heap JS contabilizado. El tamaño del contexto Rust,
el RSS, el tiempo de arranque y la huella del código requieren mediciones
independientes. La prueba de perfiles fuerza una recolección antes de usar
Array en Nano y Map en Core.

## Consecuencias

Los consumidores Rust de campos internos de capa 2 deben usar el acceso
comprobado, por ejemplo `intrinsics.modern()?.map_proto`. La ABI C y el
formato de bytecode se conservan. El bloque opcional sigue ocupando espacio
en el contexto y queda pendiente excluir código moderno del binario Nano.
