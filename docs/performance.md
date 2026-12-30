# Performance experimental

El paquete negu-performance-experimental contiene la CLI y la ABI C ordinarias y un ejecutable de diagnóstico separado para Linux y Windows MSVC en x86-64 o ARM64. Este último ejecuta una suma fija, sin leer el árbol fuente. No admite programas externos. La biblioteca C sigue anunciando has_jit=false.

Desde el directorio instalado ejecutar en orden, con el limitador de recursos del repositorio cuando corresponda.

```sh
bin/negu-performance --capabilities
bin/negu-performance
bin/negu-performance --jit
```

La consulta informa el backend compilado. La segunda orden usa T1 y debe devolver 42 sin entradas nativas. La tercera solicita explícitamente la publicación de una hoja. Solo acredita el piloto si devuelve 42 con una entrada nativa y cero salidas. Una denegación de publicación conserva el resultado interpretado, comunica el motivo y devuelve estado de error para evitar validar T2 por accidente. Si el sistema prohíbe memoria ejecutable dinámica, usar el paquete ordinario.

## Matriz de validación nativa

La revisión inicial de referencia es 03ae3cc0c86eba58dc0f5b57d4b98bb945a0eb44. El empaquetado y el diagnóstico pertenecen al cambio de ADR-0088. La matriz distingue ejecutores configurados y resultados observados. Una fila pendiente conserva el intérprete o el AOT que admita su destino. No hay recomendación de activar T2 para aplicaciones.

