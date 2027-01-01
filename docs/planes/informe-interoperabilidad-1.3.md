# Interoperabilidad nativa de Negu 1.3.0

[Plan de portabilidad](plan-maestro-negu-portabilidad.md) · [ADR-0127](../adr/0127-interoperabilidad-nativa-abi-1-3.md) · [Cabecera C](../../crates/negu-ffi/include/negu.h)

El candidato amplía la ABI de `2553085` de 53 a 87 funciones. Conserva las
firmas y estructuras de 1.0–1.2, `NeguValue` de ocho bytes y el formato de
bytecode. Una aplicación puede leer y modificar un objeto, pasar una vista
binaria y llamar a una función con su receptor original sin convertir el
objeto a JSON. El acceso a datos binarios copia rangos delimitados.

## 1. Contrato y migración

1. Comprueba la versión mayor y menor con `negu_abi_version()` antes de
   resolver funciones opcionales. La [sonda dinámica](../../platforms/tests/portable/probe.c)
   ilustra el orden. Un ejecutable con referencias de enlace directas a 1.3
   necesita la biblioteca correspondiente desde su carga.
2. Abre el contexto en su hilo propietario. El valor de `NeguContext *` es un
   token opaco. Úsalo solo con la biblioteca que lo creó y nunca lo serialices.
   El registro del hilo conserva el contexto durante cada llamada, incluida la
   reentrada. La tabla global permite distinguir el hilo incorrecto (2) del
   contexto retirado (21) sin acceder a su memoria.
3. Distingue valores prestados y raíces. El bit de tipo de un `NeguValue` no
   demuestra su procedencia ni su vigencia. No intercambies valores del heap
   entre contextos. Abre un ámbito de raíces, añade valores antes de asignar
   o reentrar y cierra los ámbitos en orden inverso. Para conservar una
   referencia entre llamadas usa `negu_ref_new/get/free`. El contexto, la
   ranura y la generación distinguen una referencia de otro contexto (19)
   de una retirada (20).
4. Consulta los estados y `negu_context_last_error_info` antes de otra
   operación. Inicializa `struct_size` cuando corresponda y devuelve los buffers
   de diagnóstico con `negu_free_buffer`. Una excepción JS (5) y una escritura
   rechazada (23) requieren tratamientos diferentes.
5. Interrumpe desde el controlador si hace falta. En el hilo dueño deja
   retornar las llamadas, suelta las referencias y retira los programas antes
   de cerrar. Una liberación reentrante devuelve el estado 14. Los objetos
   del host finalizan fuera del barrido del GC. Las referencias persistentes
   son fuertes y un ciclo host–JS requiere liberación explícita o cierre.

## 2. Comportamiento por operación

| Operación | Contrato y prueba |
| --- | --- |
| Lectura | En objetos ordinarios, ausencia (17), `undefined` y `null` son distintos. En un proxy, `get` que devuelve `undefined` se respeta incluso si `has` lanza. Para conocer la presencia hay que solicitarla. |
| Propiedades | Claves de cadena con longitud explícita o símbolos. Los identificadores internados `NeguPropertyId` pertenecen a su contexto. Se verifican NUL, emoji, atributos, getters, setters, propiedades heredadas y ciclos de prototipo. |
| Arrays | `negu_array_get` informa presencia para distinguir huecos. Una longitud de solo lectura bloquea la ampliación desde C y desde JS. |
| Métodos | Se conserva `this`. Se distinguen constructor inválido (22) y método no invocable (24). Una función retenida sigue funcionando tras GC. |
| Bytes | `negu_typedarray_info` devuelve clase, desplazamiento, longitudes, tamaño de elemento y buffer. Se ensayan vistas vacías, parciales y solapadas. El estado 18 indica un rango incorrecto. |
| Objetos del host | `NeguHostObjectOps` proporciona lectura, escritura, presencia, borrado y claves. Se valida el tipo antes de recuperar datos opacos. El finalizador de cada recurso transferido se ejecuta una vez, incluido el fallo parcial de creación con operaciones válidas. |
| C++17 | Los wrappers conservan la identidad nativa al mover `Context`. `RootScope` protege temporales y `Persistent` permite conservar valores. Ninguno extiende la vida del contexto. |

