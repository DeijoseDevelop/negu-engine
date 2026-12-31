# Registro de compatibilidad PM0 y PM1 · Linux x86-64

El 31 de diciembre de 2026 se ensayó el núcleo de `b6929a3acd65590fd5a28c6acd9cafbf8aab70ca` con el arnés local de este directorio. Sin cambios en la ABI ni en el código de producción de Rust. Este registro cubre el candidato Core T1 en Linux Mint 27, glibc 2.43, Rust 1.97.1, GCC/G++ 15.2.0 y GNU ld 2.46. La versión GLIBC máxima referenciada en ambos objetos compartidos es 2.34. Falta ejecutar en la distribución mínima para declarar compatibilidad.

## Reproducción

Desde la raíz, con el historial que contiene `29c668e82c7d847160fcac9f54176937d4fabac8`, CMake, binutils y shasum, ejecutar una carga a la vez.

```sh
scripts/limit-load.sh platforms/tests/portable/linux.sh
```

El script genera las imágenes una vez, compara [los hashes](SHA256SUMS) de las 13 imágenes originales y la imagen adicional de sesiones Android, construye la biblioteca histórica en un árbol temporal y ejecuta los dos consumidores C11 externos por variante. Se usa Cargo release con desenrollado, un trabajador, 75 % de un núcleo, nice 15, 2 GiB de presión, máximo 3 GiB y cero swap. Los inventarios, árboles de features y símbolos quedan en `target/portable/desktop/{runtime,compiler}/`. Las dependencias dinámicas comunes son libc, libgcc_s y ld-linux-x86-64. Con compilador se añade libm. SDK y NDK móviles quedan fuera de esta prueba.

| Paquete | SHA-256 de libnegu.so | SHA-256 de libnegu.a |
| --- | --- | --- |
| runtime | `eb3aea465c1aff1ac45ec8c3aa95c53d5ad817c6dc1c9cafbaad7c3f907bf048` | `8be1ab8b5b4860f8234775be0cb05f65fb135c311e3a87eae5bd00a338c42c6e` |
| compiler | `608fa90a9d8e013c96af6afc4cdde8d796c9c85ec299c55b13264c59794a6b71` | `d45f2cad547c0659efdf4185a87fcc06f6fa92cca5a6f1b7b49b54cd18030964` |

## Corpus y resultados esperados

Cada destino debe consumir los mismos archivos de `target/portable/fixtures/`, verificándolos contra el manifiesto del repositorio. Las referencias se generan con el constructor congelado de [verifier_fuzz](../../../crates/negu-bytecode/tests/verifier_fuzz.rs). Los hashes permiten contrastar los bytes con una revisión de confianza. La firma del paquete se valida aparte.

| Entrada | Comprobación |
| --- | --- |
| control | Truncar un byte y exigir error de verificación. Cargar la original, registrar hostValue con GC reentrante, instalar e invocar. Obtener 21 y 42, luego 21 tras recrear. Texto UTF-8 `41 00 f0 9f 98 80`. Antes de drenar, settled vale 0 y hay trabajos. Después vale 21 y la cola está vacía. Tras retirar y reinstalar, el identificador anterior sigue inválido. |
| v10, v11, v12, number, modern | Cada imagen devuelve 42. La última requiere BigInt. El control Rust separado comprueba que Nano rechaza una operación BigInt. |
| v13, v20, corrupt | Error de verificación por versión futura o sección desconocida con checksum recalculado. |
| exception | Excepción con categoría, estado y mensaje no vacío. Liberar el buffer. |
| eval, function | 42 con compilador y excepción JS sin él. Para fuente directa mediante negu_eval se exige 42 o NEGU_ERR_COMPILER_DISABLED. |
| session (Android) | Registrar echo y value en Kotlin. Comprobar propagación de excepción, ida y vuelta de NUL y emoji y resultado 42. |
| interrupt | Rechazar acceso y destrucción en otro hilo. Desde started rechazar destrucción reentrante e iniciar la interrupción por handle. Exigir NEGU_ERR_INTERRUPTED, unir el hilo, retirar, cerrar en el propietario y contar un finalizador. Señal tardía sobre el handle retenido e identificador obsoleto en la sesión siguiente. |

Pasaron 4/4 pruebas CTest por variante (dinámica y estática, 100 cierres por enlace), 3/3 pruebas FFI release sin compilador y 4/4 con él, incluidos pánicos simulados. Coincidieron los 53 símbolos con la cabecera. Pasaron el arnés C y el cliente 1.0/1.1 con la variante compiler. La sonda dinámica rechazó la biblioteca real 1.1 antes de resolver operaciones 1.2 y aceptó las dos bibliotecas actuales.

## Alcance de PM1

El control usa únicamente ABI 1.2, scripts preenlazados, valores primitivos y texto. Core T1 incluye biblioteca moderna, sin JIT, AOT, Intl, perfiles Nano/Full seleccionables ni herramientas de depuración en estos paquetes. La ABI carece de inyección de reloj y aleatoriedad, copia de rangos ArrayBuffer, acceso general a propiedades y resolutor C de módulos. Estas extensiones requieren consumidor y ADR propios. Conservar el tamaño de las estructuras devueltas por valor y añadir símbolos versionados si se amplía la ABI.

Los adaptadores deben bloquear nuevas entradas e invalidar la generación antes de cerrar, filtrar respuestas tardías, conservar raíces durante reentrada, liberar buffers y evitar excepciones de otros lenguajes a través de C. El ensayo POSIX prueba el contrato del motor. El ciclo de vida del host móvil y la detección de fugas requieren pruebas propias.
