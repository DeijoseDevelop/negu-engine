# Piloto Android PM2.5 y PM6

[ADR-0130](../../../docs/adr/0130-piloto-android-retencion-y-costes.md).
Usar los prerrequisitos de [PM2](../pm2.md), las bibliotecas y los APK
de instrumentación PM2 recién generados. Se requiere un teléfono ARM64
por USB con el usuario principal y sin paquetes dev.negu preexistentes.
La aplicación se instala por variante y se retira al salir. El piloto
no borra logcat ni modifica ajustes del teléfono.

```sh
scripts/limit-load.sh platforms/android/pm6/build.sh
scripts/limit-load.sh platforms/android/pm6/run.sh
scripts/limit-load.sh python3 platforms/android/pm6/packages.py
```

El parámetro Gradle `-Ppm6` añade únicamente fuentes y una biblioteca
de prueba al APK de instrumentación. Se conserva la salida original de PM2.
El ejecutor coteja libnegu, el puente y las dos imágenes con ese APK,
y verifica el SHA-256 de la instalación. Bajo `target/portable/android/`
cada ejecución crea un directorio `pilot-*` con manifiesto, entorno,
registros, CSV y resumen. Para recalcular el resumen se ejecuta
`python3 platforms/android/pm6/report.py RUTA_DEL_DIRECTORIO`.

## Cómo leer las muestras

- Cada variante se instala una vez. Se lanzan tres instrumentaciones de
  tiempos y una de memoria, en ese orden. Antes del primer uso se leen
  los assets. Las filas before y first contienen heap Java ocupado en B,
  asignación nativa en B y PSS en KiB. First antepone la duración en ns
  de Negu.runNumber, incluida la carga de la biblioteca. El proceso ya
  contiene ART y el corredor de pruebas.
- En cada proceso se descartan diez iteraciones y se guardan cien.
  Las filas time contienen índice, alta de motor, carga y verificación NBC,
  creación de contexto, instalación, primera invocación, lote de cien llamadas
  C comprobadas, GC explícito, bytes de heap tras GC, finalizaciones,
  lote de cien llamadas JNI comprobadas, ejecución de control.nbc con
  dos callbacks y una promesa pendiente, y creación de una sesión Kotlin
  hasta su primera respuesta. Tiempos en ns. Los lotes usan number.nbc.
  La recogida explícita mide la duración de la llamada síncrona. El caso
  con callbacks incluye el programa completo. No aísla el coste de un cruce.
  Se comprueba un finalizador por contexto C, también en el calentamiento.
- Contexts contiene ronda, número de sesiones y las tres métricas de
  memoria antes y después de abrirlas e invocarlas. La diferencia incluye
  HandlerThread, colas y temporales. Se rota el orden 1/2/10 seis veces.
  Batch contiene lote, supervivientes de sesión, callback y buffer y las
  tres métricas tras solicitar GC y finalización tres veces. Cada lote
  observa cien sesiones con un ArrayBuffer de 64 KiB y jobs pendientes.
  Se comprueban los hilos y los contadores tras cerrar las sesiones.
  Los objetos se observan con referencias débiles hasta el fin de cada lote.
- El resumen usa mediana, IQR y percentiles por rango más próximo. Cada
  proceso se informa por separado. Los percentiles altos son descriptivos.
  El orden fijo, el calentamiento y el tamaño muestral impiden inferencias
  de superioridad y extrapolaciones a una aplicación release.
- `pm6-packages.csv` suma los APK de cada selección de Bundletool y sus
  flujos gzip independientes de nivel 9. Resta el control vacío de la misma
  API y ABI. Las columnas de componentes son longitudes sin comprimir.
  La simulación local no mide tráfico de Play ni almacenamiento total de ART.

## Primera ejecución en ARM64 · 1 de enero de 2027

Base `85df5a16e0734e296dc99f0a659ef88475bf7b3d` más la sonda de ADR-0130.
La biblioteca release de PM2 se compiló con rustc 1.97.1, el puente y
la sonda con Clang 19.0.1 del NDK 28.2.13676358 con -O2. JDK 17,
Gradle 8.13 y APK debug con AndroidJUnitRunner. Los hashes de las dos
bibliotecas y de las imágenes coincidieron con PM2. El manifiesto registra
las huellas de las sondas y los APK. Datos locales en
`target/portable/android/pilot-GQSgJLkx/`. El host usó limit-load.sh
en serie, cuota de un 75 % de un núcleo, prioridad 15, umbrales de 2 y
3 GiB, un trabajador y sin swap. Esos límites se aplican al controlador
Linux, no al teléfono.

Teléfono 25100RA69G, MT6789, Android 16 OS3.0.304.0.WPFMIDC, páginas
de 4096 B, 60 Hz, batería al 88 % por USB, 36,3–36,5 °C y estado térmico
0 en las muestras. Sin forzar CheckJNI. El primer uso de runNumber
duró 4,85 / 4,83 / 3,84 ms en Runtime y 7,01 / 3,68 / 4,67 ms en Compiler.
Son tres observaciones por variante, sin base para certificar arranque.