## 3. Prueba común y compatibilidad

El [programa común](../../platforms/tests/portable/interop.js) entrega un
objeto con un contador, un array, varias vistas sobre 24 bytes y una función.
El consumidor cambia el contador a 41, añade 40 al array, escribe tres bytes
y llama a `bump(1)` con el receptor original tras GC. Se exige 42 y
`selfCheck() == 1`, incluida la integridad de los bytes externos a la vista.
La [referencia JS](../../platforms/tests/portable/interop_reference.js)
describe la misma secuencia. El [segundo programa](../../platforms/tests/portable/edges.js)
cubre excepciones, proxies, reentrada y tipos.

En Linux x86-64, los clientes externos [C11](../../platforms/tests/portable/interop.c)
y [C++17](../../platforms/tests/portable/cpp_interop.cpp) se ejecutan en T0 y T1,
con `runtime` y `compiler` y enlace dinámico y estático. El
[registro](../../platforms/tests/portable/README.md) incluye hashes de los
artefactos, 4/4 CTest por variante, 4/4 pruebas FFI sin compilador y 7/7 con
compilador. Los clientes históricos 1.0, 1.1 y 1.2 funcionan contra 1.3.
La sonda descarta bibliotecas 1.1 y 1.2 antes de intentar resolver la nueva
superficie. Los símbolos extraídos con `nm -D` coinciden con los de la cabecera.

## 4. Capacidades por lenguaje

| Superficie | C11 | C++17 | Kotlin | Python y Go |
| --- | --- | --- | --- | --- |
| Ejecución, cola de trabajos y cancelación | Sí | Sí | Sí | Sí |
| Propiedades, prototipos y arrays | Sí | Sí | Sí | Pendiente |
| Claves internadas reutilizables | Sí | Sí | Claves de cadena o símbolo | Pendiente |
| Métodos y construcción | Sí | Sí | Sí | Pendiente |
| Referencias propias | `NeguRef` | `Persistent` | `NeguReference` | Pendiente |
| Copia de rangos y vistas | Buffer y metadatos | Buffer y vista | `NeguArrayBuffer` | Pendiente |
| Objetos del host | Operaciones C | `HostObject` | Propiedades de nombre fijo | Pendiente |

Las [guías de los SDK](../../sdk/README.md) incluyen ejemplos y contratos de
vida útil. Python y Go conservan su API previa. La publicación de un adaptador
JSI, los perfiles opcionales desde C, reloj y aleatoriedad, un resolutor de
módulos, buffers separables o compartidos y acceso sin copia requieren otras
decisiones. Esta campaña no certifica el rendimiento en teléfonos.

## 5. Android

La [guía de Kotlin](../../sdk/android/README.md) explica la diferencia entre
una referencia propia y el argumento prestado de un callback. En el callback
se permite leer, escribir o promover el préstamo en su hilo. El registro JNI
recicla ranuras con generación nueva y transporta texto UTF-8 con longitud.
Consulta la [campaña por APK](../../platforms/portable.md) para el alcance
de la instrumentación y la aplicación minificada.

## 6. Reproducción

Linux Mint 27 x86-64, AMD Ryzen 7 7730U, Rust 1.97.1, GCC/G++ 15.2.0 y glibc
2.43. Un trabajador por carga, 75 % de un núcleo, nice 15, 2 GiB de presión,
3 GiB de máximo y cero swap. Compilación Cargo `release` con desenrollado.
Ejecutar desde la raíz con el historial de las bibliotecas anteriores.

```sh
scripts/limit-load.sh platforms/tests/portable/linux.sh
out="$PWD/target/portable/desktop/compiler"
dir=benchmarks/results/pm1-3-interop/verified
mkdir -p "$dir"
cc -std=c11 -Icrates/negu-ffi/include platforms/tests/portable/interop_bench.c \
    -L"$out/release" -Wl,-rpath,"$out/release" -lnegu -lm -o "$out/interop_bench"
scripts/limit-load.sh "$out/interop_bench" "$PWD/target/portable/fixtures" > "$dir/samples.csv"
python3 platforms/tests/portable/interop_bench_stats.py < "$dir/samples.csv" > "$dir/summary.csv"
```

