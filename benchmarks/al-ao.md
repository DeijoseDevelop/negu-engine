# Negu por perfil · Primera campaña AL–AO

**Estado provisional en Linux x86-64.** Se puede reproducir el mínimo de
FixedNano en escritorio. Las pruebas del piloto cubren la retirada selectiva
y la reanudación en el intérprete. Faltan los contrastes externos por perfil
y la cobertura temporal exigida para AO4. Las aplicaciones reservadas de AQ
siguen selladas.

## Protocolo

Base AK `111acefdc6471105dd2dee5f2a1bc3f212fe4b54`, candidato local
identificado mediante diff y sumas en [los datos de la campaña](results/al-ao/).
AMD Ryzen 7 7730U, Linux 7.0.0-56-generic x86-64, Rust 1.97.1, GCC 15.2 y Clang 21.0.0. Una sola carga por grupo,
75 % de un núcleo, nice 15, MemoryHigh 2 GiB, máximo 3 GiB, sin swap.
Cargo release con Thin LTO y una unidad de generación. Para tamaño se usa
release-size con optimización z, LTO completo, strip y panic abort.

Las series cortas son diagnósticas. Los percentiles de cola con pocas
muestras describen únicamente la serie observada. La cuenta de instrucciones
ejecutadas en T2 y los tiempos de publicación no estiman por sí solos el
tiempo caliente cubierto. Los [criterios de certificación](../docs/plan-maestro-negu-ventaja-por-perfil.md#cómo-se-acredita-una-ventaja)
siguen vigentes.

## AL. Nano

### AL1 y AL2

El host mínimo Nano ocupa **841 304 B** en release-size, 58 352 B por encima
de la referencia AF. El ejecutable release sin strip pasó
`check-nano-symbols.sh`. GNU nm enumeró 1 598 símbolos con tamaño y readelf
registró 1 564 entradas en .rela.dyn y dos en .rela.plt. Los dos cuerpos
de despacho miden 21 548 y 23 393 B en release. La duplicación motivó
probar una variante de despacho único que conserva las fusiones cuando
no hay observación, y otra con 192 reservas de átomos frente a 256.
Se ejecutan en copias temporales con un límite de pila de 1 MiB.
El límite indica si la carga termina, sin medir el máximo consumido.
Faltan páginas ejecutadas, fallos de caché de instrucciones, tablas
constantes e inicialización bajo demanda.

Ambos candidatos pasaron el filtro de símbolos y reprodujeron la salida
de AK con la misma imagen. La reserva de 192 mantuvo los 841 304 B. El
despacho único produjo 822 448 B, aún 39 496 B sobre AF. El cribado rota
el orden de tres procesos y mide desde el padre, incluido el ajuste de pila.
Se hicieron 18 vueltas de arranque y tres por carga restante.

| Mediana en ms | AK | Reserva 192 | Despacho único |
|---|---:|---:|---:|
| startup | 2,310 | 2,296 | 2,165 |
| arithmetic-loop | 582,602 | 579,741 | 590,748 |
| fibonacci | 75,113 | 69,666 | 74,796 |
| object-shapes | 135,144 | 112,251 | 112,411 |
| array-ops | 313,406 | 308,506 | 327,776 |
| string-build | 11,120 | 11,423 | 10,953 |

Se mantienen ambas variantes fuera del núcleo. En el despacho único,
array-ops requiere investigar un aumento descriptivo del 4,6 % antes de
ampliar el ensayo. Las tres vueltas no permiten acreditar una regresión.
La sonda vm_work_profile ejecuta ahora Nano con su contexto T0 y el
observador opcional. Las diez tablas de IC permanecieron en cero bytes.
En fibonacci se muestrearon 5 025 LDA y 5 021 STA. En richards se
observaron 53 226 STA y 39 314 GET_PROP. El intervalo solicitado de 257
cae en el segundo control de 256 instrucciones. En arithmetic-loop las
312 500 muestras coinciden con LOAD_GLOBAL por sincronización con el bucle.
No se puede inferir de ello que sea la única operación dominante. Hace
falta variar la fase de muestreo para atribuir la regresión de AK.

### AL3

[ADR-0119](../docs/adr/0119-medir-minimos-de-fixed-nano.md). El barrido
busca la primera salida idéntica a Nano dinámico desde 32 hasta 512 KiB,
en incrementos de 1 KiB. Además conserva los puntos 32, 64, 128, 256 y 512.
La columna del verificador forma parte del buffer. La imagen prestada y la
capacidad del vector de salida pertenecen al host, que usa además un temporal
de formato de 4 096 B. La columna de salida excluye la pila y el asignador.

| Carga | KiB | Verificador (B) | Imagen (B) | Salida reservada (B) |
|---|---|---|---|---|
| startup | 32 | 1024 | 242 | 8 |
| arithmetic-loop | 32 | 1024 | 312 | 16 |
| rules-short | 32 | 1024 | 917 | 8 |
| host-calls | 32 | 1024 | 345 | 512 |
| fibonacci | 41 | 2048 | 337 | 8 |
| service-steady | 32 | 1024 | 991 | 8 |
| plugin-sandbox | 32 | 1024 | 843 | 16 |
| json-roundtrip | 32 | 1024 | 718 | 8 |
| richards | 45 | 2048 | 6336 | 42 |
| deltablue | 244 | 8192 | 11583 | 32 |
| closures | 391 | 16384 | 627 | 8 |

Las tres pruebas de ejecución y las cuatro de asignación de FixedNano
pasaron en release. Incluyen un buffer de 1 KiB rechazado, ejecución de
`20 + 22` tras OOM, guardas y 10 000 invocaciones sin asignaciones globales.
El barrido usa un host con vector dinámico. La prueba de cero asignaciones
emplea su propio host con salida fija. La comprobación adicional de
Clippy con fixed-handles motivó simplificar tres condiciones, la lectura
de etiquetas, el nombre de una conversión interna y la copia de argumentos.
El control de repetición compara cada campo del barrido salvo los relojes.
Queda pendiente medir en placa.

## AM. Core

### AL1 y AM1 · Arranque

Cien procesos por fila, orden alternado, lectura de bytecode compacto.
Se utilizaron las imágenes de distribución de Negu y QuickJS-ng. El
diagnóstico usa los binarios conservados de AK y una compilación local
independiente para runtime-only. El reloj del padre incluye el lanzamiento.
Las sondas de fase miden dentro del proceso y sus controles `--noop` emplean
el mismo ejecutable de sonda. No se restan medianas de programas distintos.

| Arranque (µs) | Mediana | IQR | p95 | p99 | Máximo |
|---|---|---|---|---|---|
| cli | 1521.42 | 350.5 | 2200.87 | 27419.2 | 29399.26 |
| runtime | 1286.0 | 255.61 | 2072.28 | 27474.0 | 29258.01 |
| qjs | 1171.67 | 231.31 | 1748.9 | 1820.01 | 31360.79 |
| nano | 1086.19 | 197.73 | 1633.67 | 1860.59 | 3396.65 |
| nano_noop | 1032.07 | 260.41 | 1607.64 | 2285.23 | 27931.61 |
| nano_phases | 1274.84 | 317.14 | 2026.3 | 28935.33 | 29282.45 |
| core | 1465.54 | 363.75 | 2394.79 | 25680.08 | 26935.84 |
| core_noop | 1047.97 | 279.94 | 1631.17 | 23957.18 | 31340.3 |
| core_phases | 1523.52 | 389.75 | 2813.75 | 31279.96 | 32144.03 |
| full | 1511.44 | 375.55 | 2325.57 | 31389.81 | 34411.24 |
| full_noop | 1025.72 | 236.55 | 1478.03 | 2409.12 | 34333.43 |
| full_phases | 1467.76 | 313.91 | 2045.63 | 2363.36 | 3861.19 |
| qjs_noop | 775.31 | 151.69 | 1041.48 | 1275.47 | 25074.22 |
| qjs_phases | 1152.7 | 246.83 | 1706.56 | 27161.4 | 30281.22 |

La mediana interna de lectura, creación de contexto y ejecución fue,
en microsegundos, 13,3 / 134,5 / 23,6 en Nano, 14,1 / 288,0 / 34,9 en
Core y 27,0 / 233,0 / 11,8 en QuickJS-ng. Las colas de lanzamiento y la
distinta procedencia de runtime-only impiden atribuir la diferencia entera
al enlace del compilador. Se requiere repetir con binarios congelados.

### AM2 y AM3 · IC y ABI

[ADR-0120](../docs/adr/0120-acotar-reservas-de-ic-y-argumentos.md). La
primera reserva de IC pasa de 64 a 16 entradas dentro del presupuesto.
Se conserva la reserva nula hasta la primera escritura. Con los contadores
activos, closures, array-ops y object-shapes usan 768 B para uno, dos y
siete sitios respectivamente. En richards y deltablue se registran siete
y ocho eventos de crecimiento. Los recuentos de instrucciones de las diez
cargas coinciden al activar y desactivar los contadores por perfil. Siguen pendientes
el contraste por sitio activo, la fusión de acceso y llamada y el impacto
sobre bucles, cierres y cadenas. La sonda de frontera mide una consulta de
versión, invocación sin argumentos, uno y nueve valores, reentrada, excepción,
programa instalado, drenado de 100 trabajos y destrucción.

Pasaron el arnés C11 y el cliente congelado de ABI 1.0/1.1. El arnés
comprueba de cero a cinco argumentos y rechaza bits inválidos antes de
llamar al host. En cada sesión se alternaron 30 pares AB/BA equilibrados
después de un calentamiento externo. Semillas `0x414d0301` y `0x414d0302`.
Por proceso se usó la mediana de 31 lotes normalizados por operación.
`drain100` mide un lote entero. La primaria fue la llamada de un argumento.
Se exigió un extremo superior inferior a 1 en ambas sesiones. El análisis
de 10 000 remuestreos por pares corrigió por diez contrastes. No hubo
pares inválidos. Los [resúmenes S1](results/al-ao/am-s1.summary.json)
y [S2](results/al-ao/am-s2.summary.json) incluyen IQR, p95, p99 e IC 95 %.

| Serie | Sonda | Base (ns) | Candidato (ns) | Cociente | IC 99,5 % |
|---|---|---|---|---|---|
| 1 | abi | 2.26 | 2.26 | 1.0009 | 0.9855–1.0214 |
| 1 | empty | 67.38 | 66.58 | 0.9881 | 0.9680–1.0060 |
| 1 | one | 77.66 | 67.94 | 0.8749 | 0.8636–0.9034 |
| 1 | nine | 98.97 | 92.72 | 0.9368 | 0.9241–0.9536 |
| 1 | reentry | 183.1 | 152.4 | 0.8323 | 0.8188–0.8562 |
| 1 | throw | 490.82 | 481.46 | 0.9809 | 0.9661–1.0019 |
| 1 | installed | 51.59 | 50.86 | 0.9858 | 0.9702–1.0156 |
| 1 | drain100 | 7805.0 | 7484.5 | 0.9589 | 0.9398–0.9730 |
| 1 | destroy | 23304.0 | 23334.0 | 1.0013 | 0.9857–1.0240 |
| 2 | abi | 2.24 | 2.23 | 0.9933 | 0.9808–1.0218 |
| 2 | empty | 67.06 | 66.26 | 0.988 | 0.9644–1.0023 |
| 2 | one | 76.98 | 67.67 | 0.8791 | 0.8628–0.8936 |
| 2 | nine | 98.62 | 92.08 | 0.9337 | 0.9129–0.9460 |
| 2 | reentry | 183.0 | 151.78 | 0.8294 | 0.8097–0.8512 |
| 2 | throw | 490.28 | 476.05 | 0.971 | 0.9525–1.0019 |
| 2 | installed | 50.99 | 50.63 | 0.9929 | 0.9735–1.0172 |
| 2 | drain100 | 7825.0 | 7424.0 | 0.9488 | 0.9291–0.9667 |
| 2 | destroy | 23169.0 | 23404.0 | 1.0101 | 0.9849–1.0299 |

Los intervalos de una llamada con un valor y de la reentrada excluyen
1 en ambas sesiones. La llamada vacía queda inconclusa. El contraste
compara bibliotecas completas. El resultado de nueve argumentos y el de
drenado no se atribuyen al buffer local porque usan rutas distintas.
Se requiere aún el contraste de la frontera con QuickJS-ng y la serie
desde fuente con Boa.

## AN. Full

### AN1 y AN2 · Coste de herramientas

[ADR-0121](../docs/adr/0121-comparar-full-con-imagenes-verificadas.md).
Se verificaron los bytes de las cuatro imágenes antes de ejecutarlas en
T1. Medianas por modo, dos calentamientos y siete repeticiones salvo el
hook de depuración de arithmetic-loop y richards, con un calentamiento y
tres repeticiones. El intervalo cronometrado cubre la ejecución de la
imagen. La preparación de los mapas ocurre antes del reloj.

| T1 (ms) | core_idle | full_idle | full_maps_loaded | full_sampling | full_gc_trace | full_debug_hook |
|---|---|---|---|---|---|---|
| fibonacci | 68.88 | 70.18 | 69.14 | 69.55 | 69.97 | 188.41 |
| arithmetic-loop | 578.04 | 595.24 | 578.75 | 575.82 | 573.8 | 2022.07 |
| richards | 712.33 | 698.07 | 698.01 | 698.61 | 716.87 | 1939.23 |
| object-shapes | 81.43 | 81.45 | 87.75 | 84.28 | 84.63 | 192.84 |

Pasaron las pruebas de perfiles, pausa, GC, reanudación y retirada
cooperativa. Las series se ejecutaron por perfil. Aún faltan pares
intercalados para evaluar el margen del 5 % en las diez cargas, además de
la reutilización de registros y la resolución de métodos heredados.

### AN3 · Hosts persistentes

Se ejecutaron los cuatro programas de desarrollo de AG4 y el control de
reactividad. Seis procesos por motor y programa, orden alternado, dos lotes
de calentamiento y veinte medidos. Los 120 oráculos coincidieron con el
manifiesto. El adaptador JSI usa Static Hermes
`2d3084618ed93f82db11d22562c094a76ca9f007`, bytecode HBC, ICU 74 y las
mismas funciones de host y secuencia de lotes que Negu. QuickJS-ng usa la
sonda AG4. La primera respuesta suma instalación y primer lote. Trabajo/s
es el cociente entre unidades del manifiesto y la mediana de tiempo por
lote. Cada celda es la mediana de seis procesos.

| Programa | Motor | Primera (µs) | p95 lote (µs) | Trabajo/s | Tras GC (B) |
|---|---|---|---|---|---|
| dev-rules-batch | hermes | 211.9 | 202.2 | 1378920.0 | 187768.0 |
| dev-rules-batch | full | 652.7 | 616.1 | 485368.0 | 78147.0 |
| dev-rules-batch | quickjs-ng | 324.5 | 385.3 | 952280.4 | 190047.0 |
| dev-rules-batch | core | 563.8 | 547.2 | 511750.5 | 78147.0 |
| dev-json-batch | hermes | 466.4 | 477.5 | 142366.0 | 184120.0 |
| dev-json-batch | full | 1184.9 | 1210.3 | 57476.2 | 75010.0 |
| dev-json-batch | quickjs-ng | 776.6 | 819.4 | 86782.7 | 193858.0 |
| dev-json-batch | core | 1157.5 | 1179.3 | 58166.6 | 75010.0 |
| dev-plugin-events | hermes | 114.0 | 96.9 | 5000595.0 | 193240.0 |
| dev-plugin-events | full | 340.8 | 263.4 | 2077497.4 | 90290.0 |
| dev-plugin-events | quickjs-ng | 224.4 | 150.0 | 2948016.6 | 202744.0 |
| dev-plugin-events | core | 287.6 | 272.2 | 2186768.0 | 90290.0 |
| dev-host-bridge | hermes | 122.0 | 118.7 | 22592250.0 | 183232.0 |
| dev-host-bridge | full | 356.1 | 373.4 | 8364640.3 | 74530.0 |
| dev-host-bridge | quickjs-ng | 141.9 | 150.1 | 20009317.7 | 179736.0 |
| dev-host-bridge | core | 333.1 | 348.6 | 8593386.3 | 74530.0 |
| ctrl-reactivity-batch | hermes | 155.8 | 124.7 | 1873130.0 | 239224.0 |
| ctrl-reactivity-batch | full | 623.8 | 354.0 | 709280.7 | 216794.0 |
| ctrl-reactivity-batch | quickjs-ng | 425.8 | 219.4 | 963138.4 | 288411.0 |
| ctrl-reactivity-batch | core | 634.0 | 353.5 | 678702.3 | 216794.0 |

En estas muestras, Full registra menos trabajo/s que Hermes y Core menos
que QuickJS-ng en las cinco filas correspondientes. Los bytes tras GC son
los que informa cada runtime. No equivalen al RSS y requieren calibración
entre motores. El p95 se refiere al lote completo. Faltan pausas individuales,
latencia entre eventos, ventanas de larga duración y confirmación S1/S2.

### AN4 · Emisores nativos

Ocho imágenes idénticas por emisor, optimización O2, salida idéntica
a T0 en las 16 combinaciones y cero funciones clasificadas como fallback.
Se conserva un informe por función. El tiempo total de construcción incluye
el enlace medido alrededor de cc. La diferencia incluye emisión, escritura
del objeto y orquestación. Los bytes corresponden al ejecutable sin strip.

El umbral exploratorio es el techo del coste total de construir dividido
entre la mediana de las diferencias T1 menos AOT en cinco pares alternados
tras un calentamiento. Una diferencia no positiva se indica como «sin cruce».
Cada par abre procesos nuevos. Una sola construcción y cinco pares no bastan
para certificar un punto de amortización. La comparación sirve para decidir
si compensa compilar antes de ejecutar, sin clasificar rivales.

| Carga | Emisor | Construcción (ms) | Enlace (ms) | Bytes | Nativas | Umbral |
|---|---|---|---|---|---|---|
| startup | llvm | 517.6 | 270.7 | 8602480 | 1 | 3464 |
| startup | cranelift | 345.7 | 294.4 | 8602520 | 1 | sin cruce |
| fibonacci | llvm | 450.4 | 294.0 | 8602512 | 2 | 9 |
| fibonacci | cranelift | 333.0 | 304.8 | 8614840 | 2 | 9 |
| arithmetic-loop | llvm | 454.6 | 299.8 | 8602480 | 1 | 2 |
| arithmetic-loop | cranelift | 339.2 | 307.5 | 8614808 | 1 | 2 |
| string-build | llvm | 557.8 | 312.0 | 8606576 | 1 | 413 |
| string-build | cranelift | 369.1 | 306.5 | 8627096 | 1 | 522 |
| array-ops | llvm | 539.2 | 302.2 | 8610704 | 2 | sin cruce |
| array-ops | cranelift | 366.9 | 307.4 | 8635320 | 2 | sin cruce |
| object-shapes | llvm | 593.7 | 318.0 | 8610672 | 1 | sin cruce |
| object-shapes | cranelift | 371.0 | 307.4 | 8635288 | 1 | sin cruce |
| closures | llvm | 610.0 | 322.3 | 8610736 | 3 | sin cruce |
| closures | cranelift | 484.6 | 418.4 | 8639448 | 3 | sin cruce |
| app-bundle | llvm | 16194.8 | 314.2 | 9944320 | 641 | sin cruce |
| app-bundle | cranelift | 2101.7 | 321.5 | 13298984 | 641 | sin cruce |

## AO. Performance

[ADR-0122](../docs/adr/0122-retirar-generaciones-y-despachar-hojas-t2.md).
El piloto aísla las páginas ejecutables. Al retirar una generación se
rechazan referencias caducadas y se conserva cada entrada vecina. Una
guarda de desbordamiento devuelve el PC pendiente al intérprete. La cuota
se compara con T0 y T1, incluido un llamador con bloque finally.

El ensayo de 16 programas compara la salida impresa y la cuota de T1
con promoción forzada. Las 16 comparaciones pasaron. Las rutas de
`CALL_METHOD` añadieron 46 300 entradas en deltablue frente a cero al
limitar el adaptador a `CALL`. Solo dos cargas base entraron en T2.
En las dos cargas AC6 no hubo entradas.

| Programa | Entradas | Salidas por guarda | Cuota T2 / total | Tiempo en execute / invocación (ns) |
|---|---:|---:|---:|---:|
| app-bundle | 320 | 80 | 2 126 / 24 356 | 17 595 / 1 444 066 |
| deltablue | 46 300 | 0 | 92 600 / 158 956 887 | 1 732 128 / 1 626 643 418 |
| type-switch | 10 004 | 2 | 30 008 / 4 305 036 | 283 566 / 31 630 210 |
| arithmetic-calls | 10 000 | 0 | 190 170 000 / 190 370 025 | 69 099 305 / 70 437 920 |

El intervalo de `execute` incluye la entrada al backend y la lectura del
reloj. Es una observación instrumentada por programa. No mide qué fracción
del tiempo caliente de T1 se ahorraría. La sonda registra por separado
compilación, publicación completa (incluye compilación y rechazos),
retirada y memoria. El máximo registrado fue 327 680 B de código y
31 728 B de metadatos frente a límites de 2 MiB y 4 MiB. En type-switch,
la segunda salida invalidó la generación y liberó 4 312 B en 7 013 ns.

En el control del host con dos funciones se rotaron T1, apagado, forzado
y automático durante 15 rondas tras un calentamiento. Con desbordamiento
se conservaron la suma 23 570 545 846 y la cuota 6 371 200 en los cuatro
modos. Tras dos salidas quedó una función publicada tanto en forzado
(130 entradas) como en automático (98). Las medianas fueron 14 607,2,
15 144,6, 5 506,4 y 7 856,0 µs respectivamente. El control sintético
no satisface el requisito de incluir una aplicación real.

Pasaron las cinco verificaciones del workspace, las pruebas adicionales
de perfiles y depuración y las pruebas y Clippy del backend aislado.
El [diferencial de 11 imágenes](results/al-ao/transition.tsv) pasó las
22 combinaciones con LLVM y Cranelift, incluidas trazas y cuotas.
No se repitieron las listas completas de Test262 en esta campaña.

La puerta AO4 sigue cerrada. Falta acreditar al menos el 50 % del tiempo
caliente en dos aplicaciones reales y la amortización automática en dos
programas, uno real. En Linux x86-64 la cobertura es la primera limitación.
Linux ARM64 y Windows x64/ARM64 requieren ejecución nativa del nuevo piloto.
macOS sigue aplazado. Se mantienen los perfiles sin JIT por defecto y el
dictamen de ADR-0112.

## Reproducción

Desde la raíz, con los motores y binarios de AG y AK preservados, ejecutar
los comandos en serie. Guardar la biblioteca base construida en AK antes de
medir el candidato. Para Hermes, definir HERMES_ROOT apuntando al árbol
compilado de la revisión fijada con ICU 74.

```sh
scripts/limit-load.sh cargo clippy -p negu-engine --features nano,fixed-handles --example vm_work_profile --example fixed_nano_sweep -- -D warnings
scripts/limit-load.sh cargo test --release -p negu-engine --features fixed-handles --test fixed_nano_runtime --test fixed_nano_zero_alloc
scripts/limit-load.sh bash benchmarks/experiments/al-ao.sh al
scripts/limit-load.sh python3 benchmarks/experiments/al-nano.py
scripts/limit-load.sh bash benchmarks/experiments/al-ao.sh mix
scripts/limit-load.sh cargo build --locked --release -p negu-engine --no-default-features --example minimal_host
scripts/limit-load.sh python3 benchmarks/experiments/al-ao-startup.py
scripts/limit-load.sh bash benchmarks/experiments/al-ao.sh am candidate
scripts/limit-load.sh python3 benchmarks/experiments/am-pairs.py benchmarks/results/al-ao/libnegu-base.so target/release/libnegu.so
scripts/limit-load.sh bash benchmarks/experiments/al-ao.sh an
scripts/limit-load.sh python3 benchmarks/experiments/an-persistent.py
scripts/limit-load.sh python3 benchmarks/experiments/an-aot.py
scripts/limit-load.sh bash benchmarks/experiments/al-ao.sh ao
scripts/limit-load.sh cargo test --manifest-path backends/negu-jit/Cargo.toml --test transition differential_same_image_and_budget -- --ignored
python3 benchmarks/experiments/al-ao-verify.py
python3 benchmarks/experiments/al-ao-report.py
```