### Duración de las operaciones

Intervalo entre la menor y la mayor de las tres medianas de proceso en µs.
Cada mediana comprende 100 iteraciones. Los IQR, p95 y p99 por proceso
y métrica están en summary.csv junto a las muestras originales.

| Operación | Runtime | Compiler |
| --- | ---: | ---: |
| Carga NBC y verificación | 12,77–14,00 | 12,38–23,69 |
| Crear contexto C | 396,15–406,15 | 389,08–915,19 |
| Primera invocación instalada | 3,62–3,96 | 3,46–4,31 |
| 100 invocaciones C | 19,69–19,77 | 19,92–20,81 |
| 100 invocaciones JNI | 95,35–96,31 | 95,42–100,50 |
| Programa con dos callbacks | 111,92–125,58 | 112,96–126,42 |
| GC síncrono de number.nbc | 42,58–50,58 | 42,23–69,65 |
| Nueva sesión Kotlin hasta respuesta | 2398–3462 | 2307–2603 |

La primera serie de Compiler registró una mediana de 915,19 µs para
crear el contexto frente a 400,42 y 389,08 µs en las siguientes. Se conserva
la serie completa. Faltan procesos emparejados, más cargas y medición
de energía para una comparación.

### Memoria y retención

Mediana de seis diferencias respecto al proceso justo antes de abrir
las sesiones. La PSS incluye páginas compartidas y reutilización del
asignador. No equivale a los bytes asignados.

| Sesiones | Java en ambas (B) | Nativa Runtime (B) | Nativa Compiler (B) | PSS Runtime / Compiler (KiB) |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 32 768 | 211 504 | 211 536 | 32 / 32 |
| 2 | 65 536 | 423 008 | 423 072 | 68 / 65 |
| 10 | 327 680 | 2 115 104 | 2 115 424 | 534 / 535 |

En cada variante, 1000 sesiones, 1000 callbacks y 1000 envoltorios de
ArrayBuffer dejaron de ser alcanzables por las referencias débiles al
final de su lote. No se observaron hilos vivos ni identificadores del
puente al cerrar. En la sonda C se ejecutaron exactamente 330 finalizadores
por variante, incluidos 30 de calentamiento. Es un control independiente
de los buffers y callbacks Kotlin.

Entre el primer y el último lote la asignación nativa cambió de
12 650 464 a 12 643 632 B en Runtime y de 12 633 888 a 12 626 976 B en
Compiler. El heap Java creció 4096 B en ambos casos. La PSS pasó de
29 432 a 29 300 KiB y de 27 351 a 26 915 KiB. No se observa crecimiento
nativo sostenido en esta carga. No se ha atribuido cada asignación a
una pila nativa ni se han descartado fugas en otras rutas.

## Distribución API 36, 4 KiB

Incrementos en bytes respecto al control vacío, por separado para
[ARM64 físico de PM2](../pm2.md) y x86-64 en AVD temporal de 1536 MiB.
Se usaron los archivos de la misma selección de Bundletool. La columna
de disco suma los bloques asignados a los APK. Excluye datos, cachés
y optimización de ART.

| ABI | Variante | APK firmados | Gzip local | Bloques en disco |
| --- | --- | ---: | ---: | ---: |
| arm64-v8a | Runtime | 2 447 100 | 1 131 268 | 2 412 544 |
| arm64-v8a | Compiler | 3 036 924 | 1 388 730 | 3 006 464 |
| x86_64 | Runtime | 2 799 344 | 1 226 961 | 2 785 280 |
| x86_64 | Compiler | 3 553 008 | 1 518 428 | 3 538 944 |

Para repetir en el emulador usar
`scripts/limit-load.sh platforms/android/emulator.sh 4096 storage 36`.
Los registros locales están en `target/portable/android/storage-1536-api36-4096-CA9FoNmx`.
Se descartó un intento con un hash discrepante de Compiler leído mediante
`adb exec-out cat`. La causa no se aisló. En la repetición se verificó
el SHA-256 de los APK divididos en Android y tras extraerlos con adb pull.
Los bloques de 512 B fueron 32 en el control, 128 por base, 5344 y 6816
en las partes de ABI de Runtime y Compiler.

## Segunda campaña ARM64

[ADR-0131](../../../docs/adr/0131-perfilado-y-arranque-android.md).
1 de enero de 2027, base `b8d2939c6555e130a841c61edf4dbb92230e0d34`
más estos ejecutores. Mismo teléfono, herramientas, cuotas del controlador
y binarios de PM2 que en la primera campaña. Conservar los APK originales
identificados en [SHA256SUMS](../pm2/SHA256SUMS). Usar Trace Processor
v58.2 en PATH o indicar el ejecutable en TRACE_PROCESSOR. Desde la raíz,
sustituir las rutas de análisis por las que imprime cada ejecución.

