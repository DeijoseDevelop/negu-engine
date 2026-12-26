# ADR-0054: formalizar perfiles y separar el estado opcional

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5, consolidación previa a 7
- **Especificación v4.0:** §§19–21, 23

## Contexto

La fachada debe distinguir la biblioteca disponible, el nivel de ejecución y la instrumentación. Nano aún reservaba registros de símbolos y módulos. La depuración del host requiere nombres y posiciones sin cambiar las imágenes compartidas.

## Opciones consideradas

### Opción A — Especializar el formato y los tipos por perfil

Reduce algunos campos a costa de mantener verificadores y productores divergentes.

### Opción B — Compartir la imagen y separar el estado opcional

Añade indirección en Core y exige que el host asocie los metadatos correctos a cada módulo. Permite combinar features y conservar la ABI.

### Opción C — Mantener las tablas en línea

Evita la indirección pero cobra los campos modernos a cada instancia Nano.

## Decisión

Adoptar B. El contrato de capacidades se consulta con `Profile::spec`. Performance queda reservado sin JIT. Nano omite el estado moderno. El presupuesto adicional cubre handles, entradas de shape y vectores de marcado. El GC guarda sus seis vectores en un bloque opcional, creado al reservar el presupuesto o en el primer ciclo. Full recibe Source Map v3 y locales por función como datos externos. El mapa admite segmentos sin ubicación. El host conserva la responsabilidad de emparejarlo con el bytecode.

## Evidencia

Base `290eead`, árbol de trabajo local, Linux x86_64, Ryzen 7 7730U, rustc 1.97.1. Medidas de layout con `cargo test -p negu-engine --features nano --test profiles context_size -- --nocapture` y tamaños de archivo con `stat -c %s` tras los builds release de [perfiles](../perfiles.md). El contexto inicial ocupaba 1072 B y el prototipo con los seis vectores en línea 1088 B. La reserva de 512 objetos, 512 cadenas y 1024 shapes mide 185344 B de capacidad en la prueba `fixed_tables`. Son tamaños deterministas, sin inferencias de latencia o RSS.

El contexto final mide 952 B. Los binarios release del ejemplo Nano y del CLI Core miden 1137928 y 2643440 B respectivamente. Pasaron la matriz wasm32, el aislamiento de símbolos y las comprobaciones de AGENTS.md §6. Línea base de Test262 con `negu-test262 run --profile nano` (3bdf15a6e251), también en `benchmarks/results/nano54b.txt`.

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 772 | 1968 | 354 | 0 |
| `built-ins/Boolean` | 39 | 7 | 5 | 0 |
| `built-ins/Error` | 26 | 46 | 21 | 0 |
| `built-ins/Function` | 191 | 221 | 97 | 0 |
| `built-ins/JSON` | 42 | 86 | 38 | 0 |
| `built-ins/Math` | 211 | 76 | 40 | 0 |
| `built-ins/Number` | 226 | 87 | 27 | 0 |
| `built-ins/Object` | 1835 | 1382 | 198 | 0 |
| `built-ins/String` | 517 | 452 | 269 | 0 |
| `language/block-scope` | 46 | 48 | 51 | 0 |
| `language/comments` | 39 | 11 | 2 | 0 |
| `language/expressions` | 2678 | 1363 | 7200 | 0 |
| `language/function-code` | 179 | 38 | 0 | 0 |
| `language/identifiers` | 135 | 73 | 60 | 0 |
| `language/literals` | 185 | 95 | 256 | 0 |
| `language/statements` | 1672 | 1356 | 6429 | 0 |
| `language/types` | 99 | 10 | 4 | 0 |
| **Total** | **8892** | **7319** | **15051** | **0** |

## Consecuencias

Los consumidores Rust que accedían a las tablas directamente deben usar `modern()` y sus auxiliares. Las propiedades indirectas, los átomos, las pilas y los módulos aún requieren asignaciones dinámicas. La lista de locales identifica registros por función y carece de intervalos léxicos por PC. El ratchet de Core se mantiene independiente de las exclusiones de Nano.
