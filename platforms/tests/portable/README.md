# Registro de compatibilidad PM0 y PM1 · Linux x86-64

El 31 de diciembre de 2026 se ensayó el candidato sobre la base `2553085`
(ABI C 1.3.0, aditiva sobre 1.2.0) en Linux Mint 27, glibc 2.43,
Rust 1.97.1, GCC/G++ 15.2.0 y GNU ld 2.46. El candidato Core T1 cubre
PM0 y PM1.4–PM1.10: objetos, propiedades, arrays, funciones, referencias
persistentes, `ArrayBuffer`/`TypedArray`, objetos del host, SDK C++17 y ruta
tipada Kotlin. La versión GLIBC máxima referenciada en los objetos compartidos
es 2.34; falta ejecutar en la distribución mínima declarada para prometer ese
piso.

## Reproducción

Desde la raíz, con historial que contiene `29c668e82c7d847160fcac9f54176937d4fabac8`
(1.1), `2553085` (1.2), CMake, binutils y shasum, ejecutar una carga a la vez:

```sh
scripts/limit-load.sh platforms/tests/portable/linux.sh
```

El script genera las imágenes una vez, compara los hashes de las 16 imágenes
del corpus, construye las bibliotecas históricas 1.1 y 1.2 en árboles
temporales, verifica la sonda dinámica contra 1.1, 1.2 y la candidata, y
ejecuta por variante (`runtime` y `compiler`) los consumidores C11/C++17, los
ejemplos C11/C++17, las pruebas CTest (dinámica y estática), los clientes
heredados 1.0/1.1/1.2 y las pruebas de integración Rust. Se usa Cargo release
con desenrollado, un trabajador, 75 % de un núcleo, nice 15, presión de 2 GiB,
máximo 3 GiB y cero swap. Los inventarios, árboles de features, hashes y
símbolos quedan en `target/portable/desktop/{runtime,compiler}/`.

| Paquete | SHA-256 de libnegu.so | SHA-256 de libnegu.a |
| --- | --- | --- |
| runtime | `7180270e4c8edd25716b87049592d07af71406d47f8e2e0174992842a3d8c271` | `caef9f228571ff14d638296458d57a3f005a9e63603d69a1556b6c3526e4bdcc` |
| compiler | `77f8cdf322d38873bda576826a6614628ace0d12d047ff9366541568e71744b6` | `dcb305a7d433e249ed2201baf4cee6635d9f533d7281efe507cbf656884f7de7` |

## Corpus y resultados esperados

Cada destino consume los mismos archivos de `target/portable/fixtures/`,
verificados contra [SHA256SUMS](SHA256SUMS). Las referencias `.nbc` se generan
con el constructor congelado de
[verifier_fuzz](../../../crates/negu-bytecode/tests/verifier_fuzz.rs).

| Entrada | Comprobación |
| --- | --- |
| control | Truncar un byte y exigir error de verificación. Cargar la original, registrar hostValue con GC reentrante, instalar e invocar. Obtener 21 y 42, luego 21 tras recrear. Texto UTF-8 `41 00 f0 9f 98 80`. Antes de drenar, settled vale 0 y hay trabajos. Después vale 21 y la cola está vacía. Tras retirar y reinstalar, el identificador anterior sigue inválido. |
| v10, v11, v12, v13, v20, corrupt, number, modern | Imágenes de compatibilidad y casos de versión/sección; verificación de 42 y rechazo de futuras/corruptas. |
| exception, eval, function | Excepción estructurada; compilación/ejecución y rechazo sin compilador. |
| session (Android), interrupt | Callbacks Kotlin, NUL/emoji, generaciones; hilo incorrecto, interrupción y cierre en propietario. |
| interop | `interop.nbc` entrega `surface` con `nested`, `list`, `buffer`, `view`, `overlap`, `empty` y `bump`. C11/C++17 leen/modifican propiedades, añaden al array, escriben un rango de la vista, retienen la función, GC y la invocan con el receptor original; `selfCheck` devuelve 1. Se ejecuta en T0 y T1. |
| edges | `edges.nbc` cubre claves con NUL, símbolos, BigInt, prototipos, huecos, getter que lanza, setter con receptor, proxy con `get` que lanza y `set` rechazado, reentrada con GC (`hostCollect`), congelado, host object, flecha no construible y constructor normal. |

## Resultados del candidato 1.3.0

- **CTest:** 4/4 por variante (dinámica y estática, 100 cierres por enlace).
- **FFI Rust release:** 4/4 sin compilador y 7/7 con compilador, incluido el
  pánico simulado y la prueba ABI 1.3 de objetos/arrays/funciones/buffers/refs
  y host object.
- **Interoperabilidad:** `interop.c` y `cpp_interop.cpp` pasaron en T0 y T1 con
  `runtime` y `compiler`, en enlace dinámico y estático fuera del árbol; los
  ejemplos `sdk/c/examples/interop.c` y `sdk/cpp/examples/interop.cpp`
  imprimieron 42.
- **Compatibilidad:** `c_abi` (1.3.0), `legacy_abi_client` (1.0/1.1) y
  `legacy_abi_1_2_client` (cabecera congelada 1.2) enlazaron y pasaron; la
  sonda dinámica rechazó `libnegu` 1.1 y 1.2 sin resolver símbolos 1.3 y
  aceptó las dos bibliotecas 1.3. Los 87 símbolos `NEGU_API` de `negu.h`
  coincidieron exactamente con `nm -D`.
- **SDKs:** Python `4/4` y Go `2/2` en verde con la biblioteca 1.3; el AAR
  conserva Prefab con `negu.h` y `negu.hpp` y la app externa minificada se
  documenta en [platforms/portable.md](../../../platforms/portable.md).
- **Medición:** ver [informe PM1.4–PM1.10](../../../docs/planes/informe-interoperabilidad-1.3.md)
  §7 y `platforms/tests/portable/interop_bench.c`; los datos crudos se
  archivan fuera de Git en `benchmarks/results/pm1-3-interop/`.

Los adaptadores deben bloquear nuevas entradas e invalidar la generación antes
de cerrar, filtrar respuestas tardías, conservar raíces durante reentrada,
liberar buffers y evitar excepciones de otros lenguajes a través de C. Las
referencias persistentes nuevas llevan `context_id`/ranura/generación; un
contexto destruido se rechaza antes de desreferenciarlo.