| Sistema | Ejecutor previsto | Compilación T2 | Prueba nativa y corrección | Rendimiento | Restricción y evidencia |
|---|---|---|---|---|---|
| Linux x86-64 | ubuntu-latest | release local (`f42b540` / `ADR-0110`) | Piloto local (`pilot_m 9/9`, `transition 7/7`, 11 imágenes AOT), W^X y ABI System V | Solo `arithmetic-calls` amortiza (`+77,18 %` auto); `0,0 %` cobertura host-invocable en `AC6` y 10 base | Restringido/experimental, [q-linux-x64.md](../benchmarks/q-linux-x64.md), [ADR-0110](adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md) |
| Linux ARM64 | ubuntu-24.04-arm | release ee074c3 | AAPCS64, W^X, transición, ABI instalada | Sumas y llamadas pequeñas | [Resultados y límites](#piloto-nativo-en-linux-arm64) |
| Windows x86-64 | windows-latest | release 798aa31 | W^X, transición, ABI instalada | [Informe x64](../benchmarks/q-windows-x64.md) | [Piloto MSVC](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52413832565/job/162132231546) |
| Windows ARM64 | windows-11-arm | release 798aa31 | W^X, transición, ABI instalada | [Informe ARM64](../benchmarks/q-windows-arm64.md) | [Piloto MSVC](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52413832565/job/162132231497) |
| macOS ARM64 | macos-15 | Pendiente | Pendiente | Sin medir | Falta emisor, firma y protección de escritura por hilo |
| macOS x86-64 | macos-15-intel | Pendiente | Pendiente | Sin medir | Falta publicación y prueba de política restrictiva en Intel |

En ambos artefactos de Windows de 798aa31 el diagnóstico instalado devolvió 42 con cero entradas al desactivar el JIT y una entrada al solicitarlo, sin desoptimización. Pasaron el cliente C actual y el heredado. El [piloto de Windows](adr/0092-piloto-t2-windows.md) usa la matriz de Q1 para ejecutar [las comprobaciones del paquete experimental](../scripts/verify-performance.ps1) tras validar permisos y arquitectura. Los CSV de esa revisión son controles funcionales de una ejecución. Las campañas posteriores repiten los cuatro modos con el mismo orden balanceado de P y verifican la cuota de instrucciones. Cada artefacto conserva muestras, entorno, curvas e informe. Comparar solo dentro del mismo ejecutor. La campaña de Windows carece de la cuota de CPU de Linux y medición de RSS. macOS conserva el rechazo de T2. El flujo Release comprueba la arquitectura del ejecutor, el host de rustc, las dependencias y la ABI instalada de los paquetes ordinarios. Solo la opción manual pilot solicita además la prueba de Linux x86-64. El archivo experimental queda fuera de dist y de la publicación.

## Diferencial AOT en Windows

En 6059c7b, [Windows x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52527836480/job/162513333620) verificó las once imágenes con LLVM y Cranelift. El artefacto piloto-x86_64-pc-windows-msvc contiene results.tsv con 22 filas de traza y presupuesto. [Windows ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52527836480/job/162513334019) se detuvo en la primera emisión de Cranelift. [ADR-0096](adr/0096-referencias-coff-arm64.md) documenta la reproducción y la corrección para COFF.

En c52accb, [Windows ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52532463435/job/162529171172) y [Windows x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52532463435/job/162529171130) pasaron las once imágenes con ambos emisores. Los dos archivos results.tsv de los artefactos piloto-aarch64-pc-windows-msvc y piloto-x86_64-pc-windows-msvc son idénticos byte a byte, incluidas las cuotas y trazas. Cada ejecución con una instrucción menos agotó el presupuesto. En ambos paquetes instalados el diagnóstico devolvió 42, con cero entradas al desactivar el JIT y una al activarlo, sin desoptimización. Estas pruebas verifican corrección y no comparan tiempos entre arquitecturas.

## Amortización en Windows

La [campaña de Windows](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52415526065) utilizó 387edf69559fee00813852dd121022c5060d9fde con Rust 1.97.1 en release. Los artefactos piloto-x86_64-pc-windows-msvc y piloto-aarch64-pc-windows-msvc conservan el entorno y los CSV de cada proceso. Por arquitectura se analizaron 408 procesos después del calentamiento. Los tiempos incluyen publicación y ejecución de hojas. El protocolo de [ADR-0087](adr/0087-coste-y-amortizacion-t2.md) exige ahorro estable, cruce confirmado y al menos un 5 % de ahorro final mediano.

En modo automático solo arithmetic-calls superó el criterio. El cruce se produjo en la llamada 33. El ahorro frente al T1 de cada ejecutor fue del 81,35 % en x86-64 (IC 95 % de 81,26 a 82,26 %) y del 73,25 % en ARM64 (72,03 a 73,80 %). En x86-64 el tiempo de type-switch aumentó un 6,50 % (4,59 a 7,93 %). Estas mediciones del piloto aislado no justifican activar Performance para aplicaciones.

## Piloto nativo en Linux ARM64

[GitHub Actions, corrida 52389968011](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52389968011) sobre ee074c32b223a6584b9fb46c057fbe5fe8e9a584, el 2026-12-28. Ubuntu 24.04.5 LTS en aarch64-unknown-linux-gnu, kernel 7.0.0-1020-azure, glibc 2.39, CPU 0x41/0xd49 revisión 0, Rust 1.97.1 y clang 18.1.3. La ejecución release siguió el [protocolo de ADR-0087](adr/0087-coste-y-amortizacion-t2.md), con 75 % de un núcleo, 2 GiB de presión, 3 GiB máximos, sin swap y un trabajador.

- Se comprobaron 128 ciclos de permisos y 128 alternancias de hojas con resultados distintos. Pasaron los siete casos de transición, incluida la comparación de once imágenes frente a ambos emisores AOT. El paquete extraído devolvió 42 con cero entradas en T1 y una en T2 sin desoptimización. Pasaron ABI C, cliente heredado, pkg-config y CMake.
- El [informe de siete cargas](../benchmarks/q-linux-arm64.md) conserva las curvas, memoria y dispersión. Hubo 408 procesos medidos y 102 AOT separados. El ahorro mediano automático fue 69,85 % [69,47 %, 70,05 %] en arithmetic-calls y 8,66 % [1,06 %, 12,80 %] en tiny-calls. Los cruces confirmados fueron las llamadas 33 y 1899.
- En type-switch, dos salidas en 996 entradas retiraron 4432 bytes. El tiempo automático aumentó 4,61 % [0,41 %, 7,31 %]. El control con T2 apagado en arithmetic-calls tardó 160,89 % más y registró una pausa de 25,76 ms. La medición incluye planificación y cuotas de CPU. No permite aislar la causa. Se mantiene la activación experimental.
- El artefacto evidencia-linux-arm64 contiene los CSV por proceso, entorno, barrido de 20 combinaciones, resultados diferenciales y resumen. Para repetirlo usar el [flujo del piloto](../.github/workflows/arm64-pilot.yml) en un ejecutor ARM64 nativo. La tabla de permisos de Q1 más abajo refleja la revisión anterior al emisor.

## Verificación de paquetes en GitHub Actions

[Corrida manual de Q](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045) del 2026-12-28 sobre 9da42c2205240f16fb93376ec32750b3722fa5e6, con Rust 1.97.1 y perfil release. Los enlaces apuntan a los registros del inventario y las pruebas de cada ejecutor. Las pruebas de ABI corresponden a la biblioteca instalada. La columna T2 enlaza también las repeticiones posteriores del diagnóstico en 798aa31.

| Sistema observado | Host de rustc | Paquete y ABI C | T2 |
|---|---|---|---|
| Ubuntu 26.04.1 LTS | x86_64-unknown-linux-gnu | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022265378) | Resultado 42 en ambas rutas, 0 y 1 entradas nativas respectivamente, sin desoptimización |
| Ubuntu 24.04.5 LTS | aarch64-unknown-linux-gnu | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022265122) | Pendiente |
| Windows Server 2025, 10.0.26100 | x86_64-pc-windows-msvc | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022264980) | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52413832565/job/162132231546) |
| Windows 11, 10.0.26200 | aarch64-pc-windows-msvc | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52381299045/job/162022264700) | [Verificado](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52413832565/job/162132231497) |