```sh
scripts/limit-load.sh platforms/android/pm6/heap.sh
scripts/limit-load.sh python3 -B platforms/android/pm6/analyze_heap.py target/portable/android/heap-6ALUWrTJ
scripts/limit-load.sh platforms/android/pm6/release.sh
scripts/limit-load.sh python3 -B platforms/android/pm6/analyze_release.py target/portable/android/release-cmeg7Cg8
scripts/limit-load.sh platforms/android/consumer.sh 2
scripts/limit-load.sh platforms/android/pm6/rollback.sh
scripts/limit-load.sh platforms/android/pm6/native.sh
scripts/limit-load.sh platforms/android/pm6/background.sh
```

### Asignaciones nativas

Se descartó `heap-WIj7UpO7` por desbordamiento con intervalo de 4 KiB.
En `heap-6ALUWrTJ`, heapprofd con intervalo de 64 KiB, memoria compartida
de 32 MiB y bloqueo del cliente registró cortes cada 2 s durante 49 s
por variante, sin errores ni pérdida declarada. Los hashes de APK y
símbolos se cotejaron con el manifiesto de `pilot-GQSgJLkx`. Se utilizaron
las bibliotecas sin despojar y llvm-addr2line del NDK. Los CSV de marcos
conservan el proceso, instante, biblioteca, desplazamiento y saldo.

| Variante | Proceso | Cortes con marcos Negu | Asignado estimado (B) | Saldo final estimado (B) |
| --- | --- | ---: | ---: | ---: |
| Runtime | Pilot.memory | 10 | 407 818 752 | 0 |
| Runtime | SessionTest | 3 | 105 118 656 | 0 |
| Compiler | Pilot.memory | 11 | 407 360 000 | 0 |
| Compiler | SessionTest | 2 | 103 962 112 | 0 |

Pasaron las 32 pruebas, incluida la repetición de diez lotes de cien
cierres por variante y las rutas de imagen inválida, cuotas, cancelación
e hilo incorrecto. En Pilot.memory el marco más frecuente por bytes fue
`RawVecInner::finish_grow` (325 046 784 y 324 260 352 B respectivamente).
El saldo incluye el fin del proceso. El muestreo puede omitir asignaciones
pequeñas y la prueba no descarta fugas en sesiones de varias horas.

### Arranque y corriente

En `release-cmeg7Cg8` se abrió el APK universal R8 con `am start -W -S`.
Cada fila exigió COLD, PID distinto del anterior, estado correcto y
100/100 operaciones con resultado 42. Se separó la primera apertura.
TotalTime mide la actividad completa. Las series fueron sucesivas,
Runtime primero, sin perfilador, 60 Hz, USB, batería 89–88 %, 36,8–38,1 °C
y estado térmico 0. No son pares AB/BA.

| Variante | Primera (ms) | n posterior | Mediana (ms) | IQR | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Runtime | 1063 | 100 | 420,5 | 73 | 598 | 750 |
| Compiler | 686 | 100 | 386 | 55 | 463 | 492 |

En trazas separadas de 35 s se registraron diez segundos de reposo y
diez aperturas por variante. Las medianas de corriente de batería fueron
−231 000 y 215 000 µA en Runtime y −262 000 y 134 000 µA en Compiler
(reposo y actividad, respectivamente). Véase `summary.csv` para n y
dispersión. Perfetto indicó `power_rail_empty_packet` en ambas trazas.
Con carga USB y sin contadores por componente no se atribuyen julios
al motor. Sigue pendiente una medición con instrumentación de energía.

### Contrato, instalación y recuperación

- `native-BPkKIitP` ejecutó los clientes C11 y C++17 de PM0 en el shell
  Android con la biblioteca extraída del APK, NDK clang -O2 y hashes
  comprobados en destino. Pasaron control e interoperabilidad T0/T1.
  El contrato y la cola llena pasaron en la pila principal de 8 MiB y en
  un hilo con región de 1 MiB y página de guarda (1 047 744 B declarados).
  En `native-VGii1KuJ` pedir 1 MiB por atributo dio 1 068 224 B.
- `rollback-Y51hxobk` verificó los APK divididos de ambas variantes.
  La actualización de versionCode 1 a 2 conservó 42. StorageStatsManager
  informó 2 467 328 B de aplicación para Runtime y 3 057 152 B para
  Compiler, con 4096 B de datos y 0 B de caché en cada UID al consultar.
  Son instantáneas de la revisión 2. La reinstalación limpia de la 1
  recuperó los hashes originales y comenzó con 0. Se mantuvieron los AAR
  e imágenes. No se ensayó un descenso de versión que conserve datos.
- `background-h4NoXdf3` verificó CLOSED tras abrir inicio, desaparición
  del proceso mediante am kill y recuperación de 42 con otro PID en ambas
  variantes. No se alteraron ajustes globales ni se vació logcat.

Los directorios citados están bajo `target/portable/android/` fuera de Git.
Quedan abiertas la descarga real por tienda, las series emparejadas
independientes y la certificación del candidato.
