# ADR-0041: Especializar el despacho de Nano en compilación

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§11, 15, 16, 21

## Contexto

La configuración de T0 en tiempo de ejecución dejaba enlazadas funciones
de IC, RegExp, promesas y otras capacidades ausentes de Nano. Cada módulo
también reservaba una tabla de BigInt con una entrada por constante.

## Opciones consideradas

- Desactivar capacidades del crate cuando Cargo activa Nano interferiría con
  hosts que integran Core y Nano juntos.
- Especializar el mismo intérprete mediante un parámetro constante permite
  eliminar ramas en el ejecutable aislado. Enlazar ambas entradas puede
  duplicar código máquina y añade trabajo de compilación.

## Decisión

La fachada Nano utiliza una entrada especializada que exige un contexto T0
sin prototipos modernos. Omite el despacho adaptativo, el registro de IC y
las rutas de ejecución de capa 2. Conserva el manejo de errores del constructor
Function sin compilador. La carga comprueba las capacidades antes de acceder
al módulo y deja vacía la tabla BigInt. Core y Full conservan su entrada
general, incluso cuando Cargo unifica features.

## Evidencia

En Linux x86_64, Ryzen 7 7730U, rustc 1.97.1, el ejemplo Nano pasó de
803 432 bytes en f1a2415 a 622 072 bytes con esta especialización.
Son tamaños de archivo del mismo host, sin muestras temporales ni cifras de RSS.
Repetir en cada revisión desde la raíz con el mismo toolchain.

```sh
cargo build --locked --profile release-size -p negu-engine --no-default-features --features nano --example nano --target-dir target/nano-split
wc -c target/nano-split/release-size/examples/nano
cargo build --locked --release -p negu-engine --no-default-features --features nano --example nano
bash benchmarks/experiments/check-nano-symbols.sh target/release/examples/nano
```

El control con GNU nm sobre release sin strip encontró 65 coincidencias
antes y cero después. Las pruebas de perfiles comprueban despacho básico,
rechazo previo, límites, GC y capacidad cero de la tabla de BigInt.

## Consecuencias

La verificación de símbolos detecta regresiones concretas y depende de
los nombres emitidos por Rust. Siguen presentes estructuras comunes de
contexto y heap, liberación de estado T1 y utilidades de valores. El host
Nano debe intercambiar valores de su subconjunto. Enlazar llamadas a las
API generales del motor desde el host puede reintroducir el intérprete
general. La ABI C y el formato de imagen permanecen intactos.