## Permisos y retorno al intérprete

La [corrida de Q1](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453) del 2026-12-28 sobre bdeb94de83fd84ada5af5f2a1e1733589aee6bf7 verificó 128 ciclos de reserva RW, transición a RX, sincronización y liberación por destino. La prueba de permisos no ejecuta instrucciones en esas páginas. En los cuatro destinos se comprobó una ejecución en T1 con JIT desactivado. En los tres destinos sin emisor habilitado se comprobó además el rechazo explícito al solicitarlo, sin entradas nativas ni bytes de código retenidos.

| Registro nativo | Permisos | Motivos comprobados |
|---|---|---|
| [Linux x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456114) | 128/128 | Disabled |
| [Linux ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456089) | 128/128 | Disabled, UnsupportedPlatform |
| [Windows x86-64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456156) | 128/128 | Disabled, UnsupportedPlatform |
| [Windows ARM64](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52384286453/job/162032456027) | 128/128 | Disabled, UnsupportedPlatform |

## Reproducción desde el repositorio

En Linux x86-64 o ARM64 con Rust 1.97.1, clang, compiladores C y C++, CMake y pkg-config, desde la raíz ejecutar:

```sh
scripts/limit-load.sh bash scripts/verify-performance.sh
```

El script imprime la ruta temporal del paquete, comprueba su SHA-256, lo extrae fuera del repositorio y ejecuta las pruebas. Repetir la campaña de rendimiento por separado con la receta de benchmarks/README.md. Los resultados de Q se encuentran en benchmarks/q-linux-x64.md. El inventario local y las limitaciones se documentan en docs/adr/0088-validacion-nativa-performance.md.

## Revalidación post-3B y dictamen de activación (`AB` y `AE`)

La Etapa 4 ([etapa4-ab-ad-ae.md](../benchmarks/etapa4-ab-ad-ae.md), [ADR-0110](adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md) y [ADR-0112](adr/0112-dictamen-fase-8-t3-osr-y-gc.md)) revalidó el piloto de Linux x86-64 sobre `f42b540` tras las optimizaciones de T0/T1 de las Etapas 2–3B:

- **Amortización (`p-cost-20261229T222947.974917Z`):** `0` divergencias de salida o cuota. Solo `arithmetic-calls` supera el criterio (`forced +89,43 %`, `auto +77,18 %`, cruce `34`, `5 104 B`), mientras T1 ya redujo su tiempo `-33,9 %` en `arithmetic-calls` y `-56,8 %` en `arithmetic-loop` frente a `03ae3cc`.
- **Cobertura real (`ab2_coverage`):** `0,0 %` de cuota host-invocable en `AC6` (`json-roundtrip`, `plugin-sandbox`) y en las 10 cargas base. El ensayo multifunción `ADR-0080` logra `forced +85,59 %` / `auto +64,29 %` (`0` deopts) en `stable-i32`, pero cae a `-1,01 %`/`-0,44 %` en `overflow-retire-all` al retirar todas las hojas mediante `retire_all()`.
- **Transición y diferencial (`ab3-transition-f42b540.log`):** `transition -- --include-ignored` `7/7` (11 imágenes idénticas entre T0, T1, T2 forzado, LLVM AOT y Cranelift AOT) y `pilot_m` `9/9`.
- **Decisión por destino (`AB5` y Fase 8):** **no activar** Performance para aplicaciones (`has_jit = false` en Nano, Core y Full). Linux x86-64 queda restringido/experimental post-3B; Linux ARM64 y Windows x64/ARM64 quedan restringidos/experimentales pendientes de re-ejecución post-3B; **macOS ARM64/x86-64 permanece aplazado**. La Fase 7 sigue abierta y la Fase 8 (T3 y OSR) permanece aplazada hasta resolver la transición JS→T2 y la retirada por función ([certificacion-perfiles-af.md](../benchmarks/certificacion-perfiles-af.md)).
