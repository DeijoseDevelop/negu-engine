# Plan maestro de Negu Engine · Rendimiento, memoria y arranque por perfil

**En ejecución · AG completada · AH siguiente.** Continuación del
[plan R–AF](plan-maestro-negu-rendimiento-y-madurez.md). Línea base publicada en
[benchmarks/ag-linea-base.md](../benchmarks/ag-linea-base.md) ([ADR-0114](adr/0114-ampliacion-laboratorio-y-suites-ag.md)). La meta es que una misma
versión de cada perfil complete el mismo trabajo que cada rival en menos tiempo,
con menos memoria y con una primera respuesta más rápida. Cada dictamen llevará
el nombre del rival, la suite, el formato, la plataforma y la configuración.

**Primera entrega.** Reproducir AF, separar el arranque del trabajo sostenido,
medir el heap y el coste por instancia de ambos motores y reservar cargas nuevas.
Antes de cambiar la VM, publicar cuánto de la diferencia se explica por el host,
la inicialización, las llamadas, las propiedades y las asignaciones.

[Metas](#metas-por-competidor) · [Brechas](#cuánto-hay-que-recortar) ·
[Protocolo](#cómo-se-acredita-una-ventaja) · [Etapas](#orden-de-ejecución) ·
[Primera campaña](#primera-campaña) · [Registro](#registro-de-cada-entrega)

Rigen la [especificación v4.0](../Negu%20Engine%20%E2%80%94%20Especificaci%C3%B3n%20T%C3%A9cnica%20de%20Arquitectura%20v4.0.pdf)
§§10–16 y 21–24, [AGENTS.md](../AGENTS.md) y los [contratos de perfil](perfiles.md).
AG–AQ ordenan el trabajo dentro de las fases vigentes. La Fase 7 sigue abierta.
Las optimizaciones son hipótesis que se probarán por separado. Cada decisión de
arquitectura, función, dependencia o cambio de formato seguirá su propio ADR.

## Metas por competidor

### Punto de partida medido

La [certificación AF](../benchmarks/certificacion-perfiles-af.md) congeló
`e6958cc29220149aec1be1d8b21db835611dc97b` en Linux x86-64, Ryzen 7 7730U,
`rustc 1.97.1`, bajo `run-limited.sh`. Cada cociente divide la mediana de Negu
por la del rival. Un valor menor que 1 favorece a Negu en tiempo o bytes.

| Pareja y entrada | Menor tiempo en las 10 base | Menor RSS en las 10 base | Arranque de proceso | Menor tiempo en las antiguas reservadas |
|---|---:|---:|---:|---:|
| Nano T0 / MicroQuickJS, bytecode | 2/10 | 4/10 | 1,474–1,527× | 0/3 |
| Core T1 / QuickJS-ng, bytecode | 2/10 | 2/10 | 1,573–1,597× | 0/4 |
| Full T1 / Static Hermes, bytecode | 3/10 | 10/10 | 0,459–0,509× | 4/4 |
| Core T1 / QuickJS-ng, fuente | 2/10 | 2/10 | 1,365× | Sin serie |
| Core T1 / Boa, fuente | 10/10 | 10/10 | 0,419× | Sin serie |
| Full T1 / Static Hermes, fuente | 3/10 | 10/10 | 0,410× | Sin serie |

En bytecode, las victorias de tiempo se confirmaron en dos sesiones con IC
simultáneos del 99,5 %. En fuente hubo una sesión de 15 pares y 50 para arranque.
El RSS histórico cuenta medianas menores. En AF, la prueba Nano/XS desde fuente
fue inválida porque Nano consume bytecode externo. Faltan JerryScript y las tres
referencias de Performance. El [piloto T2](adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md)
midió 0 % de cobertura invocable desde el host en las diez base y en AC6.

### Objetivos finales propuestos

Los márgenes de la tabla son **metas de ingeniería**. Para QuickJS-ng se
conservan las cuatro hipótesis de §22. Los demás márgenes se proponen para este
ciclo. Se congelan antes de medir y se aplican por carga, sin promediar rivales.

| Perfil y rival | Entrada de certificación | Tiempo total máximo | Trabajo/s mínimo | Arranque y primera respuesta máximos | RSS pico máximo | Heap pico / memoria incremental máximos |
|---|---|---:|---:|---:|---:|---:|
| Nano / MicroQuickJS | Bytecode | 0,95× | 1,15× | 0,85× | 0,90× | 0,85× / 0,85× |
| Nano / Moddable XS | Precompilado equivalente | 0,95× | 1,15× | 0,85× | 0,90× | 0,85× / 0,85× |
| Nano / JerryScript | Precompilado equivalente | 0,95× | 1,15× | 0,85× | 0,90× | 0,85× / 0,85× |
| Core / QuickJS-ng | Bytecode y fuente por separado | 0,95× | 1,20× | 0,70× bytecode, 0,85× fuente | 0,90× | 0,70× / 0,75× |
| Core / Boa | Fuente | 0,80× | 1,20× | 0,80× | 0,80× | 0,85× / 0,85× |
| Full / Static Hermes | Bytecode y fuente por separado | 0,95× | 1,15× | 0,70× | 0,80× | 0,85× / 0,85× |
| Performance / V8 | Fuente, JIT de producción | 0,95× | 1,10× | 0,85× | 0,85× | 0,90× / 0,90× |
| Performance / JavaScriptCore | Fuente, JIT de producción | 0,95× | 1,10× | 0,85× | 0,85× | 0,90× / 0,90× |
| Performance / SpiderMonkey | Fuente, JIT de producción | 0,95× | 1,10× | 0,85× | 0,85× | 0,90× / 0,90× |

**Alcance de cada columna**

- **Tiempo total y RSS.** Nano, Core y Full deben ganar las diez cargas base
  (`startup` usa su margen propio de tiempo), las seis de `extended`, cuatro
  programas persistentes de desarrollo y cuatro aplicaciones nuevas de
  validación. Nano ejecuta cinco de las seis extendidas. Excluye solo
  `promises-burst` por contrato y conserva una prueba de rechazo. Los antiguos
  umbrales de 6/10, 6/10 y 7/10 son hitos intermedios.
- **Trabajo sostenido y heap.** Usar los ocho programas completos, todos
  con una operación repetible. Medir el heap durante creación,
  instalación y ejecución. Para trabajo fijo, 1,20× de trabajo/s equivale a
  consumir como máximo 1/1,20 del tiempo por operación.
- **Arranque.** Exigir el margen tanto en el proceso frío de `startup` como en
  la primera respuesta de un contexto nuevo en un host ya iniciado. Medir también
  la primera respuesta de cada aplicación con el mismo margen. El tiempo total
  incluye finalización y vaciado de trabajos pendientes.
- **Memoria incremental.** Comparar 100 instancias aisladas vacías y 100 con la
  misma aplicación instalada de forma independiente, para cada uno de los ocho
  programas. Medir además 1 y 10 para separar coste fijo y pendiente. Informar
  por separado la imagen compartida. Si 100 instancias exceden el límite del
  equipo, detener el ensayo y dejar esa cifra pendiente sin extrapolar.
- **Performance.** Acotar la meta externa a `startup` y los ocho programas
  completos anteriores, en cada motor por separado. Incluir el calentamiento
  y la compilación JIT en el total. Publicar también las diez base como control.
  El reto de superar el trabajo/s en esos casos es experimental. El MVP de §22
  admite investigar eficiencia en cargas concretas sin competir por el máximo
  universal de un JIT.

Si falta un adaptador equivalente, una medición o una arquitectura, esa celda
queda **sin evidencia**. Si hay un fallo de ejecución, queda **fallida**. Solo
se declara superado un rival cuando se cumplen las tres dimensiones en toda la
matriz acordada para él. Se publican también las victorias parciales por carga.

## Cuánto hay que recortar

Para orientar las primeras optimizaciones, tomar el peor cociente de medianas
de las dos sesiones AF en bytecode. El recorte requerido sobre el propio Negu
es `máx(0, 1 − meta / cociente)`. Es una estimación con el rival fijo, sin
considerar la incertidumbre. AG recalculará la tabla con la nueva línea base.

| Carga | Nano / MicroQuickJS | Core / QuickJS-ng | Full / Static Hermes |
|---|---:|---:|---:|
| `startup` | 44,3 % | 56,2 % | Conservar |
| `fibonacci` | 52,8 % | 48,7 % | 59,0 % |
| `arithmetic-loop` | 41,4 % | 55,1 % | 27,9 % |
| `string-build` | Conservar | 37,3 % | 27,9 % |
| `array-ops` | Conservar | Conservar | Conservar |
| `object-shapes` | 53,7 % | Conservar | 53,7 % |
| `closures` | 60,7 % | 58,7 % | 53,7 % |
| `app-bundle` | 53,1 % | 44,7 % | Conservar |
| `richards` | 71,0 % | 30,7 % | 74,3 % |
| `deltablue` | 63,0 % | 23,0 % | 67,2 % |

En memoria, los mayores recortes estimados de RSS entre las diez base son
**43,7 %** en `closures` para Nano y **58,4 %** en `string-build` para Core.
Full ya queda por debajo de 0,80× de RSS en las diez base precompiladas.
Todavía faltan las sondas equivalentes de heap e instancias.

**Regla de prioridad.** Calcular por carga los milisegundos y KiB que faltan
para la meta. Multiplicar la fracción de coste atribuida a cada operación por
el ahorro observado en su prototipo. Si eliminar todo ese coste no cierra la
brecha, investigar también la siguiente fuente de coste. Evitar sumar ahorros
solapados. Por ejemplo, el GC ocupó entre 0 y 0,77 % en las cargas reales de
[AD](../benchmarks/etapa4-ab-ad-ae.md) a 64 MiB. Optimizar solo el colector
dejaría prácticamente intacta la diferencia de `richards`.

## Cómo se acredita una ventaja

1. **Congelar el experimento.** Registrar SHA, árbol limpio, binarios y hashes,
   toolchains y opciones, CPU, SO, arquitectura, frecuencia, biblioteca estándar,
   enlazado y dependencias, cuotas, zona horaria, entradas y salidas. Partir de
   [engines.toml](../benchmarks/engines.toml). Cada cambio de revisión, cuota,
   modo o host obliga a repetir la referencia. Conservar AF como histórico.
2. **Hacer el mismo trabajo.** Contrastar resultados, excepciones y efectos
   con un oráculo independiente y T0. Verificar el mismo número de operaciones,
   tareas, cruces al host y bytes procesados. Una salida truncada, un OOM o un
   par inválido impiden acreditar la serie. Conservar el motivo y repetir la
   serie completa tras corregir la causa.
3. **Separar las entradas.** Fuente contra fuente, precompilado contra
   precompilado y AOT en serie propia. Medir compilación externa y tamaño del
   artefacto aparte. En cambios de VM usar el mismo `.nbc` verificado. En
   cambios de compilador fijar el runtime y comparar ambos artefactos. En el
   cierre, cada motor produce su propia imagen de distribución.
4. **Emparejar procesos.** Dos sesiones independientes S1 y S2 con orden AB/BA
   equilibrado, semillas distintas prefijadas, un calentamiento externo y al
   menos 30 pares por carga y 100 por arranque. Para programas persistentes,
   una instancia nueva por proceso, un calentamiento interno fijo y un lote
   idéntico de operaciones por motor. Fijar los tamaños en un piloto ajeno a
   la certificación. La unidad de remuestreo es el par de procesos completo.
5. **Cuantificar la incertidumbre.** Publicar muestras, mediana, IQR, p95,
   p99, IC del 95 % y simultáneos por familia preinscrita de cargas para cada
   pareja, plataforma, modo y métrica. Usar al menos 10 000 remuestreos y
   Bonferroni `1 − 0,05/m` para `m` contrastes, con `m ≥ 10`. Aumentar los
   remuestreos para disponer de al menos 25 en cada cola corregida. Para
   acreditar una meta exigir en **ambas sesiones** el extremo desfavorable
   del IC simultáneo dentro del umbral, superior para tiempo/bytes e inferior
   para trabajo/s. Una mediana favorable por sí sola queda inconclusa.
6. **Proteger lo ganado.** Comparar contra el último candidato aceptado y
   contra AG por perfil. Investigar subidas de más del 3 % en tiempo, memoria
   o tamaño y del 5 % en p95 de primera respuesta. Retirar o aislar cambios
   con regresión confirmada hasta justificar el intercambio por ADR. Proteger
   las victorias AF incluso si el objetivo externo deja margen. Con pocas
   muestras, etiquetar p99 como descriptivo y ampliar la campaña antes de decidir.
7. **Evitar sobreajuste.** Prohibir rutas dependientes del nombre, contenido o
   resultado de una carga. Usar instrumentación para diagnosticar y retirarla
   para cronometrar. Registrar su coste con el mismo binario y contadores
   apagados. Conservar por separado mediciones del host mínimo y de la CLI.

Para los recuentos **intermedios** de tiempo y RSS se exige una mediana al
menos un 5 % menor y límite superior simultáneo inferior a 1 en S1 y S2.
Para el dictamen **final** se aplica la regla más exigente del punto 5 al
margen de cada columna. Si el intervalo cruza el umbral, la meta queda
inconclusa. Si cae por completo en el lado desfavorable, queda incumplida.
La siguiente campaña deberá fijar otra vez tamaño de muestra y semillas antes
de empezar. Conservar todos los intentos.

### Qué debe medir el laboratorio

| Pregunta | Medición y controles |
|---|---|
| ¿Qué paga el usuario al abrir el proceso? | Tiempo de `fork/exec` a salida y RSS máximo con [rss-run](../benchmarks/loaders/rss-run.c). Medir un ejecutable vacío y el host sin JS. Vigilar el suelo de RSS del lanzador. Publicar totales sin restar esos controles. Distinguir proceso nuevo de caché de archivos fría. |
| ¿Qué paga una integración? | En hosts equivalentes, desde antes de crear la instancia hasta el primer resultado comprobable. Separar lectura, compilación, verificación, inicialización, instalación, ejecución, `poll_jobs` y destrucción. Medir primer uso y segundo uso de cada builtin diferido. |
| ¿Qué rinde en régimen? | Operaciones correctas por segundo, CPU por operación, latencias, asignaciones y pausas. Registrar además el total desde arranque. Muestrear durante al menos 5 minutos en las pruebas de retención, con la misma demanda y límites. |
| ¿Dónde se gasta la memoria? | Máximo RSS del proceso, PSS y `Private_Dirty` en puntos sincronizados. Instrumentar asignación, liberación y tamaño vivo con la misma definición de heap gestionado. Separar reserva, compromiso, pico antes de GC, vivos tras GC, memoria nativa y código ejecutable. Un muestreo periódico solo acota el pico por abajo. |
| ¿Cuánto cuesta aislar una aplicación? | `(Private_Dirty con N instancias − host vacío) / N` tras estabilizar y recoger, dos ciclos crear/destruir. Igualar aislamiento, objetos globales, bibliotecas y política de compartición. Distinguir contextos dentro de un runtime de runtimes independientes. |
| ¿Qué se distribuye? | Bytes de host mínimo, CLI, biblioteca estática, dinámica, dependencias y bytecode, por separado. Comparar `release` con `release` y `release-size` con `release-size`. Para dispositivos, añadir flash, RAM estática, pila máxima y buffer efectivo. |

## Orden de ejecución

| Etapa | Depende de | Resultado que permite decidir |
|---|---|---|
| [AG](#ag-laboratorio-y-línea-base) | AF | Comparaciones válidas, series persistentes y casos reservados |
| [AH](#ah-arranque-y-primera-respuesta) | AG | Aislar y reducir el coste de abrir un programa |
| [AI](#ai-memoria-por-instancia-y-asignaciones) | AG, repetir tras AH | Reducir memoria fija, picos y retención |
| [AJ](#aj-despacho-llamadas-y-bucles) | AG | Menos trabajo por llamada e iteración en T0 y T1 |
| [AK](#ak-propiedades-colecciones-y-compilador) | AJ y mediciones de AI | Acercar los programas intensivos al coste de cada rival |
| [AL](#al-nano) · [AM](#am-core) · [AN](#an-full) | AH–AK de cada perfil | Cerrar las diferencias restantes sin cambiar el contrato |
| [AO](#ao-performance) | AG, AJ, AK y controles de AP | Rentabilidad de T2 por destino y comparación externa condicionada |
| [AP](#ap-corrección-y-portabilidad) | Desde AG, en cada entrega | Semántica, recursos y plataformas verificadas |
| [AQ](#aq-certificación-independiente) | Candidato congelado y AP por destino | Veredicto independiente por pareja y dimensión |

Cada casilla representa un experimento con informe, incluso si se descarta el
prototipo. Los objetivos intermedios se miden contra el mismo perfil congelado
en AG, salvo referencia explícita. AH–AK se aplican a Nano, Core y Full.
En AO la referencia interna es T1. Si una etapa queda corta, documentar el
residuo, cambiar la hipótesis y repetir la parte afectada. Puede avanzar trabajo
independiente. Una brecha abierta impide certificar esa pareja.

### AG. Laboratorio y línea base

- [x] **AG1.** Congelar una compilación limpia y repetir las series de AF con
  [`paired`](../benchmarks/lab/src/paired.rs). Incluir las seis extendidas
  compatibles y dos sesiones también desde fuente. Conservar el límite de
  64 MiB de MicroQuickJS, `qjs-bcrun`, `hermesc -O` y la procedencia de Hermes.
  Medir aparte hosts mínimos simétricos. Registrar el hash del cargador real,
  del compilador de bytecode y de la imagen, además del ejecutable principal.
- [x] **AG2.** Ampliar el laboratorio con IC simultáneos de RSS, heap, memoria
  incremental, primera respuesta y trabajo/s. Actualmente `paired` publica
  `rss_ci95` y corrige el tiempo. Probar datos idénticos, mejora conocida,
  regresión, par incompleto, denominador cero y memoria enmascarada por el
  lanzador. Reproducir las medianas de los informes AF a partir de los pares.
- [x] **AG3.** Extender [phase_bench](../crates/negu-engine/examples/phase_bench.rs)
  y [multi_instance](../crates/negu-engine/examples/multi_instance.rs) con
  adaptadores externos. Empezar por QuickJS-ng. Contabilizar bytes solicitados
  y liberados y validar el máximo con una traza conocida. Marcar pendientes los
  motores que mezclen heap, compilador y memoria nativa sin poder separarlos.
- [x] **AG4.** Fijar cuatro programas persistentes de desarrollo que procesen
  lotes de reglas, JSON, eventos de un plugin con estado y llamadas reales
  host↔JS. Definir entrada, trabajo por lote, comprobación final y reinicio de
  estado. Añadir promesas y reactividad en Core/Full como controles. El actual
  `host-calls` mide llamadas a `print`. Evitar E/S en la sonda de la ABI.
  Adaptar `deltablue` en un ensayo separado si se reutiliza el contexto.
- [x] **AG5.** Sellar cuatro aplicaciones distintas antes de optimizar.
  Guardar hashes, oráculos, versiones, configuraciones y denominadores en el
  manifiesto. Seleccionar trabajo real con entradas ajenas al desarrollo,
  compatible con el subconjunto de Nano. Cubrir transformación de datos,
  lógica con objetos, texto y una integración con el host. Validar compatibilidad
  sin difundir tiempos a quienes optimizan.
  Abrirlas solo en AQ. Las cuatro reservadas de AF pasan a ser controles públicos.
- [x] **AG6.** Fijar revisiones, licencias, opciones y formatos de XS,
  JerryScript, V8, JavaScriptCore y SpiderMonkey. Validar adaptadores con
  programas completos. Si un motor carece de formato intercambiable, comparar
  hosts con imágenes equivalentes producidas por cada cadena, o dejar pendiente
  esa pareja. Conservar series sin JIT separadas cuando estén disponibles.
- [x] **AG7.** Atribuir coste con [vm_work_profile](../crates/negu-engine/examples/vm_work_profile.rs),
  `Tier1Stats`, perfiles de asignación y código máquina. Separar globales y
  locales, llamadas directas y capturadas, métodos propios y heredados, formas
  estables y cambiantes, y lectura frente a materialización de cadenas.

**Salida.** Dos sesiones completas por serie disponible, cero pares inválidos,
100 % de resultados cotejados y una fila por métrica ausente con su causa.
Exigir error de la sonda de bytes ≤ 1 % sobre la traza de calibración y explicar
al menos el 90 % del tiempo de pared del arranque en los hosts instrumentados.
Entregar el coste por operación y las tres fuentes de ahorro principales por perfil.

### AH. Arranque y primera respuesta

El [informe AH–AK](../benchmarks/ah-ak.md) consolida resultados y puertas cumplidas/parciales de `ADR-0115`–`ADR-0118`.

- [x] **AH1.** Medir cargador, bibliotecas dinámicas, fallos de página,
  argumentos, lectura, inicialización y salida. Comparar enlace y eliminación de
  secciones sin uso en builds reproducibles. Conservar la misma distribución
  al medir velocidad, arranque y RSS. Si el suelo del host supera la meta,
  abrir una tarea de empaquetado y seguir publicando el total de la CLI.
- [x] **AH2.** Desglosar `VmContext::initialize`, `AtomTable::with_builtins`
  y `bootstrap_with_library`. Ensayar descriptores inmutables generados,
  índices de átomos precomputados y construcción por lotes de prototipos.
  Compartir exclusivamente datos inmutables. Mantener identidad y mutaciones
  aisladas por contexto.
- [x] **AH3.** Probar materialización diferida de grupos de intrínsecos poco
  usados. Medir primer acceso, enumeración, reemplazo y borrado antes del
  primer acceso, descriptores, `freeze`, reentrada y OOM. Descartarla si cambia
  el comportamiento observable o traslada el coste a la primera petición.
- [x] **AH4.** Reducir copias desde el host al `Arc<[u8]>`, reservas y recorridos
  repetidos al instalar módulos. Reutilizar la imagen ya verificada dentro de
  su tiempo de vida. Mantener verificación completa de bytes externos, límites
  de perfil, compatibilidad v1.0–1.2 y handles generacionales.

**Salida.** Recortar ≥ 25 % del arranque de proceso en Nano y ≥ 35 % en Core,
≥ 30 % de creación e instalación en ambos y ≥ 20 % en Full. Preservar en Full
un arranque precompilado ≤ 0,60× de Hermes. Comprobar `startup`, `app-bundle`,
`rules-short` y la primera operación de cada programa persistente.
*Estado (`ADR-0115`, `f5b5178`; cierre `ADR-0118`):* cumplidos creación e
instalación (`−47,0 % / −59,4 % / −60,0 %`) y Full `startup` vs. Hermes
(`0,382–0,399×`); parcial el arranque CLI total (Nano `0,876–0,888×`, Core
`0,776–0,784×`, Full `0,808–0,824×` vs. AG), pendiente de AL1/AM1.

### AI. Memoria por instancia y asignaciones

- [x] **AI1.** Inventariar tamaño, longitud, capacidad, alineación y páginas
  tocadas por átomos, shapes, objetos, handles, marcos, raíces, módulos, IC y
  colas. Medir en vacío, después de la primera respuesta y tras liberar.
  Separar costes del asignador de bytes útiles y de páginas de código.
- [x] **AI2.** Probar tablas base inmutables con cambios locales, almacenamiento
  pequeño para propiedades frecuentes y reserva diferida de tablas raras.
  Acotar pools por bytes, recortar capacidad en puntos seguros y medir el
  coste de volver a crecer. Comparar 1/10/100 contextos en dos ciclos.
- [x] **AI3.** Medir profundidad, hojas retenidas, copias y aplanado de ropes.
  Ensayar construcción por bloques, lectura secuencial sin materializar toda
  la cadena, reutilización de buffers temporales y cortes que liberen padres
  grandes. Preservar UTF-16, sustitutos aislados, hash e igualdad.
- [x] **AI4.** Reducir objetos temporales de JSON, reacciones de promesas y
  continuaciones de `await`. Verificar orden FIFO, captura de errores,
  cancelación, raíces, referencias débiles y ephemerons. Repetir un millón
  de suspensiones en cuatro ventanas y registrar vivos, picos y pausas.
- [x] **AI5.** Barrer límites de heap, presión y umbrales del *mark-and-sweep*
  actual. Comparar coste por asignación, supervivencia, ocupación y pausas.
  Separar saturación por conjunto vivo de fragmentación y de retención.

**Salida.** Reducir ≥ 20 % el pico de heap en tres de los cuatro programas
persistentes por perfil y ≥ 25 % el RSS de `string-build` en Core. Para 100 Core
vacíos, bajar de los 269,36 KiB/ctx de AF a ≤ 200 KiB/ctx bajo condiciones
equivalentes. En todos los perfiles exigir crecimiento de vivos tras GC ≤ 2 %
entre la segunda y la cuarta ventana de carga estacionaria y cero raíces
huérfanas. Repetir los controles de arranque de AH.
*Estado (`ADR-0116`, `fc16eda`; cierre `ADR-0118`):* cumplidos 3/4 persistentes
(`−30,3 %` a `−62,5 %` en los 3 perfiles), RSS `string-build` Core
(`0,676–0,678×`), 100 Core vacíos (`155,44 KiB/ctx`, ciclo 2 `160,36 KiB/ctx`)
y `ai4_await_four_windows` (`0,00 %`); prueba larga de 5 min
(`stationary_rules`, `#[ignore]`) pendiente de ejecución dedicada.

### AJ. Despacho, llamadas y bucles

- [x] **AJ1.** Auditar de nuevo `dispatch_until`, saltos, derrames y tamaño
  de código. Medir pares de instrucciones frecuentes. Probar fusiones internas
  reversibles con destinos de salto, excepciones y depuración preservados.
  Cobrar las instrucciones originales y mantener puntos de interrupción y GC.
- [x] **AJ2.** Medir el coste residual de `push_call_from_regs_with_nt`,
  copia de argumentos, inicialización de registros y retorno. Evaluar ventanas
  de registros para llamadas ordinarias y aridades frecuentes. Conservar
  `CallFrame ≤ 48 B`, rutas lentas y reconstrucción exacta de marcos.
- [x] **AJ3.** Separar creación de closures, captura, llamada indirecta y
  lectura de celdas. Ensayar capturas inmutables por valor solo con prueba de
  equivalencia. Mantener celdas compartidas en variables mutables, TDZ, recursión
  y accesos dinámicos. Probar escape, suspensión y reentrada desde el host.
- [x] **AJ4.** Reducir lecturas repetidas de globales y conversiones en bucles
  con guardas de época, aritmética entera comprobada y salida genérica.
  Verificar overflow, `-0`, NaN, infinitos, BigInt, coerciones observables y
  cambios de tipo. Revisar ensamblador y tamaño antes de ampliar rutas en línea.

**Salida.** En cada perfil, reducir ≥ 25 % el tiempo de `fibonacci` y
`closures`, ≥ 20 % en `arithmetic-loop` y ≥ 15 % en `richards` o `deltablue`.
Publicar ns por llamada, despachos por iteración y bytes por captura. Comparar
T0 con T0 y T1 con T1 sobre los mismos bytes, incluyendo T1 con IC desactivadas.
*Estado (`ADR-0117`, `463b89a`):* parcial frente a metas aspiracionales sin
cambio de ISA (`fibonacci` Nano S2 `0,565×`, Core/Full `0,865–0,921×`;
`closures` `0,882–0,935×`; `arithmetic-loop` `0,926–0,969×`; `deltablue`
`0,892–0,931×`), con `budget=0` en `0 B` y cero regresiones de pared.

### AK. Propiedades, colecciones y compilador

- [x] **AK1.** En `richards` y `deltablue`, medir coste de aciertos y fallos,
  transiciones, desbordamientos y cadenas de prototipos. Ensayar caché de
  resolución de método y llamada con guardas de receptor, propietario,
  identidad de la función y época. En T1 comparar presupuestos y expulsión por
  beneficio medido. Mantener T0 sin tablas adaptativas.
- [x] **AK2.** Reducir búsquedas y asignaciones de objetos con la misma secuencia
  de propiedades. Probar plantillas inmutables de literales y accesos densos
  con salida ante huecos, propiedades heredadas, proxies y descriptores.
  Proteger estabilidad de ordenación y mutaciones del comparador. Incluir
  iteración viva, borrado y reinserción en `Map` y `Set` donde estén disponibles.
- [x] **AK3.** Perfilar lexer, parser, HIR, generación, constantes y codificación
  con [compile_profile](../crates/negu-engine/examples/compile_profile.rs).
  Reducir copias de identificadores, temporales y registros muertos. Extender
  el plegado puro y la eliminación de movimientos solo con flujo de control
  probado. Comparar con `compile_to_nbc_reference` y auditar mapas y saltos.
- [x] **AK4.** Repetir el perfil por sitio con las mejoras combinadas. Medir
  interacción entre tamaño de código, presión de IC y memoria. Volver a medir
  con cada cambio desactivado por separado y retirar los que ya no aportan.
- [x] **AK5.** Si queda por recortar más de un 30 % en una carga tras AK4,
  evaluar cambios de mayor alcance antes de seguir ajustando instrucciones
  aisladas. Para exceso de despachos, comparar bloques de bytecode especializado
  con secuencias fusionadas en el compilador. Para exceso de tráfico de memoria,
  agrupar campos usados juntos y eliminar temporales solo cuando se demuestre
  que no escapan y que su identidad es inobservable. Validar depuración, GC y
  cuotas. Exigir un ADR antes de adoptar cualquier cambio de ISA.

**Salida.** Frente a AG, reducir ≥ 30 % el tiempo de `richards` y `deltablue`
por perfil, ≥ 25 % en `object-shapes` para Nano y Full y ≥ 20 % la compilación
de `app-bundle` en Core y Full. Conservar las tres victorias de `array-ops`.
Publicar el objetivo pendiente por carga antes de abrir AL, AM y AN.
*Estado (`ADR-0118`):* cumplidas `array-ops` 3/3 (Nano `0,586×/0,576×`, Core
`0,727×/0,727×`, Full `0,342×/0,340×`), nueva victoria Core `object-shapes` vs.
`quickjs-ng` (`0,738×/0,714×`), paridad SHA-256 exacta en 8 `.nbc`, `0`
regresiones en Test262 (`13 706` / `29 506` / `29 506`) y tabla AK5 de brechas
`> 30 %`. Parciales sin cambio de ISA: `richards` (`0,841–0,913×`), `deltablue`
(`0,834–0,853×`), `object-shapes` S1∧S2 Nano/Full (`0,759–0,840×` /
`0,719–0,821×`) y `app-bundle` compilación (`−9,5 %` compacto / `−14,4 %` debug
aislado; `−16,7 %` compacto final); compromiso Nano `arithmetic-loop`
(`1,038×/1,059×`) asignado a AL2.

### AL. Nano

[Primera campaña AL–AO](../benchmarks/al-ao.md) · [ADR-0119](adr/0119-medir-minimos-de-fixed-nano.md).
AL1 y AL2 permanecen abiertos. El host mínimo excede la referencia de tamaño
de AF. En AL3 se cubren las once cargas de escritorio sin extrapolar a placas.

- [ ] **AL1.** Separar coste de arranque del ejecutable y de T0. Medir símbolos,
  reubicaciones, páginas ejecutadas y caminos fríos. Probar tablas constantes
  de la biblioteca esencial, inicialización por demanda y menores reservas
  iniciales según AI. Preservar `no_std`, T0 sin IC y compilador externo.
  - [x] Separar arranque, contar símbolos y reubicaciones y ensayar la reserva de 192 átomos.
  - [ ] Medir páginas ejecutadas y rutas frías. Probar tablas constantes e inicialización diferida.
- [ ] **AL2.** Enlazar los resultados de AJ y AK con la mezcla de instrucciones
  de Nano. Reducir indirecciones en llamadas simples, lectura de propiedades
  propias y acceso a registros. Medir el efecto de cada variante en tamaño,
  pila y caché de instrucciones. Proteger `string-build` y `array-ops`.
  - [x] Medir la mezcla T0 y cribar dos variantes con pila de 1 MiB y controles de salida.
  - [ ] Variar la fase del muestreo, reducir indirecciones y medir pila máxima y caché de instrucciones.
- [x] **AL3.** Ejecutar [fixed_nano_sweep](../crates/negu-engine/examples/fixed_nano_sweep.rs)
  entre 32 y 512 KiB y buscar el mínimo por carga compatible. Separar memoria
  del host, verificador y buffer. Probar un buffer insuficiente, recuperación,
  cero asignaciones globales y `check-nano-symbols.sh`. Medir en placa antes
  de hacer afirmaciones sobre dispositivos concretos.

**Hito intermedio.** Frente a MicroQuickJS, ≥ 6/10 victorias de tiempo,
≥ 7/10 de RSS, arranque ≤ 1,00× y ≥ 3/5 extendidas en tiempo. Mantener el
host mínimo `release-size` ≤ 782 952 B en el entorno AF o ≤ la base AG
equivalente. Registrar XS y JerryScript por separado.

**Salida.** Alcanzar las metas de Nano en las 10 base, 5 extendidas y 4
persistentes de desarrollo por rival. Enviar a AQ la ruta dinámica. La ruta
`FixedNano` tendrá su propia ficha de cobertura, bytes, tiempo y arranque.

### AM. Core

[Diagnóstico AM](../benchmarks/al-ao.md#am-core) · [ADR-0120](adr/0120-acotar-reservas-de-ic-y-argumentos.md).
Se midieron las fases de arranque y la ABI C en dos series de frontera.
Quedan las comparaciones por rival y el impacto de las IC en programas largos.

- [ ] **AM1.** Atacar la diferencia con `qjs-bcrun` tanto en la CLI como en
  hosts equivalentes. Medir el coste de mantener el compilador vinculado,
  la lectura de imágenes y la inicialización de la biblioteca moderna.
  Medir `runtime-only` como opción embebida independiente.
  - [x] Medir CLI, hosts mínimos, runtime-only y qjs-bcrun en 100 lanzamientos por fila.
  - [ ] Aislar el coste de vincular el compilador con binarios de la misma revisión y repetir el contraste.
- [ ] **AM2.** Optimizar `closures`, bucles aritméticos y cadenas según el
  coste residual de AJ–AK. Ajustar la reserva de IC a sitios activos y eliminar
  trabajo duplicado entre acceso a propiedad y llamada. Verificar programas
  polimórficos, cambios de prototipo y desactivación por presupuesto.
  - [x] Reducir la reserva inicial de IC a 16 entradas y verificar polimorfismo, colisiones y presupuesto cero.
  - [ ] Eliminar trabajo duplicado entre acceso y llamada y confirmar el impacto en cierres, bucles y cadenas.
- [ ] **AM3.** Medir cruce C vacío, paso de valores, excepciones, reentrada,
  reutilización de `InstalledProgram`, drenado de trabajos y destrucción.
  Reducir copias y asignaciones de frontera manteniendo ABI 1.2 y clientes
  heredados. Contrastar con QuickJS-ng y validar el modo fuente frente a Boa.
  - [x] Completar las dos series de nueve sondas C y validar ABI 1.2 y clientes heredados.
  - [ ] Contrastar la frontera con QuickJS-ng y validar fuente frente a Boa.

**Hito intermedio.** Frente a QuickJS-ng en bytecode, ≥ 6/10 victorias de
tiempo y RSS, arranque ≤ 1,00× y ≥ 4/6 extendidas en tiempo. Exigir además
≥ 10 % más trabajo/s en tres programas persistentes. Conservar 10/10 en
tiempo y RSS desde fuente frente a Boa.

**Salida.** Cumplir por separado las filas de QuickJS-ng y Boa en los
conjuntos de desarrollo. Demostrar frente a QuickJS-ng ≥ 30 % menos pico de
heap, ≥ 25 % menos memoria incremental, ≥ 30 % menos arranque precompilado
y ≥ 20 % más trabajo/s en las series especificadas. Repetir en AQ.

### AN. Full

[Diagnóstico AN](../benchmarks/al-ao.md#an-full) · [ADR-0121](adr/0121-comparar-full-con-imagenes-verificadas.md).
Cuatro imágenes idénticas en T1, ciclo de depuración validado y dieciséis
combinaciones AOT con paridad. Pendiente ampliar la matriz con herramientas.

- [x] **AN1.** Comparar Core y Full con el mismo T1 y las mismas imágenes,
  primero en reposo y después con observación, perfiles y depuración activos.
  Mantener mapas, puntos de interrupción y metadatos fuera de la ruta común
  cuando estén inactivos. Validar activar, pausar, reanudar y retirar.
  - [x] Comparar cuatro imágenes idénticas en T1 y validar pausa, reanudación y retirada de herramientas.
  - La comparación en reposo de las diez cargas corresponde al hito del 5 %.
- [ ] **AN2.** Concentrar las siguientes iteraciones en `richards`,
  `deltablue`, `fibonacci`, `object-shapes` y `closures`. Probar resolución
  de métodos heredados, reducción de temporales y reutilización de registros.
  Medir el efecto combinado de AJ y AK en las otras dos cargas perdedoras,
  `string-build` y `arithmetic-loop`.
  - [x] Medir en T1 richards, fibonacci, object-shapes y arithmetic-loop con herramientas apagadas y activas.
  - [ ] Ensayar métodos heredados, temporales y registros y completar la matriz de cargas.
- [ ] **AN3.** Comparar eventos, reactividad, serialización y un plugin de larga
  duración en hosts equivalentes con Hermes. Registrar primera respuesta,
  p95 entre eventos, pausas, memoria retenida y trabajo/s. Mantener cualquier
  adaptador de Elur fuera del motor.
  - [x] Verificar 120 oráculos y medir primera respuesta, p95 por lote, memoria tras GC y trabajo por segundo.
  - [ ] Medir pausas y p95 entre eventos individuales y prolongar la ejecución del plugin.
- [x] **AN4.** Auditar AOT LLVM y Cranelift por separado, con la misma entrada
  y optimización. Publicar compilación, enlace, tamaño, funciones nativas,
  retornos al intérprete y punto de amortización. Conservar las 8/8 de AF3
  con salida idéntica y cero retornos al intérprete. Una victoria AOT solo
  contará frente a otra cadena nativa equivalente.

**Hito intermedio.** Frente a Static Hermes en bytecode, ≥ 7/10 victorias
de tiempo, 10/10 de RSS, arranque ≤ 0,60× y 6/6 extendidas en tiempo y RSS.
Limitar a 5 % el sobrecoste de tiempo de Full frente a Core con herramientas
apagadas en cada carga base, incluida `richards`.

**Salida.** Alcanzar los márgenes de Full desde fuente y bytecode con
herramientas apagadas, incluidos los cuatro programas persistentes. Publicar
por separado el coste con herramientas activas y verificar la ventaja en AQ.

### AO. Performance

[Piloto AO](../benchmarks/al-ao.md#ao-performance) · [ADR-0122](adr/0122-retirar-generaciones-y-despachar-hojas-t2.md).
Se ensayan la retirada selectiva, la desoptimización por desbordamiento y
las hojas invocadas desde JS. AO4 sigue condicionado al hito interno.

- [x] **AO1.** En el [piloto aislado](../backends/negu-jit/README.md),
  retirar código por función y generación, conservar las demás entradas y
  resolver desbordamiento `i32 → f64`. Probar código invalidado con marcos
  activos. Exigir cero saltos a memoria retirada y cero páginas RWX.
  - [x] Validar en Linux x86-64 la retirada por generación con el llamador JS activo, el retorno a T0 por desbordamiento, los identificadores caducados y las transiciones RW → RX.
- [ ] **AO2.** Habilitar experimentalmente llamadas JS→T2 de funciones elegibles,
  después recursión, propiedades y arrays con guardas, y por último capturas.
  Por cada extensión exigir mapas de pila, puntos seguros, excepciones,
  reconstrucción en T0 y cuota exacta. Mantener el código ejecutable y su
  gestión de permisos en el backend opcional.
  - [x] Habilitar hojas elegibles mediante CALL y CALL_METHOD en el mismo módulo y validar excepciones y cuota.
  - [ ] Extender el piloto a recursión, propiedades, arrays y capturas con las garantías de cada transición.
- [ ] **AO3.** Medir fracción dinámica de tiempo caliente cubierta, coste de
  compilar, publicar y retirar, entradas, salidas y bytes de código y metadatos.
  Comparar promoción apagada, forzada y automática. Limitar el presupuesto por
  instancia, evitar recompilar sitios inestables y retrasar la compilación en
  programas cortos. Medir cuándo el ahorro acumulado paga todos los costes.
  - [x] Medir entradas, salidas, compilación, publicación, retirada y bytes, y comparar los modos en controles sintéticos.
  - [ ] Medir cobertura de tiempo caliente y amortización en aplicaciones reales antes de abrir AO4.
- [ ] **AO4.** Solo tras validar la transición y la rentabilidad, ejecutar los
  programas completos contra cada referencia con JIT de producción. Separar
  modos sin JIT, registrar uso de hilos y comprobar cuotas idénticas del grupo.
  Medir energía por operación cuando haya instrumentación calibrada.

**Hito interno.** Alcanzar ≥ 50 % de cobertura del tiempo caliente en dos
aplicaciones reales. Superar `AB5` en promoción automática con ≥ 15 % menos
tiempo total frente al T1 actualizado en dos programas repetitivos distintos,
al menos uno real. Exigir arranque ≤ 1,03× de T1 en controles fríos, memoria
ejecutable dentro del presupuesto declarado y cero discrepancias de cuota o
resultado en T0, T1, T2 y las rutas AOT aplicables.

**Salida.** Verificar las tres filas externas por separado sobre los cuatro
programas de desarrollo y reservar las otras cuatro aplicaciones para AQ.
Si falla la puerta interna, mantener Performance experimental
y documentar el primer bloqueo por destino. Cualquier cambio de disponibilidad
requiere ADR. Nano, Core y Full conservan `has_jit = false`.

Se mantiene [ADR-0112](adr/0112-dictamen-fase-8-t3-osr-y-gc.md). T3, OSR y GC
generacional quedan aplazados. El GC concurrente y el compactador actual siguen
rechazados. Una brecha de rendimiento por sí sola no abre la Fase 8. Aplicar
los criterios de reapertura de AE3 y exigir un nuevo ADR.

### AP. Corrección y portabilidad

Esta etapa acompaña cada experimento desde AG. La certificación conserva un
registro independiente por destino.

- [ ] **AP1.** Antes de optimizar, proteger Test262 `3bdf15a6e251` por
  identificador. Mantener al menos 13 706/16 225 en Nano y 29 506/37 148 en
  Core y Full, cero pérdidas, cero cierres inesperados y las exclusiones
  explícitas. Publicar resultados por característica, fallos y omitidos.
  Mantener la meta de 95 % en cada conjunto con denominadores estables.
  Priorizar errores negativos, descriptores, Unicode en RegExp y `with` según
  el perfil. Medir el coste de cada corrección.
- [ ] **AP2.** Mantener las 73 salidas diferenciales y las 50/50 bibliotecas
  en UTC en T0 y T1, al menos 48/50 en zona local. Repetir OOM, interrupción,
  reentrada, agotamiento de pila de 1 MiB, GC forzado, fuzzing de fuente e
  imágenes malformadas. Empezar cada corrección con una prueba que falle.
- [ ] **AP3.** Verificar ABI 1.2 y clientes 1.0/1.1, SDK C11, C++17, Python y
  Go, paquete fuera del árbol, `no_std`, compilador separable y versiones del
  bytecode. Preservar el núcleo sin dependencias externas ni nuevo `unsafe`.
  Mantener el control explícito de capacidades y de la cola de trabajos por el host.
- [ ] **AP4.** Empezar en Linux x86-64. Repetir en Linux ARM64 y Windows
  x86-64/ARM64 con ejecutores nativos. Mantener macOS x86-64/ARM64 pendiente
  hasta disponer de ellos. Validar permisos, publicación, retirada, ABI y
  [matriz del piloto](performance.md) por plataforma. Publicar mediciones
  nativas de memoria comparables dentro de cada SO.

**Salida.** Cero pérdidas de casos protegidos, divergencias semánticas,
violaciones de presupuesto o fallos de seguridad. Registrar el progreso al
95 % de Test262 aparte del veredicto de velocidad. Una plataforma sin validar
conserva su estado pendiente.

### AQ. Certificación independiente

- [ ] **AQ1.** Congelar un único candidato por perfil y destino, sus fuentes,
  binarios, parámetros y presupuesto. Repetir S1 y S2 frente a AG y cada
  rival. Separar ejecución en proceso, CLI, modos de entrada y herramientas.
- [ ] **AQ2.** Abrir las cuatro aplicaciones de AG5. Exigir 4/4 por rival en
  tiempo total, trabajo/s, arranque, RSS y heap, y repetir la prueba incremental
  con cada aplicación instalada. Publicar las cuatro aunque falle la primera.
  Si se optimiza con estos datos, reclasificarlas como públicas y reservar otro
  conjunto independiente antes de volver a certificar.
- [ ] **AQ3.** Recalcular los informes desde las muestras archivadas. Verificar
  semillas, hashes, intervalos, denominadores y salidas. Publicar la peor
  diferencia, las colas y las celdas pendientes junto a las victorias.
- [ ] **AQ4.** Publicar en `benchmarks/` el informe por pareja y el dictamen
  de producto. Actualizar [perfiles](perfiles.md), [índice](README.md),
  [README raíz](../README.md) y [estado operativo](../AGENTS.md) al cambiar
  el producto. Mantener los resultados crudos fuera de Git.

**Salida.** Declarar cada meta como alcanzada, incumplida, inconclusa o sin
evidencia. Solo acreditar la ventaja de un perfil cuando todos sus rivales
cumplan las condiciones de la tabla con el mismo candidato. Si quedan fallos,
ordenar la siguiente iteración por tiempo y memoria recuperables, sin cambiar
retroactivamente los umbrales.

## Primera campaña

Desde la raíz, comprobar los [requisitos del laboratorio](../benchmarks/README.md#reproducir-la-línea-base)
y la [procedencia de Hermes](../benchmarks/README.md#importar-hermes-precompilado).
Aplicar [AGENTS.md §6](../AGENTS.md) a todas las compilaciones y mediciones.
Una sola carga pesada y un trabajador, también en los procesos hijos. En Linux
con systemd usar [limit-load.sh](../scripts/limit-load.sh) con cuota del 75 %
de un núcleo, nice 15, presión a 2 GiB, máximo 3 GiB y sin swap. Sin systemd,
aplicar límites equivalentes o aplazar la carga. Esperar seis segundos con CPU
global ≤ 70 %. Comprobar `free -h`, `uptime` y, con el grupo activo,
`systemctl --user show negu-load.scope -p MemoryCurrent -p CPUUsageNSec`.
Detener la carga propia con menos de 4 GiB o del 20 % de RAM disponible o CPU sostenida
por encima del 85 %. Investigar cualquier OOM antes de reintentar.

Ejecutar una orden cada vez. Verificar el árbol, aislar las compilaciones por
perfil y guardar copias y hashes de los binarios antes de modificar código.

```sh
git rev-parse HEAD
git status --short
scripts/limit-load.sh cargo build --locked --release -p negu-lab
scripts/limit-load.sh cargo build --locked --release -p negu-cli
scripts/limit-load.sh cargo build --locked --release -p negu-engine --no-default-features --features nano --example nano
scripts/limit-load.sh cargo build --locked --release -p negu-cli --features full --target-dir target/lab-full
sha256sum target/release/negu-lab target/release/negu target/release/examples/nano target/lab-full/release/negu
```

Primera pareja de AG1 con el ejecutor actual. Revisar los pares y la salida
antes de repetir. La descomposición interna con `phases` es diagnóstica.

```sh
scripts/limit-load.sh target/release/negu-lab paired \
  --base quickjs-ng --cand bin:target/release/negu:t1 \
  --mode bytecode --suite base --pairs 30 --startup-pairs 100 \
  --seed 0x4e45475541470101 --out-name ag-s1-core-qjs-bc
scripts/limit-load.sh target/release/negu-lab phases --profile core --tier t1 --runs 10 --workload startup
```

Completar S1 con la matriz siguiente. En otra sesión repetir S2 con la semilla
`0x4e45475541470201`. Asignar nombres únicos por sesión, pareja, modo y suite.
Para cada fila repetir con `--suite extended`. En Nano filtrar explícitamente
con `--workload` repetido para `rules-short`, `json-roundtrip`, `host-calls`,
`plugin-sandbox` y `service-steady`. Registrar el rechazo de promesas aparte.

| `--base` | `--cand` | `--mode` por ejecución |
|---|---|---|
| `mquickjs` | `bin:target/release/examples/nano:nano` | `bytecode` |
| `quickjs-ng` | `bin:target/release/negu:t1` | `bytecode`, `source` |
| `boa` | `bin:target/release/negu:t1` | `source` |
| `hermes` | `bin:target/lab-full/release/negu:t1` | `bytecode`, `source` |
| `bin:target/release/negu:t1` | `bin:target/lab-full/release/negu:t1` | `bytecode` |

El ejecutor usa `target/release/negu` para producir el `.nbc` compartido
incluso con candidatos congelados. Registrar ese compilador. Para evaluar dos
compiladores añadir soporte de imágenes distintas antes de sacar conclusiones.
AG2–AG6 requieren ampliar el laboratorio. La receta anterior cubre únicamente
las parejas que ya admite `paired`.

## Registro de cada entrega

Guardar bajo `benchmarks/results/` el manifiesto, `environment.json`,
`paired_raw.json`, `paired_summary.json`, `paired_report.md`, datos de las
sondas, comandos y sumas de comprobación. Archivar los datos crudos fuera del
repositorio. Mantener en Git el informe reproducible y un enlace al archivo
de evidencias. Completar una ficha por experimento.

| Campo | Contenido obligatorio |
|---|---|
| Identidad | Etapa, hipótesis, SHA anterior y candidato, perfil, destino, rival, suite y modo |
| Criterio previo | Métrica primaria, umbral, controles, semilla, tamaño de muestra y motivo para descartar |
| Resultado | Medianas, IC corregidos S1/S2, p95/p99, peor caso, validez de salidas y datos crudos |
| Costes | Tiempo, memoria, arranque, tamaño, compatibilidad y efecto en los otros perfiles |
| Decisión | Adoptar, revisar o retirar, ADR aplicable, reversión y brecha pendiente |

Antes de cada commit, ejecutar en orden las verificaciones obligatorias.
Añadir las pruebas del perfil y del backend afectados. Cada ADR se acepta y
se registra en su propio commit según [AGENTS.md §4](../AGENTS.md).

```sh
scripts/limit-load.sh cargo fmt --all --check
scripts/limit-load.sh cargo clippy --workspace --all-targets -- -D warnings
scripts/limit-load.sh cargo test --workspace
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown
scripts/limit-load.sh cargo build --workspace
```
