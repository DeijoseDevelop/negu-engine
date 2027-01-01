# ADR-0127: Contrato de interoperabilidad nativa ABI C 1.3 y SDKs tipados

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1, PM1.4–PM1.10
- **Especificación v4.0:** §§2, 7, 16–17, 20–23 y 25

## Contexto

La [ABI C 1.2.0](../../crates/negu-ffi/include/negu.h) permite ejecutar
programas, registrar callbacks, enraizar valores y compartir módulos, pero no
leer una propiedad arbitraria de un objeto entregado a C/C++/Kotlin. El SDK
Android formatea argumentos como texto y el SDK C++ comparte la limitación.
El [plan de portabilidad](../planes/plan-maestro-negu-portabilidad.md) exige
que el mismo `.nbc` intercambie objetos anidados, arrays, buffers y funciones
con C11, C++17 y Kotlin sin serializar a JSON ni interpolar JavaScript, y que
esa ampliación sea aditiva sobre 1.0–1.2, respete el GC, la afinidad de hilo y
las reglas de `unsafe` de `AGENTS.md`.

Las restricciones decisivas son: `NeguValue` mide 64 bits y no identifica por
sí solo contexto ni vigencia; el GC es mark-and-sweep sobre handles y no puede
ejecutar callbacks del host durante el barrido; los objetos del host tienen
datos nativos opacos que deben liberarse exactamente una vez; la ABI debe
seguir siendo consumible desde C11, C++17 y JNI sin añadir dependencias
externas al núcleo; los clientes 1.0/1.1/1.2 deben seguir enlazando y
ejecutándose.

## Opciones consideradas

### Opción A: ampliar la ABI C con símbolos y estructuras versionadas (elegida)

- Un único contrato binario para todos los lenguajes; símbolos nuevos y
  estructuras con `struct_size`, sin tocar firmas ni layouts existentes.
- El cruce es directo y explícito: cada operación define hilo, propiedad de
  argumentos, reentrada, asignaciones y errores. El GC puede integrarse en la
  VM con un `ObjectKind::HostObject` y referencias persistentes con generación.
- Compromisos: más superficie de cabecera, un registro de contextos vivos y
  una cola de liberaciones del host en la VM; la versión sube a 1.3.0.

### Opción B: resolver las operaciones con auxiliares JS

- Se compila o preenlaza un auxiliar (`__negu_get`, `__negu_call`, etc.) y se
  invoca con `negu_call`; no se amplía la ABI.
