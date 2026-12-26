# ADR-0056: compartir algoritmos de secuencias y medir la biblioteca por perfil

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5
- **Especificación v4.0:** §§21–23

## Contexto

La base de ADR-0053 aprobaba 16 409 casos ampliados. El orden de las claves
dependía de la inserción incluso para índices. Algunos métodos omitían los
accesores o confundían un hueco con un valor explícito `undefined`. La falta de
métodos también podía aprobar por accidente pruebas que esperaban un TypeError.
Nano requiere algoritmos esenciales sin instalar los constructores modernos.

## Opciones consideradas

### A. Duplicar los algoritmos por tipo de receptor

Simplifica el acceso a los datos contiguos. Duplica las reglas de coerción,
iteración, ordenación y propagación de errores.

### B. Compartir las operaciones y validar el receptor a la entrada

Permite distinguir presencia y lectura, aplicar límites de ejecución y conservar
las raíces durante callbacks. Añade comprobaciones en las rutas genéricas.

### C. Mantener el subconjunto anterior

Ahorra espacio de arranque y mantiene las discrepancias de enumeración y los
falsos positivos de métodos ausentes.

## Decisión

Se adopta B y se descartan A y C. ECMA-262 §§10.1.6, 10.1.11 y 20.1 guían
el orden de índices, cadenas y símbolos y las dos etapas de definición de
propiedades. Los índices de un array pueden tener descriptores propios.
La representación dispersa conserva los elementos cuyo valor es `undefined`.

Nano, Core y Full incorporan `Error.cause`, el formateo de errores, métodos
genéricos y de copia de Array, alias de trim y comparación UTF-16 determinista.
Core y Full añaden `matchAll`, `AggregateError` con rechazo de `Promise.any`,
la jerarquía `%TypedArray%`, sus fábricas, iteradores y métodos comunes.
La ordenación estable distingue ceros con signo y coloca NaN al final en la
ruta numérica. Se añade `Symbol.species` al estado moderno para las fábricas.

Para conservar el arranque con 64 KiB, cada función guarda sus capturas en un
slice de longitud fija. El arranque busca nombres nativos repetidos entre las
cadenas planas. Esto añade búsquedas lineales al registrar la biblioteca y evita
una tabla permanente adicional.

## Evidencia

Árbol local sobre `290eead1dec497240645103c516f4c9b34696acb`, Linux x86_64,
Ryzen 7 7730U, rustc 1.97.1. Los resultados locales están en
`benchmarks/results/adr56/`. Los tamaños son recuentos deterministas de bytes.
El parche local `source.patch` de esta fase tiene SHA-256
`14463b862e22d86343d21a20b39721d016938429854773b5b9bd874b7f84f921`.
La comparativa de tiempos de ADR-0055 corresponde al árbol anterior a esta
ampliación y no mide su coste de ejecución.

| Magnitud en bytes | ADR-0055 | ADR-0056 |
|---|---:|---:|
| Heap contabilizado al arrancar Core | 62925 | 63876 |
| Heap contabilizado al arrancar Nano | 26850 | 26696 |
| VmContext con feature nano | 952 | 960 |
| VmContext con nano,full,fixed-handles | 1040 | 1048 |
| Ejemplo Nano release | 1133832 | 1161984 |
| CLI release compilado con lab y runner | 2642080 | 2693224 |

Para la columna anterior se reconstruyó el parche de ADR-0055 y se copió el
test de medición de arranque. El ejemplo se construye por separado, sin
features predeterminadas. El recuento de heap excluye reservas indirectas.

```sh
cargo test -p negu-engine --features nano --test profiles -- --nocapture
cargo test -p negu-engine --features nano,full,fixed-handles --test profiles -- --nocapture
cargo build --release -p negu-engine --no-default-features --features nano --example nano
cargo build --release -p negu-cli -p negu-lab -p negu-test262
stat -c '%n %s' target/release/examples/nano target/release/negu
target/release/negu-test262 run --profile nano
target/release/negu-test262 run
target/release/negu-test262 run --expanded --write-passlist conformance/regression_passlist.txt
target/release/negu-test262 run --check-passlist conformance/regression_passlist.txt
target/release/negu-test262 run --dirs-key dirs_aggregate
cargo build --release -p negu-test262 --features negu-engine/full --target-dir target/test262-full
target/test262-full/release/negu-test262 run --expanded --write-passlist /tmp/full56
cmp /tmp/full56 conformance/regression_passlist.txt
```

