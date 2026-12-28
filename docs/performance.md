# Performance experimental

El paquete negu-performance-experimental contiene la CLI y la ABI C ordinarias y un ejecutable de diagnóstico separado para Linux x86-64. Este último ejecuta una suma fija, sin leer el árbol fuente. No admite programas externos. La biblioteca C sigue anunciando has_jit=false.

Desde el directorio instalado ejecutar en orden, con el limitador de recursos del repositorio cuando corresponda.

```sh
bin/negu-performance --capabilities
bin/negu-performance
bin/negu-performance --jit
```

La consulta informa el backend compilado. La segunda orden usa T1 y debe devolver 42 sin entradas nativas. La tercera solicita explícitamente la publicación de una hoja. Solo acredita el piloto si devuelve 42 con una entrada nativa y cero salidas. Una denegación de publicación conserva el resultado interpretado, comunica el motivo y devuelve estado de error para evitar validar T2 por accidente. Si el sistema prohíbe memoria ejecutable dinámica, usar el paquete ordinario.

## Matriz de validación nativa

La revisión de referencia para las seis filas es 03ae3cc0c86eba58dc0f5b57d4b98bb945a0eb44. El empaquetado y el diagnóstico pertenecen al cambio de ADR-0088. La matriz distingue ejecutores configurados y resultados observados. Una fila pendiente conserva el intérprete o el AOT que admita su destino. No hay recomendación de activar T2 para aplicaciones.

| Sistema | Ejecutor previsto | Compilación T2 | Prueba nativa y corrección | Rendimiento | Restricción y evidencia |
|---|---|---|---|---|---|
| Linux x86-64 | ubuntu-latest | release local | Piloto local, W^X, ABI System V y transición | Solo suma repetida | Una hoja por instancia, ADR-0088 |
| Linux ARM64 | ubuntu-24.04-arm | Pendiente | Pendiente | Sin medir | Falta emisor AArch64 y prueba de caché de instrucciones |
| Windows x86-64 | windows-latest | Pendiente | Pendiente | Sin medir | Falta ABI MSVC, permisos y sincronización |
| Windows ARM64 | windows-11-arm | Pendiente | Pendiente | Sin medir | Falta emisor, ABI, retirada y cancelación en ARM64 |
| macOS ARM64 | macos-15 | Pendiente | Pendiente | Sin medir | Falta emisor, firma y protección de escritura por hilo |
| macOS x86-64 | macos-15-intel | Pendiente | Pendiente | Sin medir | Falta publicación y prueba de política restrictiva en Intel |

Los cinco destinos pendientes carecen de informe nativo de T2. El backend actual rechaza esas combinaciones. El flujo Release comprueba la arquitectura del ejecutor, el host de rustc, las dependencias y la ABI instalada de los paquetes ordinarios. Solo la opción manual pilot solicita además la prueba de Linux x86-64. El archivo experimental queda fuera de dist y de la publicación.

## Verificación de paquetes en GitHub Actions

[Corrida manual de Q](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045) del 2026-12-28 sobre 9da42c2205240f16fb93376ec32750b3722fa5e6, con Rust 1.97.1 y perfil release. Los enlaces apuntan a los registros del inventario y las pruebas de cada ejecutor. Las pruebas de ABI corresponden a la biblioteca instalada. La columna T2 identifica únicamente la prueba adicional del diagnóstico.

| Sistema observado | Host de rustc | Paquete y ABI C | T2 |
|---|---|---|---|
| Ubuntu 26.04.1 LTS | x86_64-unknown-linux-gnu | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022265378) | Resultado 42 en ambas rutas, 0 y 1 entradas nativas respectivamente, sin desoptimización |
| Ubuntu 24.04.5 LTS | aarch64-unknown-linux-gnu | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022265122) | Pendiente |
| Windows Server 2025, 10.0.26100 | x86_64-pc-windows-msvc | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022264980) | Pendiente |
| Windows 11, 10.0.26200 | aarch64-pc-windows-msvc | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022264700) | Pendiente |

## Permisos y retorno al intérprete

La [corrida de Q1](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453) del 2026-12-28 sobre bdeb94de83fd84ada5af5f2a1e1733589aee6bf7 verificó 128 ciclos de reserva RW, transición a RX, sincronización y liberación por destino. La prueba de permisos no ejecuta instrucciones en esas páginas. En los cuatro destinos se comprobó una ejecución en T1 con JIT desactivado. En los tres destinos sin emisor habilitado se comprobó además el rechazo explícito al solicitarlo, sin entradas nativas ni bytes de código retenidos.

| Registro nativo | Permisos | Motivos comprobados |
|---|---|---|
| [Linux x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456114) | 128/128 | Disabled |
| [Linux ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456089) | 128/128 | Disabled, UnsupportedPlatform |
| [Windows x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456156) | 128/128 | Disabled, UnsupportedPlatform |
| [Windows ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456027) | 128/128 | Disabled, UnsupportedPlatform |

## Reproducción desde el repositorio

En Linux x86-64 con Rust 1.97.1, clang, compiladores C y C++, CMake y pkg-config, desde la raíz ejecutar:

```sh
scripts/limit-load.sh bash scripts/verify-performance.sh
```

El script imprime la ruta temporal del paquete, comprueba su SHA-256, lo extrae fuera del repositorio y ejecuta las pruebas. Repetir la campaña de rendimiento por separado con la receta de benchmarks/README.md. Los resultados de Q se encuentran en benchmarks/q-linux-x64.md. El inventario local y las limitaciones se documentan en docs/adr/0088-validacion-nativa-performance.md.