- Una imagen precompilada sirve también para `runtime` y puede conservar
  la identidad del valor sin usar JSON. Obliga a distribuir el auxiliar y a
  establecer convenciones adicionales para los diagnósticos y los préstamos.
  En el [ensayo de coste](../planes/informe-interoperabilidad-1.3.md#7-tamaño-y-coste)
  las medianas cambian de orden según se mida una lectura simple o anidada.
  Se mantiene el auxiliar para comparar resultados y costes. El contrato
  público usa operaciones C con tipos y estados explícitos.

### Opción C: interfaz C++ externa o adaptador JSI

- Exponer una API C++ nativa (o JSI) fuera de la ABI C y adaptar cada lenguaje
  a ella.
- Compromisos: acopla el motor a un lenguaje/host, complica `no_std`, ABI y
  empaquetado; JSI solo tiene sentido con un consumidor concreto. Se descarta
  como contrato general; un adaptador JSI opcional, fuera del núcleo y sin
  condicionar la ABI ni el AAR, queda evaluado y aplazado.

### Opción D: posponer la interoperabilidad

- Mantener 1.2 y seguir con callbacks que formatean texto.
- Los callbacks de texto pierden la identidad del objeto. La interfaz actual
  carece de operaciones directas para escribir rangos binarios y deja sin
  resolver el criterio común de PM1.9 y PM1.10.

## Decisión

Se adopta **A** y se congela el alcance de la versión candidata **1.3.0**:

1. **Símbolos aditivos y detección:** se conservan todos los símbolos, firmas
   y layouts 1.0–1.2. Se añaden:
   - objetos/propiedades: `negu_object_new/get/set/has/has_own/delete/keys`,
     `negu_object_get_prototype/set_prototype`,
     `negu_property_id_new` y `negu_object_{get,set,has,delete}_id`;
   - arrays: `negu_array_new/length/get/set/push`;
   - funciones/referencias: `negu_function_new`, `negu_value_is_callable`,
     `negu_call_method`, `negu_construct`, `negu_ref_new/get/free`;
   - buffers: `negu_arraybuffer_new/size/read/write`,
     `negu_typedarray_info`;
   - host: `negu_host_object_new/get_data/type`;
   - estados `17–24` y categorías de error `10–15` al final de los enums;
   - `NeguRef`, `NeguPropertyId`, `NeguTypedArrayKind`, `NeguTypedArrayInfo`
     y `NeguHostObjectOps`.
   La versión se detecta con `negu_abi_version()` y las capacidades con
   `negu_compiled_capabilities()`/`negu_context_capabilities()`; una sonda
   dinámica debe resolver con `dlsym` solo tras comprobar la versión.
2. **Claves y presencia:** las claves son `NeguValue` de cadena o símbolo; las
   cadenas UTF-8 llevan longitud explícita y admiten NUL. Un objeto ordinario distingue una
   propiedad ausente (`NEGU_ERR_NOT_FOUND`) de un valor `undefined`. En un
   proxy se ejecuta solo `get`, incluso si devuelve `undefined`. Consultar
   `has` es una segunda operación observable que decide el consumidor. `negu_object_keys` acepta flags de prototipo, no
   enumerables y símbolos con orden ECMAScript y deduplicación.
3. **Propiedad y vida:** `NeguValue` es un préstamo del contexto; no enraíza ni
   infiere contexto. Cada operación que asigna o ejecuta JS abre un ámbito de
   raíces y valida los argumentos. `NeguRef` lleva `context_id`, `slot` y
   `generation`; liberar incrementa la generación y reutilizar la ranura la
   cambia. Una dirección de memoria puede repetirse tras liberar el contexto.
   Se conserva la firma C con un token opaco monotónico que nunca se
   desreferencia. Si se agota el espacio de identificadores se rechaza el alta.
   El hilo dueño mantiene la tabla y adquiere un `Rc` por operación antes de
   ejecutar JS. El índice global solo distingue tokens de otro hilo y tokens
   retirados. No mantiene bloqueos durante los callbacks. Así el rechazo distingue `CONTEXT_DESTROYED`,
   `CONTEXT_MISMATCH` y `STALE_REFERENCE`. `NeguPropertyId` queda ligado al
   `context_id` y no se libera (los átomos viven con el contexto).
4. **Semántica:** accesores, proxies, receptores, escrituras rechazadas y
   excepciones usan las rutas de la VM T0/T1. Un getter/setter/trampa que
   lanza devuelve `NEGU_ERR_EXCEPTION` con la causa original. Un rechazo de
   escritura devuelve `NEGU_ERR_WRITE_REJECTED`. `Heap::set_prototype` rechaza
   ciclos con `GcError::InvalidPrototype` (también en JS).
5. **HostObjects:** se añade `ObjectKind::HostObject(Box<HostObjectData>)` con
   `type_id`, `token`, `data`, `callable` y `constructable`; las operaciones
   viven en `VmContext.host_objects`. El GC encola tokens liberados en
   `Heap.pending_host_releases` y no ejecuta callbacks durante el barrido. El
   hilo propietario drena y ejecuta cada finalizador una vez al recolectar, al
   cerrar el contexto o ante fallo de construcción; `negu_register_native`
   conserva su finalizador de contexto. Las referencias persistentes son
   raíces fuertes: un ciclo host↔JS se resuelve liberando la referencia o al
   cerrar el contexto (no se introducen referencias débiles de host).
6. **Buffers:** copia acotada con comprobación de desbordamiento de
   `offset+len`; `NeguTypedArrayInfo` reporta tipo, desplazamiento, longitud de
   bytes y elementos, buffer y `detached=false`. El motor 1.3 no expone
   `detach`/redimensión ni copia cero/memoria compartida; se difieren a otra
   ADR que defina sincronización, invalidación y liberación.
7. **SDKs:** C++17 añade `String`, `Array`, `Object`, `Function`,
   `ArrayBuffer`, `TypedArray`, `HostObject`, `HostFunction`, `PropertyId`,
   `RootScope` y `Persistent`, manteniendo `Value` como copia ligera no
   propietaria. Los wrappers de C++ retienen el token de la ABI para que
   mover `Context` preserve las raíces y referencias de su ámbito. Kotlin añade la ruta tipada en `NeguSession` con `WireValue`
   interna, referencias ligadas a sesión/generación, préstamos síncronos en
   callbacks y tipos explícitos para `undefined`, `null`, booleanos, números,
   texto, `Symbol` y `BigInt`; `NeguHostObject` envuelve objetos del host con operaciones nativas. Python y Go
   mantienen su API 1.2.

## Evidencia

- **Contrato y corpus:** [informe PM1.4–PM1.10](../planes/informe-interoperabilidad-1.3.md)
  y [registro portable](../../platforms/tests/portable/README.md). El corpus
  incorpora `interop.nbc` y `edges.nbc` (hash en
  [`SHA256SUMS`](../../platforms/tests/portable/SHA256SUMS)) y la referencia JS
  ejecutable `interop_reference.js`.
- **C11/C++17:** `interop.c` y `cpp_interop.cpp` pasan en T0 y T1 con
  `runtime` y `compiler`, y con enlace dinámico y estático fuera del árbol;
  ejemplos equivalentes `sdk/c/examples/interop.c` y
  `sdk/cpp/examples/interop.cpp` imprimen 42. El cierre y la reentrada con GC se
  comprobaron con `hostCollect` y finalizadores contados.
- **Compatibilidad:** `c_abi.c`, `legacy_abi_client.c` (1.0/1.1) y
  `legacy_abi_1_2_client.c` (cabecera congelada 1.2) enlazan con la candidata;
  `probe.c` rechaza una biblioteca real 1.2 sin resolver símbolos 1.3 y acepta
  las dos variantes 1.3. Los 87 símbolos `NEGU_API` coinciden con `nm -D`.
  Python (`4/4`) y Go (`2/2`) siguen en verde.
- **Regresiones reproducidas.** Un token retirado fue aceptado al reciclar una
  dirección. La lectura de un proxy cuyo `get` devuelve `undefined` invocó
  indebidamente `has`. Un `Persistent` dejó de liberar la raíz al mover el
  contexto. Cubren estos casos las pruebas [FFI](../../crates/negu-ffi/tests/ffi_integration.rs)
  y [C++17](../../sdk/cpp/tests/cpp_sdk_test.cpp). También se verifica el rechazo
  de `push` en arrays con longitud de solo lectura desde JS y desde C.
- **Mediciones.** El [informe](../planes/informe-interoperabilidad-1.3.md)
  documenta tamaños, protocolo y dispersión de las 30 muestras por operación.
  Se separa el coste de las llamadas C de las pruebas funcionales de Android.
- **Calidad:** `cargo fmt --all --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo test --workspace`, `cargo check
  -p negu-engine --no-default-features --target wasm32-unknown-unknown` y
  `cargo build --workspace` en verde; 7/7 pruebas de integración FFI con `compiler` (4/4 en `runtime`), 4/4 CTest por variante y `87` símbolos `NEGU_API` coincidentes.

## Consecuencias

- Los hosts C11/C++17/Kotlin pueden intercambiar objetos, arrays, buffers,
  funciones y objetos del host sin JSON ni JavaScript generado, con errores
  diferenciados y liberación determinista; el coste es una ABI más amplia y
  más estado por contexto (tabla de referencias, registro de host objects,
  cola de liberaciones).
- El GC no ejecuta callbacks durante el barrido; los adaptadores deben drenar
  los finalizadores en el hilo propietario y respetar el orden
  contexto→referencias→finalizadores. El `unsafe` sigue aislado en
  `crates/negu-ffi/src/abi.rs`.
- El tamaño de `libnegu` aumenta; no se activa JIT/AOT en Core/Nano/Full ni se
  altera `.nbc`. Las funciones 1.3 son opcionales en el sentido de detección,
  pero un cliente que las use necesita una biblioteca 1.3.
- Quedan aplazadas las capacidades de PM1 general (reloj/aleatoriedad,
  perfiles Nano seleccionables, resolutor de módulos/depuración), copia
  cero/shared/detach y JSI. Se conserva
  la compatibilidad de Python/Go y la línea base 1.0–1.2.