Se verificaron las cinco puertas de AGENTS.md §6, wasm32 en cinco modalidades,
aislamiento de Nano, tamaño de ObjectKind (máximo 16 B), estrés de GC y AOT
con LLVM y Cranelift. El corpus de 66 casos produjo 2191 bytes idénticos en
QuickJS-ng v0.19.0, el intérprete y la compilación nativa con fallback.
El workspace raíz conserva cero dependencias externas y los dos módulos ABI
siguen siendo los únicos que contienen código unsafe.

### Test262 por perfil

Revisión `3bdf15a6e251`. La tasa cuenta aprobadas sobre ejecutadas y excluye
omisiones. La serie de 17 directorios es un subconjunto de los 31 ampliados.
Las listas ampliadas de Core y Full se comparan byte a byte. El directorio
adicional `built-ins/AggregateError` dio 18 aprobadas y 7 fallidas en Core y se
mide por separado para mantener la serie histórica.

#### Nano, 17 directorios (69.1%)

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 2181 | 559 | 354 | 0 |
| `built-ins/Boolean` | 39 | 7 | 5 | 0 |
| `built-ins/Error` | 34 | 38 | 21 | 0 |
| `built-ins/Function` | 192 | 220 | 97 | 0 |
| `built-ins/JSON` | 43 | 85 | 38 | 0 |
| `built-ins/Math` | 211 | 76 | 40 | 0 |
| `built-ins/Number` | 226 | 87 | 27 | 0 |
| `built-ins/Object` | 2585 | 632 | 198 | 0 |
| `built-ins/String` | 659 | 310 | 269 | 0 |
| `language/block-scope` | 46 | 48 | 51 | 0 |
| `language/comments` | 39 | 11 | 2 | 0 |
| `language/expressions` | 2681 | 1360 | 7200 | 0 |
| `language/function-code` | 179 | 38 | 0 | 0 |
| `language/identifiers` | 135 | 73 | 60 | 0 |
| `language/literals` | 185 | 95 | 256 | 0 |
| `language/statements` | 1674 | 1354 | 6429 | 0 |
| `language/types` | 99 | 10 | 4 | 0 |
| **Total** | **11208** | **5003** | **15051** | **0** |

#### Core, 17 directorios (56.6%)

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 2309 | 785 | 0 | 0 |
| `built-ins/Boolean` | 44 | 7 | 0 | 0 |
| `built-ins/Error` | 48 | 45 | 0 | 0 |
| `built-ins/Function` | 313 | 196 | 0 | 0 |
| `built-ins/JSON` | 75 | 91 | 0 | 0 |
| `built-ins/Math` | 211 | 116 | 0 | 0 |
| `built-ins/Number` | 237 | 103 | 0 | 0 |
| `built-ins/Object` | 2804 | 611 | 0 | 0 |
| `built-ins/String` | 817 | 421 | 0 | 0 |
| `language/block-scope` | 46 | 99 | 0 | 0 |
| `language/comments` | 41 | 11 | 0 | 0 |
| `language/expressions` | 5050 | 5166 | 1025 | 0 |
| `language/function-code` | 207 | 10 | 0 | 0 |
| `language/identifiers` | 150 | 118 | 0 | 0 |
| `language/literals` | 247 | 289 | 0 | 0 |
| `language/statements` | 4405 | 5026 | 26 | 0 |
| `language/types` | 100 | 13 | 0 | 0 |
| **Total** | **17104** | **13107** | **1051** | **0** |