## 7. Tamaño y coste

El tamaño corresponde a los archivos de Linux antes del empaquetado. El
archivo estático incluye objetos que el enlazador puede descartar.

| Variante | Biblioteca dinámica (B) | Biblioteca estática (B) |
| --- | ---: | ---: |
| Runtime 1.2, base `2553085` | 2 107 600 | 29 789 732 |
| Runtime 1.3 | 2 318 320 | 30 797 528 |
| Compiler 1.3 | 3 142 928 | 34 602 492 |

El incremento de Runtime es 210 720 B para la biblioteca dinámica y
1 007 796 B para la estática. El ensayo de operaciones utiliza Compiler para
instalar las funciones JS auxiliares. Las muestras se conservan fuera de Git.

En una ejecución sobre la base `2553085` con los cambios de ADR-0127,
el incremento de heap comunicado por el motor al crear el array de 1 000
elementos fue de 8 112 B. Esta cifra excluye el resto del proceso.

Cada fila resume 30 muestras en ns por operación. MAD es la mediana de las
desviaciones absolutas respecto a la mediana. Con este tamaño muestral,
p99 coincide con el máximo. Los sufijos numéricos de las copias indican bytes.
Los valores describen la ejecución local y no prueban superioridad estadística.

| Operación | Mediana | MAD | p95 | p99 |
| --- | ---: | ---: | ---: | ---: |
| `array_get_direct` | 69,95 | 0,47 | 71,06 | 71,17 |
| `array_get_helper` | 102,28 | 1,56 | 109,68 | 110,94 |
| `buffer_read_1` | 36,76 | 1,84 | 51,96 | 558,37 |
| `buffer_read_1024` | 41,54 | 0,25 | 43,02 | 43,11 |
| `buffer_read_4096` | 65,37 | 0,28 | 69,22 | 70,23 |
| `buffer_read_64` | 33,21 | 0,23 | 38,77 | 544,11 |
| `buffer_read_65536` | 1098,73 | 6,02 | 1197,98 | 1261,22 |
| `buffer_write_1` | 39,38 | 2,14 | 47,39 | 529,07 |
| `buffer_write_1024` | 43,15 | 0,38 | 44,69 | 44,85 |
| `buffer_write_4096` | 66,71 | 0,10 | 70,57 | 72,37 |
| `buffer_write_64` | 33,94 | 0,59 | 34,89 | 35,02 |
| `buffer_write_65536` | 1077,69 | 5,40 | 1141,62 | 1162,61 |
| `call_method_direct` | 271,25 | 8,43 | 285,79 | 5182,56 |
| `call_method_helper` | 204,93 | 1,31 | 207,84 | 209,13 |
| `call_ref_function` | 195,78 | 2,54 | 199,34 | 199,71 |
| `get_nested_helper` | 97,72 | 1,88 | 125,98 | 144,15 |
| `get_nested_property_id` | 119,68 | 2,93 | 172,78 | 221,58 |
| `get_nested_string` | 195,66 | 2,37 | 323,81 | 4298,35 |
| `get_one_helper` | 91,17 | 1,24 | 120,11 | 126,74 |
| `get_one_property_id` | 58,00 | 0,66 | 59,37 | 71,80 |
| `get_one_string` | 92,93 | 1,20 | 102,86 | 107,07 |
| `ref_get` | 25,44 | 0,01 | 28,50 | 29,12 |
| `set_nested_helper` | 124,12 | 0,75 | 126,19 | 126,25 |
| `set_nested_property_id` | 123,00 | 1,12 | 211,46 | 5422,45 |

SHA-256 de `samples.csv` en esta ejecución, `ccf4825ed40496fff2d75c3d1a3436d02f3a1967dc2b3ee4802ee1443b6fa895`.