#### Core y Full, 31 directorios (52.3%)

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 2309 | 785 | 0 | 0 |
| `built-ins/ArrayBuffer` | 48 | 174 | 0 | 0 |
| `built-ins/BigInt` | 28 | 49 | 0 | 0 |
| `built-ins/Boolean` | 44 | 7 | 0 | 0 |
| `built-ins/DataView` | 200 | 360 | 0 | 0 |
| `built-ins/Date` | 368 | 246 | 0 | 0 |
| `built-ins/Error` | 48 | 45 | 0 | 0 |
| `built-ins/Function` | 313 | 196 | 0 | 0 |
| `built-ins/JSON` | 75 | 91 | 0 | 0 |
| `built-ins/Map` | 102 | 105 | 0 | 0 |
| `built-ins/Math` | 211 | 116 | 0 | 0 |
| `built-ins/Number` | 237 | 103 | 0 | 0 |
| `built-ins/Object` | 2804 | 611 | 0 | 0 |
| `built-ins/Promise` | 198 | 538 | 0 | 0 |
| `built-ins/Proxy` | 107 | 203 | 1 | 0 |
| `built-ins/Reflect` | 76 | 77 | 0 | 0 |
| `built-ins/RegExp` | 405 | 1492 | 0 | 0 |
| `built-ins/Set` | 178 | 206 | 0 | 0 |
| `built-ins/String` | 817 | 421 | 0 | 0 |
| `built-ins/Symbol` | 27 | 71 | 0 | 0 |
| `built-ins/TypedArray` | 512 | 941 | 0 | 0 |
| `built-ins/WeakMap` | 50 | 91 | 0 | 0 |
| `built-ins/WeakSet` | 31 | 54 | 0 | 0 |
| `language/block-scope` | 46 | 99 | 0 | 0 |
| `language/comments` | 41 | 11 | 0 | 0 |
| `language/expressions` | 5050 | 5166 | 1025 | 0 |
| `language/function-code` | 207 | 10 | 0 | 0 |
| `language/identifiers` | 150 | 118 | 0 | 0 |
| `language/literals` | 247 | 289 | 0 | 0 |
| `language/statements` | 4405 | 5026 | 26 | 0 |
| `language/types` | 100 | 13 | 0 | 0 |
| **Total** | **19434** | **17714** | **1052** | **0** |

Frente a ADR-0054, Nano añade 2316 aprobadas netas. Frente a ADR-0053,
Core añade 2553 en la base. En la ampliada se conservan 16406
casos anteriores y se suman 3028 nuevos. La lista regenerada
aprueba 19434/19434 en una segunda ejecución.

### Auditoría de la lista anterior

Tres pruebas de `built-ins/TypedArray/prototype/copyWithin/` dejan de contar
como aprobadas. Siguen ejecutándose como fallos en la suite ampliada.

- `coerced-values-end-detached-prototype.js`
- `coerced-values-end-detached.js`
- `coerced-values-start-detached.js`

En la versión anterior `assert.throws(TypeError, ...)` se cumplía antes de
coercionar el argumento. La siguiente sonda en ambos CLI produjo
`TypeError` y `undefined false` con ADR-0055 y `function true` con ADR-0056.

```js
var view = new Float64Array(4), called = false;
try {
    view.copyWithin(0, 1, {valueOf() { called = true; return 3; }});
} catch (e) { print(e.name); }
print(typeof view.copyWithin, called);
```

Al ejecutar los originales ahora se alcanza `$DETACHBUFFER`. El host carece de
`$262.detachArrayBuffer` y el arnés no obtiene el TypeError por desconexión
que exige la prueba. Se descarta simular ese error o modificar las exclusiones.

## Consecuencias

El orden de índices cambia la salida observable de JSON y de la enumeración.
La biblioteca crece y el espacio disponible sobre un límite de 64 KiB en Core
es reducido. Faltan la desconexión de buffers, casos de objetos exóticos,
especies personalizadas y conformidad completa de expresiones regulares.
El orden UTF-16 de `localeCompare` prescinde de datos regionales. El formato
.nbc y la ABI C permanecen intactos. Performance sigue reservado.

El compilador conserva la coerción previa de `++` y `--`. La sonda
`function f(){let x=1n; x++; return x;} f();` produce TypeError con el
bytecode actual. El soporte de ToNumeric para ese caso queda pendiente.
