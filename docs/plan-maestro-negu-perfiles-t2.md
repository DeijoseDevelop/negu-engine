# Plan maestro de Negu Engine · Perfiles, motor compartido y JIT T2

**Continuación.** El [plan de rendimiento y madurez · R–AF](plan-maestro-negu-rendimiento-y-madurez.md) recoge las siguientes entregas. Las validaciones de macOS aplazadas siguen registradas en [Q](#q-performance-multiplataforma).

Quien integre Negu podrá elegir el perfil según la memoria disponible, la carga de trabajo y las capacidades que necesite. Nano podrá ejecutar bytecode con memoria fija, Core se adaptará a la actividad de cada instancia y Full combinará alto rendimiento con diagnóstico avanzado. Cuando la evidencia justifique la Fase 7, Performance incorporará un compilador JIT experimental con despliegue progresivo en seis plataformas.

**Punto de partida.** Versión 0.1.0, commit `9cbfc31409a5891cd0b49a2f5eeaf660911f150b`, ADR-0060. Este documento especifica trabajo futuro. Las casillas indican tareas pendientes. Las cifras históricas proceden de las mediciones enlazadas y deben renovarse antes de decidir sobre rendimiento.

**Cómo usar el documento.** Congelar A1 y abordar la [auditoría prioritaria](#auditoría-prioritaria) antes de optimizar. Cada etapa indica qué probar, dónde intervenir, de qué trabajo previo depende y qué evidencia permite cerrarla. Las letras A–Q organizan este trabajo y son independientes de las fases numeradas de la arquitectura.

| Para consultar | Sección |
|---|---|
| Fallos del auditor, bloqueos de bibliotecas y estrés en CI | [AU1–AU4](#auditoría-prioritaria) |
| Decisiones, límites y recorridos de uso | [Contratos de producto](#contratos-de-producto) |
| Mediciones disponibles y objetivos | [Punto de partida y metas](#punto-de-partida-y-metas) |
| Dependencias y orden de entrega | [Ruta de trabajo](#ruta-de-trabajo) |
| Medición, configuración, memoria y formato | [A](#a-laboratorio-y-regresiones) · [B](#b-contratos-de-perfil) · [C](#c-memoria-y-recolector) · [D](#d-bytecode-verificador-y-reutilización) |
| Compilador, intérprete y ejecución adaptativa | [E](#e-compilador) · [F](#f-intérprete-t0) · [G](#g-especialización-t1) |
| Biblioteca, ECMAScript, diagnóstico e integración | [H](#h-runtime-y-biblioteca) · [I](#i-conformidad-ecmascript) · [J](#j-full-y-herramientas) · [K](#k-aot-abi-y-sdk) |
| Decisión de Fase 7 y desarrollo de T2 | [L](#l-decisión-de-fase-7) · [M](#m-backend-de-t2) · [N](#n-código-nativo-y-memoria-ejecutable) · [O](#o-transiciones-entre-t2-y-el-intérprete) · [P](#p-promoción-y-rentabilidad) · [Q](#q-performance-multiplataforma) |
| Verificación, recursos, ADR y entrega | [Protocolo de ejecución](#protocolo-de-ejecución) · [Registro de decisiones](#registro-de-decisiones) · [Cierre](#cierre) |

## Contratos de producto

### Identidad de cada perfil

Los perfiles se distinguen en **capacidades, rendimiento y memoria**. El comportamiento de las operaciones ECMAScript compartidas debe coincidir. El backend de ejecución, el perfil, la presencia del compilador, la instrumentación y el nivel de optimización de Rust son ejes separados.

| Perfil | Caso de uso y capacidades | Política de ejecución | Qué se debe medir |
|---|---|---|---|
| **Nano** | Dispositivo que recibe `.nbc` externo. Biblioteca esencial, sin compilador dinámico. Modo dinámico y modo fijo opcional. | T0 compacto. En modo fijo, toda reserva propia del motor desde la creación y carga hasta la destrucción cabe en el almacenamiento acordado. | RAM pico total y por región, flash, tiempos de verificación y primera respuesta, agotamiento controlado. |
| **Core** | Integración general mediante Rust, ABI C y SDK. ECMAScript moderno, módulos y compilador opcional. Perfil predeterminado. | T0 de referencia y T1 adaptativo. Las optimizaciones aumentan con el uso, sujetas al presupuesto de cada contexto. | Creación y destrucción, memoria privada incremental, llamadas al host, arranque y rendimiento de 1 a 1 000 instancias. |
| **Full** | Aplicaciones complejas en producción y desarrollo. Depuración reanudable, mapas, perfilado, internacionalización ampliable y AOT opcional. | T0/T1 con especialización más ambiciosa donde compense. Herramientas bajo demanda y límites configurables. | Tiempo sostenido, p95 de respuesta y GC, memoria extra justificada, coste de cada herramienta activa e inactiva. |
| **Performance** | Cargas repetitivas que puedan amortizar generación de código. Perfil experimental explícito tras la puerta L. | T1 con promoción selectiva a T2 y recuperación al intérprete. T0 sigue siendo el oráculo. | Tiempo completo incluido el JIT, llamadas hasta amortizar, pausas de compilación, memoria de código y transiciones reales. |

**Límite de alcance.** Los tres primeros perfiles siguen disponibles sin JIT. La Fase 8 conserva T3, sustitución de código en un bucle ya iniciado (OSR) y GC generacional, concurrente o compactador. No se incorporan DOM, Node.js, red ni sistema de archivos al núcleo. AOT continúa siendo opcional e independiente. La variante Nano aislada se valida con T0 y bytecode externo. El laboratorio podrá investigar el coste de AOT para usos embebidos como experimento separado.

**Reglas de arquitectura.** Rigen la [especificación v4.0](../Negu%20Engine%20%E2%80%94%20Especificaci%C3%B3n%20T%C3%A9cnica%20de%20Arquitectura%20v4.0.pdf), §§7–12, 14–24, y [AGENTS.md](../AGENTS.md). Mantener una fachada pública Rust en `negu-engine`, núcleo `no_std + alloc`, dependencias en una sola dirección, features aditivas, bytecode verificable e inmutable, callbacks y reloj proporcionados por el host. El host decide cuándo drenar los trabajos. Conservar cero dependencias externas en el workspace raíz y el aislamiento de `unsafe`. Cualquier excepción requiere decisión previa conforme al repositorio.

### Tres recorridos que deben funcionar

1. **Una regla en un dispositivo.** El host entrega una imagen en memoria de solo lectura y un búfer para el motor. Nano verifica, instala una vez y ejecuta la regla por cada lectura. Si la imagen es inválida, se rechaza antes del primer efecto. Si se agota el búfer, el host recibe un error sin pedir más memoria. La medición cubre también la liberación de la instancia.
2. **Una aplicación con 100 contextos.** Core verifica una imagen inmutable una vez. Cada contexto mantiene sus propios globales, constantes materializadas, tablas y contadores. En el ensayo, 90 contextos quedan inactivos y 10 ejecutan repetidamente la misma función. Medir si las cachés crecen donde se utilizan y comprobar que una modificación de prototipo queda aislada.
3. **Una función costosa en producción.** Full ejecuta una carga con herramientas desactivadas. El host activa muestreo, localiza la línea original, inspecciona una variable y reanuda sin reiterar efectos. Performance, en un ensayo separado y autorizado por L, compila una función apta al entrar de nuevo. Comprobar resultado, efectos y presupuesto en todos los caminos.

### Diseño propuesto para el núcleo común

Las rutas, políticas y umbrales siguientes son propuestas de ingeniería verificables. Los ADR resolverán los detalles con datos. Se parte del formato NBC 1.2 y de las interfaces compatibles existentes.

```text
  Fuente JS → lexer → parser / AST → HIR → generación
                                              │
  Imagen externa .nbc ──┐      Imagen .nbc ────┘
                        │           │
                        └─────┬─────┘
                              ▼
                        Verificación
                              │
                Imagen inmutable compartible
                              │
              Instalación privada por contexto
                              │
          ┌───────────────────┼──────────────────┐
          ▼                   ▼                  ▼
       Nano T0          Core y Full       Performance optativo
          │              T0 o T1          T1 → T2 → intérprete
          │                   │                  │
          └─────────── runtime y GC comunes ─────┘

AOT opcional recibe bytecode verificado y produce un artefacto nativo aparte.
```

Una copia de los bytes en flash o una imagen que aporta el host puede compartirse mientras permanezca inmutable y viva. Las raíces del GC, las cachés, los marcos y las excepciones pertenecen a una instancia. Los identificadores de recursos del host nunca dan acceso a punteros de objetos del heap.

## Punto de partida y metas

### Evidencia disponible

| Medida histórica | Resultado | Qué permite concluir |
|---|---|---|
| Nano, 17 directorios de Test262 | 11 884 aprobadas, 4 336 fallidas, 15 042 omitidas, 0 cierres inesperados | 73,3 % de 16 220 ejecutadas bajo su subconjunto. |
| Core, 17 directorios | 20 177 aprobadas, 10 034 fallidas, 1 051 omitidas, 0 cierres inesperados | 66,8 % de 30 211 ejecutadas. El conjunto difiere del de Nano. |
| Core y Full, 31 directorios | 23 048 aprobadas, 14 100 fallidas, 1 052 omitidas, 0 cierres inesperados | 62,0 % de 37 148 ejecutadas por perfil en ese barrido. La lista de regresión contiene solo las aprobadas. |
| Heap contabilizado al arrancar, Linux x86-64 | Nano 26 696 B. Core y Full 68 083 B cada uno. | Medición del heap JS. Excluye parte de la memoria del proceso y de la VM. |
| Nano con límites 512/512/1 024 | 185 344 B de tablas y marcado. Datos indirectos medidos de 66 096 a 67 928 B. | Caso concreto. Hay solapamiento con bytes vivos. Nunca sumar estos contadores para calcular la RAM total. |
| Core T1 desde fuente, referencia `d8b6302` frente a ADR-0059 | Aritmética 1 766,51 → 1 481,62 ms. Fibonacci 129,52 → 120,82 ms. Otras ocho medianas aumentaron. | Hay que aislar causas. Los cambios entre revisiones incluyen más de una optimización. |
| Core frente a Full, T1 desde fuente | Richards 1 303,28 → 1 549,95 ms. DeltaBlue 1 987,83 → 2 405,07 ms. | Diferencia descriptiva de esa corrida. Queda por medir el coste atribuible a la instrumentación. |
| Paridad y GC | 68 líneas coincidentes entre QuickJS-ng, VM y AOT. Solo 5 ciclos de GC en `object-shapes` de Core. | Conservar el corpus y aumentar muestras antes de interpretar p99. |

Consultar las mediciones en [perfiles](perfiles.md), [ADR-0057](adr/0057-blindaje-raices-gc-y-auditoria-gc-zeal.md), [ADR-0058](adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md), [ADR-0059](adr/0059-superinstrucciones-t1-y-laboratorio-completo-s21.md), [laboratorio](laboratorio-0059.md) y [ADR-0060](adr/0060-contrato-desoptimizacion-safepoints-y-puerta-fase-7.md). Test262 está fijado en `3bdf15a6e251`. Las cifras del laboratorio pertenecen a su revisión y cuota documentadas.

### Objetivos cuantificables para ratificar en A

Distinguir **invariantes de aceptación** de **hipótesis de mejora**. Las primeras se exigen en toda entrega aplicable. Las segundas se fijan antes del ensayo con cargas, muestra y plataforma concretas. Un resultado negativo también se documenta.

| Área | Invariante de aceptación | Experimento o meta inicial propuesta |
|---|---|---|
| Corrección | 0 pérdidas de casos protegidos, 0 diferencias semánticas nuevas sin resolver, 0 cierres inesperados. | Clasificar el 100 % de los fallos por estado y causa conocida o pendiente. Publicar variación por característica y perfil. |
| Nano fijo | 0 asignaciones o reasignaciones propias fuera del búfer en todo el ciclo. Límites íntegros también con errores. | Barrer 32, 64, 128, 256 y 512 KiB. Hallar el mínimo que completa cada carga. Ninguna de estas capacidades está garantizada de antemano. |
| Core | Límites respetados incluso durante crecimiento de cachés. Una reserva de optimización fallida permite ejecutar la ruta general. | Evaluar −20 % de memoria privada incremental en contextos inactivos y −10 % de latencia de creación, frente a A. |
| Full | Mismo resultado y presupuesto con y sin diagnóstico. Retirar instrumentos libera su estado temporal. | Evaluar un margen de hasta 5 % en mediana respecto a Core con las herramientas apagadas y la misma carga. Medir aparte p95, p99 y memoria. |
| Compilador, NBC y VM | Compatibilidad de lectura 1.0, 1.1 y 1.2. Preservar excepciones y efectos. | Ensayar −10 % de tiempo de carga y verificación, −5 % de tamaño sin DEBUG y +10 % de rendimiento sostenido en cargas candidatas. Registrar cada métrica de forma independiente. |
| GC | Ninguna raíz viva perdida. OOM y cancelación controlados. | Comparar p95 de pausa, bytes recuperados por ciclo, fragmentación y tiempo total a igual presión. Probar una reducción de p95 del 15 % sin aumentar el pico. |
| T2 | Solo código elegible, recuperable y con activación observada en una plataforma validada. | Localizar el punto de amortización real frente a T1. Proponer una mejora de tiempo completo del 15 % en dos cargas repetitivas distintas, con coste en frío y memoria publicados. |

La v4.0 §22 ofrece hipótesis independientes frente a QuickJS-ng en cargas equivalentes. Explorar −30 % de pico de heap, −25 % de tamaño incremental, −30 % de arranque precompilado y +20 % de rendimiento en casos seleccionados. Para Hermes se necesita primero una referencia comparable. Ninguna cifra constituye una afirmación de ventaja.

## Ruta de trabajo

| Entrega | Orden y dependencias | Resultado que recibe el integrador |
|---|---|---|
| 1 · Referencia y correcciones | A1 y captura inicial de AU4 → AU1 → AU2 → AU3 → AU4. Completar A y después B. Proteger también las listas de I desde el inicio. | Dos referencias comparables, regresiones protegidas y compatibilidad real medida por biblioteca. |
| 2 · Memoria y carga | C1–C3 → D1–D3 → C4 y D4. | Programa instalable y reutilizable. Nano fijo solo se anuncia tras la prueba de ciclo completo. |
| 3 · Ejecución | Con D estable, E → F → G. H e I corrigen primero cualquier fallo que invalide una medición. | Mejoras independientes del compilador, T0, T1 y runtime con referencia común. |
| 4 · Aplicaciones | H e I → J y K. Verificar AOT desde cada cambio de semántica o de ISA. | Full instrumentable, compatibilidad demostrada y SDK actualizados. |
| 5 · Revisión | A–K → L. | Decisión motivada de abrir la investigación T2 o repetir la parte insuficiente. |
| 6 · Piloto | L favorable → M → N → O → P. | Performance experimental en Linux x86-64, con coste y límites conocidos. |
| 7 · Extensión | P validada → Q, una combinación de plataforma por vez. | Seis informes nativos independientes y matriz pública de disponibilidad. |

Las dependencias indican cuándo puede cerrarse cada entrega. Los defectos semánticos y las regresiones se tratan cuando aparecen. Solo se ejecuta una carga pesada a la vez.

## Auditoría prioritaria

**Orden de intervención.** Tras congelar la referencia de A1, reproducir los casos y medir el estado inicial de las bibliotecas. Corregir en el orden AU1 → AU2 → AU3 y consolidar la cobertura en AU4. Estos lotes adelantan el trabajo pertinente de C, E, F, G, H e I sin esperar a las optimizaciones generales. Aislar desde el inicio el cierre del proceso por desestructuración profunda. Si se reproduce, contenerlo de inmediato antes de ampliar los barridos.

Los resultados siguientes proceden del auditor y están pendientes de reproducción en la revisión elegida. Ejecutar cada fragmento como programa independiente. Registrar revisión, perfil, nivel, fuente o NBC, límites, salida, excepción y código de salida. Primero crear una prueba que falle por la causa observada. Si ya pasa, conservarla y documentar en qué configuración se comprobó. Contrastar T0 y T1 con la especificación y QuickJS-ng, pues un error compartido puede pasar el diferencial interno. Cubrir Nano solo en su subconjunto y comprobar AOT cuando corresponda.

### AU1. Resultados silenciosamente incorrectos

| Programa independiente | Resultado comunicado | Resultado exigido |
|---|---|---|
| `var a=[1,2,3]; a.length=0; print(a.length)` | `3` | `0` y eliminación de los tres índices propios. |
| `print(noExiste)` | `undefined` | `ReferenceError` antes de invocar `print`. |
| `print(Array.from(new Set([1,2,2])).length)` | `0` | `2` y elementos `[1,2]` en orden de inserción. |

- [x] **Longitud de arrays.** Revisar escritura directa, calculada, descriptores y cachés. Probar truncado y posterior ampliación sin resucitar valores, índices no configurables, longitud no escribible y `RangeError` para longitudes inválidas. Verificar que el GC pueda recuperar los elementos retirados.
- [x] **Resolución de nombres.** Distinguir una referencia sin resolver de una variable cuyo valor es `undefined` y de una propiedad ausente. Revisar `LOAD_GLOBAL` y `TYPEOF_GLOBAL` en [la VM](../crates/negu-vm/src/lib.rs) y sus equivalentes nativos. `typeof noExiste` debe devolver la cadena `"undefined"`, mientras que leer una variable en su zona muerta temporal debe lanzar `ReferenceError` incluso con `typeof`. Probar modo estricto y ordinario.
- [x] **Conversión de iterables.** Seguir `arr_from` en [stdlib1](../crates/negu-vm/src/stdlib1.rs) y el iterador de Set. Dar prioridad al protocolo iterable cuando exista. Cubrir objeto con `length` contradictorio, objeto solo indexable, función de mapeo que lanza, cierre del iterador y GC durante el callback.

**Cierre de AU1.** Añadir los tres casos al corpus diferencial con captura explícita de la excepción esperada y pruebas individuales en Rust. Actualizar el número de salidas del corpus tras revisar el diferencial. Verificar las familias afectadas de Test262.

### AU2. Retención en await y capacidad de la cola

```js
async function f(){ for (let i=0;i<100000;i++) await 1 }
f()
```

El auditor informa de agotamiento antes de 30 000 esperas con el límite predeterminado y de fallo antes de completar 100 000 incluso con 256 MB. Tratarlo como sospecha de fuga de alta prioridad. La configuración base declara 64 MiB de heap. Registrar el límite exacto en bytes en cada ensayo.

**Pista de código.** En [async_mod.rs](../crates/negu-vm/src/async_mod.rs), `push_host_fn` añade callbacks a `ctx.host_fns` y convierte el índice a `u16`. Si la conversión falla, devuelve `OutOfMemory`. Las continuaciones de éxito y rechazo de `await` y los trabajos de promesas usan esa ruta. Investigar el crecimiento de la tabla aunque el heap JS se estabilice.

- [x] **Reproducir y separar causas.** Probar 1 000, 10 000, 30 000 y 100 000 esperas, con 64 y 256 MiB por separado, presupuesto de instrucciones suficiente y tiempo máximo. Drenar desde el host por lotes. En una variante instrumentada comprobar contador final y resolución de la promesa, capturar rechazo y exigir cola vacía. Una salida del proceso sin error no acredita finalización.
- [x] **Medir retención.** Tomar muestras periódicas en el mismo contexto antes y después de GC. Registrar heap vivo, RSS, raíces, marcos suspendidos, promesas, reacciones, ocupación y capacidad de `host_fns`, trabajos pendientes y origen exacto del error. Usar controles sin `await` y con promesas resueltas, rechazadas y canceladas.
- [x] **Corregir el ciclo de vida.** Evaluar continuaciones internas compartidas con estado trazable por GC o liberación segura de registros al desaparecer su última referencia. Preservar callbacks del host, reentrada y referencias todavía vivas. Probar que ningún identificador reutilizado llama a una función anterior. Ampliar el índice o el heap por sí solo no demuestra que se liberen los recursos.
- [x] **Aceptar la corrección.** Completar 100 000 esperas con el límite base de 64 MiB y repetir al menos tres tandas en el mismo contexto sin reinstalar el módulo. Exigir progreso exacto, sin trabajos residuales ni crecimiento acumulativo de recursos vivos por espera. Publicar la serie tras GC y el margen de variación obtenido del control. Repetir la comprobación con 256 MiB.

```js
for (let i=0;i<5000;i++) Promise.resolve().then(()=>1)
```

**La ráfaga es un caso distinto.** [El contexto](../crates/negu-vm/src/context.rs) fija `DEFAULT_MAX_JOBS` en 4 096. La ráfaga puede llenar la cola antes de que [el CLI](../crates/negu-cli/src/main.rs) llame a `poll_jobs`. [EngineBuilder](../crates/negu-engine/src/lib.rs) ya permite configurar `max_jobs`. Distinguir la capacidad pendiente del máximo que el host decide drenar en una llamada.

- [x] Probar capacidad − 1, capacidad y capacidad + 1. Con límite explícito de 4 096 verificar `JobQueueFull` controlado, integridad de los trabajos aceptados y recuperación tras drenado. Revisar también la retención de finalizadores pendientes cuando la cola está llena.
- [x] Hacer viable la ráfaga de 5 000 en el uso normal del CLI. Evaluar un límite finito adecuado y una opción de configuración explícita, documentando su coste y compatibilidad. Con capacidad suficiente comprobar 5 000 callbacks, una vez cada uno, en orden FIFO y después de terminar el script. Conservar límites por instancia y el control del host. Evitar drenados implícitos dentro del bucle JS y colas ilimitadas.

### AU3. Compatibilidad de bibliotecas y robustez

Priorizar los tres primeros bloqueos. Convertir cada fila en una reproducción mínima y una prueba de regresión en el componente indicado. Incluir fallos esperados de sintaxis y los casos válidos que hoy se rechazan.

| Caso | Criterio de aceptación | Etapa |
|---|---|---|
| Flecha con rest | `((...args) => args.length)(1,2)` produce `2`. Aceptar `(...args) => {}` y rechazar parámetros después del rest. | E, I |
| `Math.random` | Valores en `[0,1)` con fuente aportada por el host. Proveerla en el CLI y usar una fuente controlada en pruebas. Documentar el caso sin capacidad, sin introducir acceso al SO en [Math](../crates/negu-builtins/src/math.rs). | B, H, K |
| `new.target` | Distinguir llamada ordinaria y construcción, heredar el valor en flechas y rechazar su uso fuera del contexto válido. | D, E, F |
| `substr` | Cubrir inicio negativo, longitud omitida y longitud no positiva. Documentar su disponibilidad como función heredada de Annex B. | H, I |
| `normalize` | Comprobar NFC por defecto, NFD, NFKC, NFKD, equivalencia canónica y `RangeError` para forma inválida. Identificar versión Unicode, coste de tablas y cobertura. | H, I |
| `of` y `static` | Aceptar identificadores en contextos permitidos y mantener las restricciones de modo estricto, clases y `for…of`. | E, I |
| `extends Array`, `Map` y `Set` | Probar por separado `super`, inicialización, prototipo, `instanceof`, estado interno y métodos heredados. | E, H |
| `for…in` | Recorrer propiedades enumerables heredadas, suprimir duplicados y respetar el sombreado por propiedades propias no enumerables. | F, H |
| `{__proto__: x}` | Verificar el prototipo efectivo y distinguir el caso de la clave computada `["__proto__"]`, que crea una propiedad. | E, H |
| `JSON.parse` | JSON mal formado lanza `SyntaxError` en lugar del `TypeError` reportado. Conservar errores propios del reviver o de la conversión de la entrada. | H, I |
| Iteración de strings | `for…of` sobre `"A😀B"` produce tres elementos y `.length` sigue siendo 4. Probar sustitutos aislados y `Array.from`. | H, I |
| 24 funciones y 253 `.then()` | Localizar el primer fallo en ambos lados del umbral observado. Separar anidación sintáctica, llamadas, cadena escrita y cadena construida en bucle. Superar los límites accidentales con pruebas mayores, conservando presupuestos y errores controlados. | E, F, H |
| Desestructuración profunda | Generar patrones de profundidad creciente en un subproceso aislado con tiempo y memoria limitados. Revisar parser, AST, HIR, generación y destrucción. Exigir resultado correcto o rechazo controlado, sin aborto, señal ni desbordamiento de pila nativa. | E, I |

**Cierre de AU3.** Marcar cada caso como corregido y protegido, ya conforme con evidencia o pendiente con causa. Para límites de profundidad distinguir compilaciones de depuración y optimizadas. Mantener protección de pila y cancelación al sustituir recursión por recorridos iterativos.

### AU4. Bibliotecas reales y pruebas largas en CI

El auditor comunica que la cifra de bibliotecas compatibles siguió en 12 pese a una subida de casi 15 puntos en Test262. Faltan el manifiesto, denominador, revisiones y criterio exacto de éxito para reproducir esa comparación. Mantenerla como observación externa. Si la colección original no está disponible, crear una línea base independiente y evitar atribuirle la cifra histórica.

- [x] **Fijar la colección desde A1.** Registrar nombre, versión, origen, licencia, integridad, formato, capacidades de host y operación real esperada por biblioteca. Separar análisis, carga, inicialización y ejecución de una función representativa con resultado comprobado. Identificar dependencias del entorno y adaptaciones sin incorporar APIs de Node o DOM al núcleo.
- [x] **Vincular bloqueos y resultados.** Por biblioteca publicar primer fallo, reproducción mínima, tarea AU asociada y resultado antes y después. Tras cada corrección repetir el caso real y registrar el siguiente bloqueo. Separar incompatibilidad del motor, exclusión de perfil y requisito externo. Conservar la lista de bibliotecas que funcionaban.
- [x] **Integrar en [CI](../.github/workflows/ci.yml).** Por cambio ejecutar AU1, casos pequeños de AU2, AU3 aislado y una selección de bibliotecas. En ejecución periódica y antes de L ejecutar la colección completa, 100 000 esperas repetidas, ráfagas de 5 000, cadenas largas y estrés de profundidad. Un trabajador, lotes secuenciales, límites y parada según el protocolo del plan. Marcar una interrupción como corrida incompleta.
- [x] **Publicar tres resultados independientes.** Mostrar Test262 por característica, bibliotecas funcionales sobre el total fijado y estabilidad de larga duración con curvas de memoria. Bloquear pérdidas de casos protegidos, cierres inesperados y fallos de progreso. Un aumento de Test262 no compensa una regresión de biblioteca o estabilidad.

**Cierre de la auditoría.** Adjuntar al informe de A la referencia original y la posterior a las correcciones. Repetir los casos con cada cambio relevante del motor y al habilitar T2. Cualquier hallazgo pendiente debe quedar visible en L con su impacto y evidencia.

## A. Laboratorio y regresiones

**Entrada.** Revisión limpia identificada, inventario de compiladores, plataformas, artefactos y cuotas. **Archivos.** [Laboratorio](../benchmarks/lab/src/main.rs), [motores fijados](../benchmarks/engines.toml), [medición](../benchmarks/lab/src/measure.rs), [experimentos](../benchmarks/experiments/), [ejemplos multiinstancia](../crates/negu-engine/examples/multi_instance.rs) y [GC](../crates/negu-engine/examples/memory_gc.rs).

- [x] **A1. Congelar la referencia.** Registrar revisión del motor y de cada referencia, configuración real, arquitectura, SO, toolchain, opciones, semillas, carga, presupuesto, temperatura inicial y salida esperada. Si HEAD cambió desde ADR-0060, conservar ambas referencias en directorios separados. Hacer reproducibles los binarios antes de comparar.
- [x] **A2. Separar costes.** Cronometrar compilación de fuente, codificación, verificación, instalación, primera respuesta, ejecución estable y destrucción. Añadir al informe bytes de imagen, bytes vivos, capacidad reservada, memoria temporal máxima, cachés, contadores, pila y memoria privada. Conservar RSS, PSS y memoria privada sucia donde existan. Marcar las métricas no disponibles.
- [x] **A3. Repetir las diez cargas.** Arranque, Fibonacci, bucle aritmético, construcción de cadenas, arrays, formas de objetos, cierres, aplicación empaquetada, Richards y DeltaBlue. Separar fuente, precompilado y AOT. En Nano medir únicamente la ruta que recibe bytecode. Antes de tomar tiempos, comparar la salida de cada motor elegible.
- [x] **A4. Aislar las ocho subidas de mediana.** Fijar el mismo programa y variar de una en una la política de caché heredada, operaciones fusionadas, cambios del compilador y configuración de depuración. Comparar bytecode idéntico al evaluar el runtime. Para medir el compilador fijar el runtime y guardar los dos artefactos. Clasificar cada caso como reproducido, explicado, contradicho por la réplica o aún incierto.
- [x] **A5. Medir densidad.** Para 1, 10, 100 y 1 000 contextos, registrar proceso vacío, contextos vacíos, imagen común e imágenes independientes. Medir creación, ejecución, presión, liberación y segundo ciclo. Calcular incremento por contexto con la diferencia de memoria privada sobre el proceso base, indicando coste compartido y pendiente entre tamaños. Parar antes de agotar el límite de la máquina y marcar la escala pendiente.
- [x] **A6. Ampliar escenarios.** Añadir series de reglas cortas, JSON, llamadas al host, promesas, plugins y un servicio sostenido. Repetir GC con datos transitorios y retenidos. Fijar entradas pequeñas y grandes y parámetros de aceptación antes de probar optimizaciones.
- [x] **A7. Proteger Test262 desde el inicio.** Verificar la lista de Core y Full, conservar el conjunto exacto de Nano a partir de una corrida reproducida y contabilizar omisiones. Comparar conjuntos de identificadores, además de totales. Coordinar con I1.

**Cierre.** Cada serie tiene metadatos, salida validada, muestras y explicación de límites. Se puede reproducir un contraste A/B sin cambiar cuotas. Una corrida incompleta se etiqueta y se reanuda por serie. Las métricas de la sección anterior quedan registradas con tolerancias previas a la intervención. Conservar por separado las mediciones anteriores y posteriores a AU1–AU4 para no atribuir una corrección funcional a una optimización.

## B. Contratos de perfil

**Depende de A.** Trabajar en [fachada](../crates/negu-engine/src/lib.rs), [features](../crates/negu-engine/Cargo.toml), [CLI](../crates/negu-cli/src/main.rs), [pruebas de perfil](../crates/negu-engine/tests/profiles.rs) y [guía](perfiles.md).

- [x] **B1. Declarar capacidades.** Distinguir el contrato de producto, las capacidades compiladas y la configuración efectiva del contexto. Mostrar nivel activo, compilador, módulos, biblioteca, `intl`, depuración, tipo de memoria y disponibilidad real de backend. Una compilación sin compilador debe indicarlo. `supports_fixed_heap` por sí solo resulta insuficiente para representar el estado actual de Nano.
- [x] **B2. Mantener compatibilidad.** Conservar los constructores existentes. Añadir consultas y opciones compatibles, sin cambiar estructuras ABI publicadas. Probar que activar `nano` añade el constructor específico y deja al constructor Core con sus responsabilidades.
- [x] **B3. Probar la matriz.** Nano aislado y combinado, Core predeterminado y sin compilador, Full inactivo e instrumentado, opciones `intl`, `fixed-handles` y `aot-hooks` en builds separados. En Q añadir Performance optativo. Verificar que la compilación conjunta y la aislada declaran exactamente sus propias capacidades.
- [x] **B4. Publicar costes.** Crear un host mínimo idéntico por variante para medir el incremento atribuible a cada feature. Separar CLI, ejemplo, biblioteca dinámica, estática, dependencias y bytecode. Comparar optimizaciones 2, 3, s y z según §16 con LTO, una unidad de generación, símbolos retirados y política de pánico registrada.

**Cierre.** API, `negu --profiles`, documentación y pruebas coinciden. Nano aislado pasa la comprobación de símbolos. Performance permanece reservado hasta que realmente se pueda ejecutar el piloto.

## C. Memoria y recolector

**Depende de B.** El cierre completo requiere D. Superficies principales en [heap](../crates/negu-gc/src/heap.rs), [raíces](../crates/negu-gc/src/roots.rs), [contexto](../crates/negu-vm/src/context.rs), [ejecución](../crates/negu-vm/src/lib.rs), [runtime](../crates/negu-runtime/src/) y [pruebas fijas](../crates/negu-engine/tests/fixed_handles.rs).

### C1. Definir la contabilidad y el límite de Nano

- [x] Inventariar cada reserva, propietario, vida útil y ruta de liberación. Distinguir memoria del motor, almacenamiento inmutable aportado por el host y recursos externos. Incluir alineación, capacidad sin usar, espacio temporal de verificación y máximo simultáneo.
- [x] Diseñar una ruta adicional que reciba almacenamiento por instancia. Evaluar regiones tipadas con índices seguros frente a un búfer segmentado. Comparar fragmentación, coste de comprobación, reutilización y necesidad de `unsafe`. Evitar cambiar el asignador global del proceso para atender una instancia.
- [x] Publicar el modelo de RAM. El presupuesto fijo incluye todo el almacenamiento que necesita reservar el motor de principio a fin. Verificación, ejecución y liberación deben poder realizarse con el asignador general deshabilitado para el motor. Desglosar además imagen externa, pila nativa acotada, almacenamiento del propio host y trabajo independiente de sus callbacks. Si un dato del motor se copia, su copia se carga al presupuesto. Ninguna exclusión permite ocultar metadatos que requiere la VM.

| Región dentro del presupuesto | Qué debe sobrevivir o liberarse |
|---|---|
| Inicialización | Intrínsecos, átomos, configuración, raíces iniciales y control de interrupción. Revisar la reserva actual del indicador compartido. |
| Verificación y carga | Secciones, fronteras de instrucciones, saltos, tablas de átomos, constantes y registro del módulo. Recuperar temporales tras validar o rechazar. |
| Ejecución | Marcos, registros, argumentos, objetos, cadenas, mapas, propiedades, formas, capturas, iteradores y temporales de métodos nativos. |
| GC y errores | Espacio garantizado para marcado, raíces transitorias y notificación de OOM incluso cuando se agota la región de datos. |
| Destrucción | Retirar callbacks y referencias, invalidar identificadores y devolver el almacenamiento al host sin asignaciones adicionales. |

### C2. Convertir el almacenamiento y las rutas de error

- [x] Sustituir las reservas implícitas de las rutas fijas por operaciones con capacidad comprobada antes de mutar el estado. Incluir vectores de arranque, cadenas, arrays, mapas, desbordamiento de propiedades y el crecimiento de marcos. Conservar la alternativa dinámica.
- [x] Reservar el mínimo necesario para terminar una recolección y comunicar errores. Permitir diagnóstico hacia un destino proporcionado por el host. Probar el error de falta de memoria sin crear una cadena adicional.
- [x] Añadir una prueba de fallo por punto de reserva. Antes de publicar una instalación, un fallo debe dejar íntegro el programa anterior. Durante un script, conservar los efectos ya observados, devolver el control y evitar reejecutarlo automáticamente. Documentar cuándo se puede continuar y cuándo hace falta reiniciar de forma explícita.
- [x] Empezar la validación con una imagen ya verificada para aislar el runtime. Mantener esta entrega como parcial hasta incorporar el verificador fijo de D.

### C3. Reducir el coste del GC compartido

- [x] Mantener el marcado y barrido preciso. Identificar objetos supervivientes, bytes trazados, trabajo de ephemerons, recorridos redundantes, capacidad ociosa, fragmentación y ciclos que no recuperan memoria. Evaluar umbrales adaptativos en Core y Full con límites configurables.
- [x] Probar reutilización de buffers de marcado y temporales, compactación de metadatos sin mover objetos y reducción de reservas iniciales. Separar el coste en reposo del coste durante un pico. En Nano, priorizar que la memoria máxima se conozca por adelantado.
- [x] Aplicar [GC con recolección forzada](../crates/negu-engine/tests/gc_rooting_zeal.rs) a callbacks, capturas, constructores, Proxy, iteradores, jobs, AOT y excepciones. Verificar raíces temporales y cuarentena de handles, alcance de referencias débiles, cancelación y OOM. Incluir presión sostenida y liberación tras destruir una instancia.

### C4. Demostrar la garantía completa después de D

- [x] Usar un arnés externo de un solo hilo que contabilice asignaciones y reasignaciones sin introducir `unsafe` en el núcleo. Preparar únicamente el búfer, los bytes de entrada y los recursos declarados del host antes de iniciar la contabilidad.
- [x] Medir creación → verificación de bytes crudos → instalación → ejecuciones → GC → excepción → OOM → destrucción. Repetir con bytecode truncado, datos cerca del límite, cancelación, dos instancias y búfer insuficiente en cada etapa. Comprobar que las zonas de guarda permanecen intactas.
- [x] Para cada capacidad que admita la carga, cotejar salida con Nano dinámico. Ejecutar 10 000 veces una regla que no retiene datos. Tras estabilizar y recolectar, confirmar que las instalaciones, raíces permanentes y espacio vivo no crecen con la cuenta de invocaciones.

**Cierre.** Contador externo a cero para todo el trabajo propio en modo fijo, sin terminación abrupta ni corrupción al agotar recursos, capacidad mínima publicada por carga y resultados reproducibles en la plataforma medida. Las medidas de escritorio no acreditan por sí solas una placa concreta.

## D. Bytecode, verificador y reutilización

**Depende de C1–C3 para la ruta fija.** Revisar [formato](../crates/negu-bytecode/src/format.rs), [opcodes](../crates/negu-bytecode/src/opcodes.rs), [verificador](../crates/negu-bytecode/src/verify.rs), [desensamblador](../crates/negu-bytecode/src/disasm.rs) y las rutas `Nano::run`, `Nano::run_module`, `load_module_for` y `run_loaded`.

- [x] **D1. Medir el formato.** Desglosar cabecera, átomos, constantes, código, tablas de función, excepciones, módulos y DEBUG. Contar copias e instrucciones anchas `WIDE`. Comparar bytes prestados con imagen compartida. El camino `Arc` evita duplicar CODE, pero quedan metadatos asignados.
- [x] **D2. Verificar dentro del presupuesto.** Adaptar el lector para una imagen externa inmutable y temporales acotados. Comprobar límites mediante aritmética comprobada antes de reservar. Validar versión, indicadores, secciones, checksum, operandos, saltos, excepciones y requisitos de funciones anidadas. Reutilizar el espacio temporal por función. Distinguir imagen inválida, capacidad insuficiente y capacidad de lenguaje ausente.
- [x] **D3. Separar instalación e invocación.** Proponer un identificador opaco asociado al contexto. Instalar átomos y constantes una vez, iniciar un marco nuevo en cada llamada y conservar interrupciones y presupuesto en reentradas. Las llamadas repetidas ejecutan los efectos del script una vez por invocación y conservan las reglas de ámbito. Rechazar identificadores de otra instancia o ya retirados. Mantener la API anterior.
- [x] **D4. Cerrar la ruta fija.** Entregar a Nano los bytes de una imagen sin verificar. Probar rechazo previo a efectos, instalación atómica y liberación de temporales. Ejecutar la prueba de ciclo completo de C4 con el mismo búfer, incluidos los fallos de verificación.
- [x] **D5. Módulos ES en Core y Full.** Distinguir script y módulo en la API del host. NBC 1.2 no codifica inequívocamente esa diferencia para un módulo sin importaciones ni exportaciones. Resolver por identidad canónica y contexto, mantener enlaces vivos y evaluación única. Probar ciclos, rutas relativas, dependencia compartida, errores repetidos y aislamiento. Nano rechaza requisitos fuera de su contrato.
- [x] **D6. Optimizar la densidad.** Probar deduplicación de constantes observacionalmente equivalentes, mejor asignación de registros y reducción de metadatos opcionales. Mantener `-0` y otras distinciones numéricas. Antes de cambiar ISA o formato, medir coste de decodificación, documentar compatibilidad y actualizar productor, lector, inspección, VM, depuración y AOT juntos.

**Cierre.** Abrir artefactos de referencia 1.0, 1.1 y 1.2. Obtener bytes deterministas con entradas idénticas. Ejecutar pruebas de ida y vuelta, verificador con entradas inválidas y fuzzing acotado. Validar el mismo script compartido en contextos distintos y repetir sin consumir plazas nuevas. Un lector antiguo debe rechazar las extensiones que desconozca de forma controlada.

## E. Compilador

**Depende de D1 y de las reglas de compatibilidad de D.** Revisar [lexer](../crates/negu-compiler/src/lexer.rs), [parser](../crates/negu-compiler/src/parser.rs), [AST](../crates/negu-compiler/src/ast.rs), [HIR](../crates/negu-compiler/src/hir.rs), [generación](../crates/negu-compiler/src/codegen.rs) y [puntos de entrada](../crates/negu-compiler/src/lib.rs).

- [x] **E1. Instrumentar cada paso.** Medir tiempo, bytes, pico temporal, número de tokens, nodos y registros máximos por función. Usar `app-bundle`, código pequeño, módulos, cadenas Unicode y estructuras profundas, con y sin depuración.
- [x] **E2. Reducir trabajo repetido.** Identificar conversiones de cadenas y copias de nombres, compartir texto fuente mientras sea válido y evaluar internado por unidad de compilación. Conservar ubicaciones, errores tempranos, directivas estrictas, escapes e inserción automática de punto y coma.
- [x] **E3. Revisar HIR.** Separar lecturas puras de accesos capaces de invocar código JS. Probar plegado de constantes primitivas, eliminación de movimientos redundantes y simplificación de saltos. Conservar orden de evaluación, zona muerta temporal, capturas, efectos de `eval` y excepciones. Mantener una variante de referencia para contrastar cada transformación.
- [x] **E4. Generar código más compacto.** Acortar la vida de temporales, reducir `WIDE` y analizar frecuencia de pares de instrucciones. Reutilizar registros solo si ningún camino puede observar el valor anterior. Mantener mapas de PC, ámbitos, destinos de salto y manejadores al fusionar.
- [x] **E5. Resolver el coste de instrucciones fusionadas.** Medir cambios en trabajo por unidad de presupuesto. En la misma imagen, T0, T1 y backends deben cobrar la misma operación lógica. Entre imágenes distintas, registrar el cambio de granularidad y decidir por ADR cualquier cambio al contrato de presupuesto.

**Cierre.** Compilar y ejecutar el corpus con cada optimización aislada y combinada. Comparar valores, errores, orden de efectos y localizaciones con y sin DEBUG. Informar tamaño, coste de compilación, consumo máximo y efectos en T0/T1. Retirar una optimización si la evidencia no justifica su complejidad.

## F. Intérprete T0

**Depende de la referencia de E.** Examinar [bucle principal](../crates/negu-vm/src/lib.rs), [marcos](../crates/negu-vm/src/frame.rs), [operaciones](../crates/negu-vm/src/ops.rs) y [secuencias](../crates/negu-vm/src/sequence.rs). Preservar una semántica de referencia independiente de las decisiones especulativas de T1 y T2.

- [x] **F1. Localizar costes reales.** Usar una compilación de diagnóstico separada para contar despachos, combinaciones de opcodes, lecturas de operandos, cambios de marco, conversiones y llamadas al host. Medir la versión final sin contadores adicionales ni tablas T1.
- [x] **F2. Optimizar entrada y llamadas.** Medir las reservas iniciales del ejecutor, hoy de al menos 256 registros de capacidad y 32 marcos en la ruta de entrada. Evaluar dimensionamiento por función y reutilización acotada. Limpiar referencias de marcos salientes y proteger argumentos durante reentrada.
- [x] **F3. Optimizar el despacho.** Comparar decodificación directa y auxiliares pequeños para operandos frecuentes. Separar rutas excepcionales del camino ordinario. Preservar comprobaciones de límites y avanzar el PC de manera idéntica en saltos y errores. Evitar accesos inseguros o una tabla persistente que aumente el coste de Nano.
- [x] **F4. Reducir las conversiones frecuentes.** Ensayar caminos directos para enteros, números, booleanos y comparaciones con semántica completa. Cubrir `-0`, `NaN`, infinitos, desbordamiento, BigInt cuando proceda y conversiones observables mediante `valueOf` y `Symbol.toPrimitive`.
- [x] **F5. Mantener el control del host.** Verificar límites de instrucción, pila y profundidad nativa, interrupciones durante bucles y métodos nativos largos, retorno desde callbacks, excepciones y `finally`. Incluir un caso de GC con captura viva y uno de cancelación antes de entrar.

**Cierre.** El mismo programa conserva salida y efectos con respecto a la referencia previa y a las pruebas independientes. Nano aislado continúa sin despacho T1 ni moderno. Informar tiempo por carga, tamaño del ejecutable, pico de registros y coste de llamadas.

## G. Especialización T1

**Depende de F.** Referencias en [Tier1State](../crates/negu-vm/src/tier1.rs), [ADR-0055](adr/0055-optimizacion-bucle-caliente-t1-e-ics-inline.md), [pruebas T1](../crates/negu-engine/tests/phase5_tier1.rs) y [formas](../crates/negu-runtime/src/shape.rs).

- [x] **G1. Contabilizar la tabla.** El presupuesto actual de caché de propiedades es 256 KiB por defecto. La capacidad se redondea hacia abajo y se reserva al iniciar T1. Medir bytes efectivos, contadores de funciones por módulo y pico de crecimiento por separado. Exponer contadores de aciertos y fallos mediante diagnóstico optativo.
- [x] **G2. Crecer según actividad.** Conservar T1 desde el arranque, probar tabla inicial vacía o pequeña y asignar espacio tras reutilización observada. Comparar umbrales y saturación. Con presupuesto cero o reserva fallida conservar la vía general. Incluir tabla antigua y nueva en el pico si coexisten. Al cambiar la máscara, probar vaciado seguro frente a reindexación sin perder contadores ni invalidaciones.
- [x] **G3. Resolver las regresiones de acceso a propiedades.** Aislar la política de reemplazo y el segundo receptor heredado de ADR-0059. Alternar uno, dos, cuatro y muchos receptores. Variar mutaciones de prototipo, formas de diccionario, setters, propiedades de solo lectura, borrado, accesores y Proxy. Toda guarda fallida debe volver al comportamiento general sin repetir una lectura observable.
- [x] **G4. Ampliar especializaciones reversibles.** Medir aritmética de enteros, dobles y tipos mixtos, comparaciones con salto, acceso a arrays densos y llamadas frecuentes. Registrar fallos de guarda y desactivar casos inestables. Las cachés viven junto al contexto y no alteran el `.nbc`.
- [x] **G5. Distinguir Core y Full.** Ensayar una misma política parametrizada. En Core priorizar reserva tardía y bajo consumo en reposo. En Full probar más espacio y cobertura solo cuando los aciertos reduzcan el coste total. Mantener límites configurables y comparar ambas variantes a presupuesto igual.
- [x] **G6. Conservar el estado al adaptar.** Probar invalidación coincidente con GC, cambio de forma durante un callback, cuota agotada y cancelación. Registrar si se ejecutó la ruta especializada para evitar falsos positivos por caída permanente a T0.

**Cierre.** Cero divergencias con T0 en el mismo bytecode para resultado, excepción, efectos y presupuesto. Publicar bytes y latencias para caché apagada, mínima, predeterminada y ampliada. Ninguna política nueva se activa por defecto basándose en una sola carga.

## H. Runtime y biblioteca

**Depende de C y de la referencia semántica de F.** Intervienen [tipos de runtime](../crates/negu-runtime/src/), [biblioteca](../crates/negu-builtins/src/), [capa esencial](../crates/negu-vm/src/stdlib1.rs), [capa moderna](../crates/negu-vm/src/stdlib2.rs) y [asincronía](../crates/negu-vm/src/async_mod.rs).

| Trabajo | Intervención que se debe evaluar | Caso que impide una mejora incorrecta |
|---|---|---|
| H1 · Objetos y formas | Reducir transiciones duplicadas, coste de diccionarios e inicialización de prototipos. | Cambiar descriptores, enumerar claves numéricas, eliminar y recrear una propiedad heredada. |
| H2 · Arrays y buffers | Revisar crecimiento, huecos, límites de copias y costes de métodos nativos. | Diferenciar un hueco de `undefined`, preservar longitud final, setters y efectos de ordenación. |
| H3 · Strings y átomos | Medir cadenas cortas, Latin-1, UTF-16, concatenación diferida, aplanado e internado. | Sustitutos aislados, igualdad por unidades de código y concatenaciones profundas sin desbordar pila. |
| H4 · Funciones y clases | Reducir copias de argumentos y asignaciones de capturas. | Cierre tras abandonar el marco, `this` derivado, campos privados, `super` y reentrada. |
| H5 · Tareas y módulos | Medir retención de promesas resueltas, drenado FIFO y constantes de módulos. | Orden de microtareas, rechazo abrupto, enlaces vivos, límite de trabajos y cancelación. |
| H6 · Métodos costosos | Acotar temporales y trabajo en JSON, RegExp, BigInt, arrays y colecciones. | Comparadores que ejecutan JS, getters que mutan la entrada, interrupción y errores observables. |

- [x] Medir cada fila con datos pequeños, grandes y retenidos. Aplicar primero una prueba que reproduzca cada defecto. Probar GC forzado en todos los puntos capaces de invocar JS.
- [x] Evaluar inicialización diferida de intrínsecos solo si se preservan identidad, orden, descriptores y visibilidad de propiedades. Medir la primera utilización y el coste en reposo.
- [x] Publicar el balance por familia de tiempo, memoria, tamaño y compatibilidad. Propagar las correcciones al núcleo común según las capacidades declaradas por cada perfil.

**Cierre.** Las cargas correspondientes y el corpus diferencial conservan sus resultados. La memoria se estabiliza al retirar referencias. El host puede interrumpir trabajo costoso y controlar la cola sin dependencias externas en el núcleo.

## I. Conformidad ECMAScript

**Empieza en A y se vuelve a ejecutar tras E–H.** Usar el [corredor](../conformance/test262-runner/src/main.rs), el [manifiesto de directorios](../conformance/test262.toml), la [lista protegida](../conformance/regression_passlist.txt) y el [corpus diferencial](../tests/differential/corpus.js).

- [x] **I0. Revisar AU1–AU4.** Repetir los casos de la [auditoría](#auditoría-prioritaria) y la colección de bibliotecas con las mismas versiones. Incorporar las pruebas pertinentes a cada familia sin confundir el indicador de compatibilidad práctica con la conformidad normativa.
- [x] **I1. Establecer listas independientes.** El corredor actual rechaza `--check-passlist` con Nano. Añadir soporte por perfil con pruebas positivas y negativas. Mientras se desarrolla, conservar la lista de Nano en un artefacto y comparar identificadores contra un nuevo barrido del mismo conjunto. Verificar Core y Full por separado y contrastar las capacidades comunes.
- [x] **I2. Clasificar los fallos.** Registrar directorio, característica, variante estricta, módulo o async, fase esperada de error, error obtenido, timeout y estado del arnés. Separar selección del perfil, defectos de ejecución, sintaxis y ayudas de prueba ausentes. Una omisión nueva requiere motivo explícito.
- [x] **I3. Atacar causas compartidas.** `language/statements` y `language/expressions` sumaron 7 239 fallos. Agrupar por causa antes de repartir trabajo. Priorizar los defectos que expliquen varias familias, incluyendo ámbitos, clases, inicializadores, iteradores, destructuración, referencias y errores tempranos.
- [x] **I4. Completar familias con déficit cuantificado.** Investigar RegExp (1 336 fallos), TypedArray (913), Array (745), Object (605), String (402) y Promise (300) en el barrido ampliado. En Nano atender primero las familias esenciales que declara. En Full evaluar `Intl` ampliado con módulos de datos optativos y coste medido, manteniendo el alcance real de los locales documentado.
- [x] **I5. Consolidar cada lote.** Escribir reproducción mínima, confirmar fallo previo, corregir, correr la familia afectada y volver a verificar las listas históricas. Mostrar casos recuperados, pérdidas, fallos persistentes, omisiones y cierres inesperados. Proteger los nuevos casos que ya pasan tras revisar el diferencial. Evitar sustituir una lista por otra más pequeña.
- [x] **I6. Extender cobertura.** Tras estabilizar la revisión actual, ampliar directorios y, por separado, revisar la versión de Test262. Publicar tablas con denominadores antiguos y nuevos. Separar JIT activo y camino interpretado cuando llegue P.

**Cierre.** Los 23 048 identificadores históricos siguen pasando en Core y Full, salvo cambio upstream justificado en una comparación independiente. Nano conserva el conjunto reproducido en A. Cero cierres inesperados y cero retrocesos encubiertos por filtros. Publicar cobertura por característica con deuda pendiente. Las pruebas de Rust y el corpus diferencial demuestran propiedades complementarias.

## J. Full y herramientas

**Depende de D, F, G e I para paridad.** Ampliar [depuración](../crates/negu-vm/src/debug.rs), [mapas](../crates/negu-vm/src/source_map.rs), [captura y reanudación](../crates/negu-vm/src/deopt.rs), [CLI](../crates/negu-cli/src/main.rs) y [pruebas](../crates/negu-engine/tests/debug.rs).

- [x] **J1. Establecer el coste en reposo.** Ejecutar el mismo artefacto en Core y Full. Separar Full sin herramientas, con mapas cargados, con muestreo, con traza GC y con depuración por instrucción. Comparar T0 y T1 por separado. Medir el coste de la comprobación del hook antes de cambiar el despacho.
- [x] **J2. Hacer útil el perfilado.** El observador del CLI recibe el PC y lo descarta al agrupar por función. Conservar posición, módulo y función. Resolver línea y columna mediante los mapas disponibles. Diferenciar muestras por instrucciones de tiempo real de CPU. Versionar el JSON para que consumidores previos sigan funcionando.
- [x] **J3. Perfilar memoria.** Exponer asignaciones por categoría y, en modo instrumentado, por función o ubicación. Informar datos incompletos cuando no haya mapas. Relacionar pausas, memoria recuperada, presión, fallos de caché y tiempo de la carga con un reloj inyectado.
- [x] **J4. Pausar y reanudar.** Conservar la semántica de `Break`, que hoy interrumpe. Ofrecer una operación distinta para punto de ruptura, paso a paso, inspección de locales y continuación de un estado exclusivo. Empezar en T0 y ampliar a T1 con retorno seguro a un PC válido. Mantener sombra léxica, zona muerta, pila, raíces y cancelación. Señalar explícitamente contextos no reanudables.
- [x] **J5. Activar y retirar.** Primera entrega propuesta entre invocaciones en el mismo contexto. Para sesiones largas, evaluar peticiones cooperativas en puntos seguros, con el host dueño del cambio. Evitar mutación de un contexto desde otro hilo. Medir ciclos sucesivos de activación y retirada, memoria residual y coste de las comprobaciones.

**Cierre.** Localizar una línea costosa en fuente original, detenerse, inspeccionar, recolectar y continuar con el mismo resultado y presupuesto que una ejecución continua. Verificar errores recuperables con mapas ausentes o inconsistentes. Con las herramientas apagadas, explicar cualquier diferencia material respecto de Core.

## K. AOT, ABI y SDK

**Depende de D–J para el cierre.** Referencias en [backend AOT](../backends/negu-aot/README.md), [ADR-0034](adr/0034-decision-backend-aot-cranelift-vs-llvm.md), [ABI C](../crates/negu-ffi/include/negu.h), [frontera FFI](../crates/negu-ffi/src/abi.rs), [SDK](../sdk/) y [distribución](../platforms/dist/).

- [x] **K1. Mantener equivalencia AOT.** LLVM sigue siendo la selección predeterminada de AOT y Cranelift una alternativa. Revisar reducción de cada opcode a MIR, llamadas al runtime, invalidaciones y presupuesto. Registrar funciones compiladas y funciones delegadas al intérprete. Comprobar ambos backends con el corpus y [pruebas específicas](../backends/negu-aot/crates/negu-aot/tests/differential_aot.rs).
- [x] **K2. Medir huella.** Distinguir compilador AOT, archivo estático de runtime, objetos, ejecutable enlazado y memoria de ejecución. Comparar variantes con y sin Cranelift, `release-size` y `release-fast`. Probar eliminación de secciones sin usar con el mismo programa. No atribuir el tamaño total de una biblioteca estática a cada aplicación.
- [x] **K3. Extender la integración.** Preservar consumidores ABI 1.0 y 1.1. Añadir consultas versionadas de capacidades y presupuestos, propiedad de imágenes, errores y ciclo de vida. Cubrir afinidad de hilo, reentrada, liberación y contención de pánicos. Probar un cliente antiguo contra la biblioteca nueva.
- [x] **K4. Alinear SDK.** Repetir un ejemplo de crear, cargar, ejecutar, interrumpir y destruir desde C11, C++17, Python y Go. Exponer las nuevas capacidades de forma gradual con detección de disponibilidad. Documentar diferencias de propiedad entre los lenguajes.
- [x] **K5. Verificar paquetes.** Probar binarios y bibliotecas instalados fuera del árbol fuente, ejemplos y cabeceras. Comprobar símbolos exportados y configuración de enlace. Publicar en la documentación qué combina cada paquete y qué exige herramientas adicionales.

**Cierre.** Misma semántica en T0, T1 y las dos rutas AOT donde sean aplicables. Diferencial trazable por backend, ABI anterior utilizable, SDK y paquetes verificados por target. Ninguna dependencia nativa de compilación incorporada al runtime base.

## L. Decisión de Fase 7

**Depende de A–K.** Esta revisión separa la mejora de los tres perfiles de la experimentación en Performance. Generar un acta con revisión exacta, enlaces a evidencias y una decisión por condición.

| Condición | Evidencia para abrir T2 | Si falta |
|---|---|---|
| Auditoría y uso sostenido | AU1–AU4 verificados, 100 000 esperas repetidas sin crecimiento acumulativo, ráfaga de 5 000 completada, cero abortos por profundidad y cero pérdidas de bibliotecas protegidas. | Resolver el caso en su componente y repetir el ensayo. Las cifras agregadas de Test262 no sustituyen esta evidencia. |
| Semántica estable | Listas históricas protegidas, cero divergencias del corpus aplicable, excepciones, GC y cancelación reproducibles en T0/T1. | Volver a F–I con el caso mínimo. |
| Memoria y perfiles | C4 y D4 superados, coste de Core por instancia y coste de Full en reposo publicados. | Volver a B–D, G o J. |
| Rendimiento defendible | Ocho variaciones históricas investigadas, réplicas P0 del laboratorio según disponibilidad documentada y explicación de las diferencias materiales. | Repetir comparaciones emparejadas. Una plataforma que falta sigue pendiente. |
| Necesidad real | Al menos una carga representativa repetitiva sigue limitada por ejecución y necesita código dinámico pese a T1 y AOT. Presupuesto de compilación y código fijado para el piloto. | Seguir mejorando T1 o AOT y conservar la investigación en espera. |
| Transición viable | Evidencia T0 de captura, raíces, interrupción y reanudación ampliada a los casos del piloto. Contrato de marcos, publicación y retirada revisado por plataforma. | Completar pruebas del contrato antes de generar código. |
| Aislamiento | ADR con evaluación de alternativas, límites y costes previstos. Compilaciones ordinarias sin dependencia de JIT. | Corregir el diseño y su frontera. |

**Cierre.** **Dictamen favorable (condicionado por plataforma) emitido en [`ADR-0080`](adr/0080-dictamen-apertura-fase-7-y-piloto-t2.md)** sobre `cca0f11` + pruebas del piloto en `deopt_contract.rs`. Abre `M` como investigación experimental en Linux x86-64; las otras cinco plataformas permanecen pendientes de hardware nativo hasta `Q`. Un dictamen favorable abre M como investigación experimental. Si una condición esencial falla, registrar causa, responsable técnico por componente y experimento que permitiría reconsiderarla. La validación física del backend nativo se realiza en N–Q. La prueba de pausa de ADR-0060 solo cubre T0.

## M. Backend de T2

**Solo después de L favorable.** El directorio [negu-jit](../backends/negu-jit/README.md) está reservado. Tomar como referencias la [MIR de AOT](../backends/negu-aot/crates/negu-aot-mir/src/lib.rs), [integración de la VM](../crates/negu-vm/src/aot.rs) y [emisor Cranelift](../backends/negu-aot/crates/negu-aot/src/backend_cranelift.rs).

- [x] **M1. Definir el piloto.** Compilar funciones completas al entrar. Empezar con constantes, locales, aritmética, comparaciones, saltos y retorno. Validar antes de emitir. Dejar funciones con operaciones aún no cubiertas, generadores, reentradas complejas o manejadores incompatibles al intérprete. Registrar motivo y porcentaje de elegibilidad.
- [x] **M2. Comparar opciones.** Medir Cranelift en proceso frente a otra alternativa viable, como un emisor baseline reducido para el subconjunto, y mantener T1 como control. Valorar latencia por función, tamaño añadido, mantenimiento de dos arquitecturas, compatibilidad con mapas de raíces y coste de dependencias. La selección LLVM de AOT responde a otras condiciones.
- [x] **M3. Reutilizar por función.** Evaluar separar la construcción de bloques, relación PC–operación, manejadores y costes de MIR del recorrido de todo el módulo. El emisor AOT produce objetos enlazables y su runtime espera tablas estáticas. T2 necesita crear y retirar código dinámicamente con su propio ciclo de vida.
- [x] **M4. Establecer la frontera.** Proponer un workspace opcional aislado, registro de dependencias y revisión de las operaciones nativas imprescindibles. Conservar el compilador y emisor fuera del núcleo. El host habilita Performance de forma explícita y fija límites de compilación, metadatos y código retenido.

**Cierre.** Completado en [`ADR-0081`](adr/0081-seleccion-backend-t2-y-aislamiento-negu-jit.md): backend primario `baseline-x64` (`0` deps externas, `6–11 µs/fn`, `cranelift-bench` opt-in solo para `M2`), prueba nativa real (`native_entries > 0`), elegibilidad medida y `Cargo.lock` raíz intacto. ADR con la comparación, lista mínima de operaciones, formatos de marcos, política de errores y límites de memoria. El piloto tiene una prueba que demuestra si llegó a ejecutar código nativo. Las configuraciones base conservan su grafo de dependencias.

## N. Código nativo y memoria ejecutable

**Depende de M.** Implementación piloto en Linux x86-64 con adaptadores de plataforma aislados. Mantener desactivado el uso por aplicaciones hasta completar O.

- [x] **N1. Generar funciones verificadas.** Traducir únicamente el subconjunto admitido y conservar relación de posición nativa con PC de bytecode, costes y ubicación de valores vivos. Verificar convención de llamada, alineación y preservación de registros.
- [x] **N2. Aplicar W^X.** La memoria destinada a código admite escritura o ejecución de forma excluyente. Completar emisión y referencias, sincronizar las cachés que corresponda y publicar solo tras validar permisos. Retirar el código del despacho antes de liberarlo. Esperar a que terminen los ejecutores activos. Probar negativas de permisos y errores parciales.
- [x] **N3. Presupuestar toda la operación.** Contar memoria temporal del compilador, páginas redondeadas, metadatos y código vivo. Acotar el número de funciones y bytes por instancia. Ante falta de memoria opcional, mantener el intérprete disponible y evitar intentos repetidos en cada llamada.
- [x] **N4. Limitar la activación.** En plataformas restringidas excluir el JIT al compilar. En una plataforma permitida con denegación del sistema, informar la razón y continuar mediante un backend admitido cuando el contrato lo permita. Una petición explícita de comprobar T2 debe informar si no llegó a activarse.

**Evidencia técnica del piloto, 2026-12-28.** [Informe N y O](../backends/negu-jit/README.md#validación-del-piloto-n-y-o) y [ADR-0082 propuesto](adr/0082-publicacion-y-retirada-t2.md). Las marcas de N y O indican controles del ensayo aislado. La aceptación de los ADR y la habilitación del producto siguen pendientes. Se verificaron 128 ciclos en Linux x86-64. Se simuló la denegación de permisos. La cuota temporal se refiere a reservas del compilador baseline.

**Cierre.** Ensayo aislado de emisión, publicación, ejecución, retirada y destrucción, repetido bajo presión. Cero ventanas de escritura y ejecución simultáneas, referencias a código retirado o páginas pendientes tras destruir el runtime. Conservar el informe del sistema y arquitectura realmente utilizados.

## O. Transiciones entre T2 y el intérprete

**Depende de N.** Partir de [marcos](../crates/negu-vm/src/frame.rs), [contrato T0](../crates/negu-vm/src/deopt.rs), [pruebas de reanudación](../crates/negu-engine/tests/deopt_contract.rs) y [raíces](../crates/negu-gc/src/roots.rs).

- [x] **O1. Describir el estado.** Identificar PC pendiente, módulo y función, registros vivos, acumulador, temporales, argumentos, cierres, receptores, excepciones pendientes y presupuesto restante. Para cada punto seguro, localizar referencias en registros nativos, pila o ubicaciones conservadas. Mantener metadatos válidos mientras exista un marco activo.
- [x] **O2. Habilitar puntos seguros.** Probar llamadas, asignaciones, límites de bucles y cruces con el runtime. Forzar GC e interrupción en cada punto alcanzable del piloto. Garantizar un límite de respuesta y evitar que una llamada nativa reinicie el presupuesto.
- [x] **O3. Reconstruir el marco.** Cuando falle una guarda, transferir la ejecución al PC exacto, especificando qué efectos ya ocurrieron y qué operación falta por cobrar. Distinguir fallo previo a la entrada de abandono tras ejecutar parte de la función. Nunca volver a ejecutar por defecto una función parcialmente completada.
- [x] **O4. Propagar errores.** Probar retorno normal, excepción capturada y no capturada, cancelación no interceptable, OOM y paso por `finally` en el llamador interpretado. Hasta admitir marcos complejos, seleccionar interpretación antes de entrar.
- [x] **O5. Comparar diferencialmente.** Usar la misma imagen y entrada en T0, T1, AOT cuando sea aplicable y T2 forzado. Probar `NaN`, `-0`, infinitos, enteros que desbordan, coerciones y cambios de tipo. Verificar también trazas de efectos y presupuesto, además del valor impreso.

**Avance experimental.** [ADR-0083 propuesto](adr/0083-reanudacion-hojas-t2.md) y [pruebas](../backends/negu-jit/crates/negu-jit/tests/transition.rs). El adaptador de prueba captura T0 al entrar en una hoja y reanuda con su cuota y PC pendientes. Se comprobó la coerción a "41" con efectos del llamador y GC antes y después de T2. [O2 y O5](../backends/negu-jit/README.md#diferencial-de-presupuesto) cubren los cinco puntos visitados por el bucle de suma y once imágenes compartidas entre T0, T1, T2 y AOT con dos emisores. El [ADR-0084 propuesto](adr/0084-presupuesto-aot-por-pc.md) documenta el ajuste de presupuesto y el coste de tamaño. P sigue pendiente de experimentos de promoción y Q requiere los ejecutores de la [matriz provisional](../backends/negu-jit/README.md#matriz-provisional).

**Caso de aceptación.** Una función que suma uno recibe primero enteros. Tras su promoción recibe la cadena `"4"` y debe producir `"41"`. Si se ejecutó un efecto observable antes del cambio, debe aparecer una sola vez. Probar transiciones con un contador del host cuando esas llamadas estén soportadas. Mientras tanto, comprobar el efecto desde un llamador interpretado.

**Cierre.** Evidencia de entrada nativa y retorno real al intérprete, raíces intactas tras GC, orden de efectos y presupuesto equivalentes. Las funciones no elegibles permanecen en la VM y se contabilizan aparte. Rechazar una ruta nativa que no pueda reconstruirse con precisión.

## P. Promoción y rentabilidad

**Depende de O.** Añadir la comparación a [negu-lab](../benchmarks/lab/src/) y las cargas a [workloads](../benchmarks/workloads/). Mantener la generación de código fuera de los perfiles ordinarios.

- [x] **P1. Elegir cuándo compilar.** Partir de llamadas por función, coste observado y tamaño. Ensayar umbrales con barrido reproducible. Promover en una entrada posterior. Un bucle que ya se ejecuta continúa en su nivel actual.
- [x] **P2. Controlar la caché.** Identificar cada entrada por módulo, función, versión y configuración válidas. Invalidar dependencias al cambiar las condiciones. Evitar recompilación continua ante fallos de guarda, OOM o funciones con tipos muy variables. Medir retirada, espacio recuperado y frecuencia de recompilación.
- [x] **P3. Medir el coste completo.** Comparar T1, T2 desactivado en Performance, T2 forzado y promoción automática. Medir primera llamada, coste de compilación, latencia máxima introducida, tiempo total hasta distintos números de llamadas, memoria y tasa de retorno al intérprete. Comparar AOT por separado.
- [x] **P4. Medir amortización.** Si `t1 > t2` por llamada estable, estimar las llamadas adicionales tras compilar como `techo(coste_compilación / (t1 − t2))`. Añadir llamadas de calentamiento al interpretar el resultado. Confirmar con la curva acumulada real, incluidos fallos, cachés y GC. Si no hay ahorro estable, registrar que no se observó amortización.
- [x] **P5. Usar controles positivos y negativos.** Incorporar funciones pequeñas invocadas muchas veces, funciones frías, cambios de tipos, recursión y cargas de aplicación. [El bucle aritmético actual](../benchmarks/workloads/arithmetic-loop.js) está en el nivel superior. Mantenerlo como control de ejecución única y añadir un caso separado con llamadas repetidas. No prometer aceleración de la primera iteración mediante OSR.

**Piloto de P1 y P2.** El [barrido de promoción](adr/0086-promocion-por-entrada.md) cubre cinco umbrales con cuatro entradas y una posición de caché por instancia. No se ha seleccionado un umbral de producto.

**Evidencia de P5.** Los [siete controles](../benchmarks/README.md#controles-de-promoción) coinciden en Negu T1 y QuickJS-ng desde fuente y bytecode. [ADR-0085 propuesto](adr/0085-controles-de-promocion.md). Las 28 series sirven de referencia con T2 desactivado.

**Cierre de P3 y P4.** Las [curvas de Linux x86-64](../benchmarks/p-cost-linux-x64.md) confirman amortización automática solo en arithmetic-calls desde la llamada 34. El [ADR-0087 propuesto](adr/0087-coste-y-amortizacion-t2.md) documenta el control experimental con T2 apagado y las limitaciones. Performance sigue reservado.

## Q. Performance multiplataforma

**Depende de P.** Extender [CI](../.github/workflows/ci.yml), [distribución](../.github/workflows/release.yml) y [paquetes](../platforms/dist/). La matriz de distribución incluye los seis destinos. El [informe de Q](performance.md#matriz-de-validación-nativa) distingue el paquete ordinario del diagnóstico T2. El [registro de paquetes y ABI](performance.md#verificación-de-paquetes-en-github-actions) reúne las comprobaciones por ejecutor. Linux x86-64 y ARM64 acreditan entrada T2.

| Orden acordado | Sistema y arquitectura | Target Rust | Evidencia nativa específica |
|---|---|---|---|
| 1 | Linux x86-64 | `x86_64-unknown-linux-gnu` | Piloto, ABI de llamadas, permisos de página y retirada bajo presión. |
| 2 | Linux ARM64 | `aarch64-unknown-linux-gnu` | Alineación, convención AArch64, publicación e invalidación de caché de instrucciones. |
| 3 | Windows x86-64 | `x86_64-pc-windows-msvc` | ABI MSVC, pila, propagación de errores, permisos de página y sincronización de instrucciones. |
| 4 | Windows ARM64 | `aarch64-pc-windows-msvc` | ABI ARM64 nativa, sincronización, cancelación y retirada en máquina ARM64. |
| 5 | macOS ARM64 | `aarch64-apple-darwin` | Firma y políticas JIT del sistema, protección de escritura por hilo cuando proceda y prueba sin autorización de JIT. |
| 6 | macOS x86-64 | `x86_64-apple-darwin` | Validación nativa Intel, permisos, ABI, empaquetado y política de ejecución restringida. |

- [x] **Q1. Preparar cada destino del alcance actual (Linux y Windows).** Registrar máquina o ejecutor nativo disponible, arquitectura efectiva del proceso, versión del SO y toolchain. Verificar las condiciones de memoria ejecutable de la plataforma antes de habilitarla. La compilación cruzada solo acredita que se pudo construir el destino.
- [x] **Q2. Repetir N–P en cada fila del alcance actual (Linux y Windows).** Ejecutar pruebas de transición, GC, interrupción, efectos, protección de memoria, agotamiento y destrucción. Medir con el JIT realmente encendido y repetir con exclusión de JIT. Registrar el motivo de cualquier uso del intérprete.
- [x] **Q3. Verificar distribución del piloto en Linux y Windows.** Paquete diferenciado, capacidades consultables, ejemplos reproducibles y prueba de ABI con el artefacto instalado. Comprobar ausencia del backend y dependencias en Nano, Core y Full. Mantener Performance experimental y voluntario.
- [x] **Q4. Publicar la matriz.** Por combinación indicar revisión, compilación, prueba nativa, corrección, rendimiento, restricciones y enlace a evidencia. Si falta hardware o autorización, marcar la fila pendiente y conservar T0/T1 o AOT admitido. Continuar el trabajo independiente sin declarar soporte de esa fila.

**Avance de Q1–Q3.** [ADR-0088 propuesto](adr/0088-validacion-nativa-performance.md). En Linux x86-64 se repitieron N–P y se verificó el paquete experimental instalado. La [segunda campaña](../benchmarks/q-linux-x64.md) confirmó amortización automática en la llamada 35 de arithmetic-calls. El [emisor de Linux ARM64](adr/0090-emisor-baseline-linux-arm64.md) pasó las [pruebas nativas y de empaquetado](performance.md#piloto-nativo-en-linux-arm64).

- [x] Q2 y Q3 en Linux x86-64 y Linux ARM64 para el piloto aislado.
- [x] Q3 y controles funcionales de Q2 en Windows x86-64 y Windows ARM64. [ADR-0092](adr/0092-piloto-t2-windows.md) y [evidencia por arquitectura](performance.md#matriz-de-validación-nativa) en 798aa31. Ambos paquetes extraídos pasaron el diagnóstico con y sin JIT y los dos clientes de la ABI.
- [x] Q2 en Windows x86-64 y ARM64, [amortización por ejecutor](performance.md#amortización-en-windows) en 387edf6.
- [x] Q2 en Windows x86-64, [22 combinaciones de imagen y emisor](https://github.com/DeijoseDevelop/negu-engine/actions/runs/52527836480/job/162513333620) con la misma cuota en 6059c7b.
- [x] Q2 en Windows ARM64. Tras [corregir las referencias COFF](adr/0096-referencias-coff-arm64.md), las [22 combinaciones nativas](performance.md#diferencial-aot-en-windows) de c52accb coincidieron con Windows x86-64.
- [ ] Q2 y Q3 en macOS quedan aplazados por disponibilidad de ejecutores. Cuando se disponga de ellos, repetir Q1 y verificar las restricciones de publicación antes de ejecutar N–P en cada arquitectura.

**Q1 por destino.** Los [cuatro informes nativos](performance.md#permisos-y-retorno-al-intérprete) verifican 512 ciclos y el retorno a T1 bajo [ADR-0089](adr/0089-comprobar-permisos-por-destino.md). Las dos verificaciones de macOS se aplazan por disponibilidad de ejecutores y siguen pendientes para el cierre global. Los paquetes ordinarios pasaron en los cuatro destinos de la [matriz](performance.md#verificación-de-paquetes-en-github-actions).

**Cierre.** La meta completa exige seis informes nativos satisfactorios. Un piloto operativo representa un avance parcial. Separar expresamente disponibilidad experimental, beneficio medido y recomendación de uso.

## Protocolo de ejecución

### Protección del equipo

Seguir [AGENTS.md §6](../AGENTS.md) y [limit-load.sh](../scripts/limit-load.sh) durante toda la implementación, también al reproducir ejemplos antiguos. Las recetas siguientes se ejecutarán desde la raíz. Son instrucciones para el trabajo futuro.

1. Ejecutar **una sola carga pesada** a la vez. Usar un trabajador para Cargo, Rust, Rayon, Make y el laboratorio. Revisar los programas que imponen sus propios niveles de paralelismo. Separar perfiles, motores, builds y pruebas.
2. En Linux con systemd aplicar `scripts/limit-load.sh` a cada carga. Cuota de 75 % de **un núcleo**, prioridad nice 15, presión de memoria a 2 GiB, máximo 3 GiB y cero swap. Esperar seis segundos con CPU global al 70 % o menos.
3. Vigilar CPU y memoria antes y durante el trabajo. Con menos del 20 % de RAM disponible, menos de 4 GiB disponibles o CPU global sostenida por encima del 85 %, detener la carga propia. Esperar margen e investigar cualquier OOM antes de reintentar. Diferenciar el OOM previsto del motor del agotamiento de la máquina.
4. En sistemas sin systemd, aplicar límites equivalentes o aplazar la carga. Documentar el mecanismo por plataforma. No elevar los límites sin autorización. No comparar tiempos con cuotas distintas.
5. Guardar el último lote completado y la configuración antes de interrumpir. Una serie cancelada queda incompleta y se repite con los mismos parámetros. Nunca completar muestras faltantes con promedios.

```sh
free -h
uptime
systemctl --user show negu-load.scope -p MemoryCurrent -p CPUUsageNSec
```

El grupo `negu-load.scope` está disponible mientras se ejecuta la carga. La lectura de uso acumulado de CPU se interpreta mediante diferencias en el tiempo. La espera y el monitor del script son parte del procedimiento.

### Controles obligatorios antes de cada commit

Ejecutar individualmente y en orden. Ante un fallo, detener la secuencia y corregir la causa. Añadir las pruebas relevantes del componente antes de cerrar el cambio.

```sh
scripts/limit-load.sh cargo fmt --all --check
scripts/limit-load.sh cargo clippy --workspace --all-targets -- -D warnings
scripts/limit-load.sh cargo test --workspace
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown
scripts/limit-load.sh cargo build --workspace
```

### Perfiles, GC y portabilidad

La comprobación base de WASM y las variantes `nano`, `fixed-handles`, `full` e `intl` forman la matriz de cinco modos. Añadir la comprobación de CI para `debug` y las que exija cada cambio. Compilar variantes aisladas para atribuir costes. Las pruebas que combinan perfiles también comprueban que sus opciones son aditivas.

```sh
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --features nano --target wasm32-unknown-unknown
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --features fixed-handles --target wasm32-unknown-unknown
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --features full --target wasm32-unknown-unknown
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --features intl --target wasm32-unknown-unknown
scripts/limit-load.sh cargo check -p negu-engine --no-default-features --features debug --target wasm32-unknown-unknown
scripts/limit-load.sh cargo test -p negu-engine --test gc_rooting_zeal
scripts/limit-load.sh cargo test -p negu-engine --features fixed-handles --test fixed_handles
scripts/limit-load.sh cargo test -p negu-engine --features nano,full --test profiles --test debug --test deopt_contract
scripts/limit-load.sh cargo test -p negu-bytecode --test verifier_fuzz
scripts/limit-load.sh cargo build --locked --release -p negu-engine --no-default-features --features nano --example nano
scripts/limit-load.sh bash benchmarks/experiments/check-nano-symbols.sh target/release/examples/nano
```

Complementar con pruebas de `intl`, configuración sin compilador, fuzzing determinista, Miri donde corresponda y auditoría del cambio en `Cargo.lock` y de los bloques `unsafe`. Toda corrección empieza por un caso que reproduce el fallo. Una comprobación de WASM acredita compilación para ese target, no ejecución en WASI ni en una placa física.

### Test262, AOT y medición

Asegurar previamente que la revisión local de Test262, las cargas y los motores de referencia coinciden con el manifiesto. Mantener las listas candidatas fuera de la lista protegida hasta revisar los cambios. Usar rutas nuevas por corrida. Cada comando de medición corresponde a una carga por separado.

```sh
scripts/limit-load.sh cargo build --release -p negu-test262
scripts/limit-load.sh target/release/negu-test262 run --check-passlist conformance/regression_passlist.txt
scripts/limit-load.sh target/release/negu-test262 run --profile nano
scripts/limit-load.sh target/release/negu-test262 run --profile core
scripts/limit-load.sh target/release/negu-test262 run --profile core --expanded
scripts/limit-load.sh cargo build --release -p negu-test262 --features negu-engine/full --target-dir target/test262-full
scripts/limit-load.sh target/test262-full/release/negu-test262 run --check-passlist conformance/regression_passlist.txt
scripts/limit-load.sh target/test262-full/release/negu-test262 run --expanded
```

El binario Full usa la selección moderna de pruebas. Para obtener la lista de cada barrido añadir `--write-passlist` y una ruta nueva al comando del barrido correspondiente. Comparar los conjuntos comunes y verificar las pérdidas antes de promover la nueva lista. Registrar tiempos máximos, salidas anómalas y causa de omisión.

```sh
scripts/limit-load.sh cargo fmt --manifest-path backends/negu-aot/Cargo.toml --all --check
scripts/limit-load.sh cargo clippy --manifest-path backends/negu-aot/Cargo.toml --workspace --all-targets -- -D warnings
scripts/limit-load.sh cargo check --manifest-path backends/negu-aot/Cargo.toml -p negu-aot --no-default-features
scripts/limit-load.sh cargo build --release -p negu-cli
scripts/limit-load.sh cargo build --release --manifest-path backends/negu-aot/Cargo.toml
scripts/limit-load.sh cargo test --release --manifest-path backends/negu-aot/Cargo.toml --workspace
scripts/limit-load.sh cargo build --release -p negu-lab
scripts/limit-load.sh target/release/negu-lab measure --tier t0 negu-nano
scripts/limit-load.sh target/release/negu-lab measure --tier t0 negu
scripts/limit-load.sh target/release/negu-lab measure --tier t1 negu
scripts/limit-load.sh target/release/negu-lab measure --tier t0 negu-full
scripts/limit-load.sh target/release/negu-lab measure --tier t1 negu-full
scripts/limit-load.sh target/release/negu-lab memory-gc
```

Verificar binarios y rutas antes de medir. Al preparar los artefactos usar el [procedimiento por perfil](perfiles.md) con el mismo limitador. Ejecutar cada referencia por separado. Para T2 añadir en M–Q recetas reales contra su propio manifiesto cuando exista el backend. No dar por disponible un comando de construcción o ejecución de Performance a partir del directorio reservado.

### Método para decidir sobre rendimiento

- **Comparabilidad.** Fijar revisión, dependencias, proveedor y versión de toolchain, CPU, arquitectura, SO, biblioteca estándar, perfil, flags, límites, semilla y entrada. Comprobar que el resultado es correcto. El caso [closures.js](../benchmarks/workloads/closures.js) debe imprimir `3001579` tanto desde fuente como desde la imagen compatible. Separar fuente frente a fuente, bytecode frente a bytecode y nativo frente a nativo. Las comparaciones internas entre rutas medirán el coste de cada fase por separado.
- **Referencias.** Comparar el subconjunto adecuado con QuickJS-ng, MicroQuickJS, Moddable XS, Boa y Hermes. Añadir V8, JavaScriptCore y SpiderMonkey como referencias optativas de Performance cuando haya builds fijadas y cargas equivalentes. Declarar soporte de bytecode, JIT y funciones de host en cada caso. Una celda sin equivalente se marca como tal.
- **Repetición.** Reproducir inicialmente las 30 mediciones de arranque y 10 de las demás cargas de ADR-0059 tras calentamiento. Para decidir un cambio, fijar por adelantado un ensayo confirmatorio con orden A/B alternado o aleatorio, procesos independientes y tamaño de muestra adecuado a la dispersión. Separar arranque frío y ejecución caliente. Hacer los bloques secuenciales.
- **Inferencia.** Registrar mediana, dispersión, p95, p99 y muestras. Proponer intervalos de confianza del 95 % mediante remuestreo por pares de corridas independientes. Para GC agrupar ciclos por ejecución. Informar número de ciclos y procesos. Con pocas observaciones, tratar los percentiles de cola como descriptivos. No declarar diferencia concluyente si el intervalo permite ausencia de efecto o el cambio queda dentro del ruido.
- **Decisión.** Fijar antes del ensayo la métrica primaria y el margen de regresión aceptable por escenario. Comparar tamaños de efecto e incertidumbre. Si el cambio perjudica otra familia, aislarlo o dejarlo desactivado mientras se estudia. Nunca seleccionar únicamente los casos favorables.
- **Archivo.** Guardar metadatos, muestras, informes, revisión, razones de exclusión y parámetros en `benchmarks/results/` o artefactos externos. Mantener datos crudos fuera de Git. Enlazar los resúmenes reproducibles desde el ADR. Medir energía solo con instrumentación y condiciones controladas.

## Registro de decisiones

Cada fila propone un tema de ADR, con numeración **orientativa** suponiendo que ADR-0060 siga siendo el último al empezar. Consultar el siguiente número disponible en cada entrega. Separar decisiones que puedan adoptarse por separado, ajustar el orden y no reutilizar números. Esta tabla no crea ni acepta ADR.

| Etapa | ADR candidato | Decisión que requiere evidencia |
|---|---|---|
| A | 0061 | Protocolo reproducible, contabilidad y definición de regresión por perfil. |
| B | 0062 | Contrato de capacidades compiladas y efectivas. |
| C | 0063 | Modelo de almacenamiento fijo por instancia y manejo de OOM. |
| C | 0064 | Política del GC preciso, umbrales y reservas de marcado. |
| D | 0065 | Verificación acotada de bytecode y propiedad de la imagen. |
| D | 0066 | Instalación reutilizable de scripts e identidad de módulos ES. |
| E | 0067 | Transformaciones de HIR, asignación de registros y coste observable. |
| F | 0068 | Despacho y reutilización de marcos T0. |
| G | 0069 | Cachés T1 progresivas, presupuestos e invalidación. |
| H | 0070 | Representación o políticas del runtime que demuestren mejora. |
| I | 0071 | Regresión por perfil y ampliación de cobertura. |
| J | 0072 | Instrumentación y depuración reanudable en Full. |
| K | 0073 | Integración AOT e interfaces públicas que requieran cambios. |
| L | 0074 | Dictamen sobre la apertura de Fase 7. |
| M | 0075 | Selección de backend T2 y aislamiento del workspace. |
| N | 0082 | Propiedad, publicación y retirada de memoria ejecutable. |
| O | 0083 | Mapas de raíces, puntos seguros, excepciones y desoptimización. |
| P | Por asignar | Política de promoción, límites y amortización. |
| Q | Por asignar | Disponibilidad y validación de Performance por plataforma. |

En AU1–AU4 documentar por ADR las decisiones nuevas sobre ciclo de vida de callbacks, límites de cola, capacidad para `Math.random`, datos Unicode y protocolo de bibliotecas reales. Asignar números en el orden efectivo de adopción y desplazar las propuestas de la tabla según corresponda.

Usar la [plantilla del repositorio](adr/0000-plantilla.md). Documentar contexto, alternativas, decisión, evidencia y consecuencias. Cada ADR se integra con su propia unidad lógica y mensaje `ADR-NNNN: título de la decisión`, sin firmas añadidas ni marcas de agua. Mantener los ADR aceptados y reemplazarlos mediante otro ADR cuando proceda. Actualizar [README](../README.md), [perfiles](perfiles.md) y el estado de [AGENTS.md](../AGENTS.md) cuando cambie lo visible. El envío al remoto requiere una petición explícita para la entrega correspondiente.

## Cierre

### Informe mínimo por etapa

| Campo | Contenido |
|---|---|
| Identidad | Letra, tareas terminadas, revisión de partida y revisión probada. |
| Cambio | Qué percibe el integrador, qué perfiles se afectan y qué contrato se conserva. |
| Pruebas | Reproducción previa, controles de la sección 6, casos añadidos, resultado, fallos y pendientes. |
| Costes | Tabla antes/después, dispersión, límites, tamaño y memoria. Explicar si alguna dimensión no aplica. |
| Riesgos | Supuestos, resultados inciertos, contingencia y cómo volver a la configuración anterior sin perder datos. |
| Trazabilidad | ADR, documentación, comandos, ubicación de muestras y siguiente dependencia habilitada. |

### Criterios finales

- [x] AU1–AU4 tienen evidencia antes y después. El informe separa corrección, bibliotecas funcionales y estabilidad bajo carga continuada.
- [x] Nano dinámico sigue funcionando. El modo fijo completa el ciclo desde bytes crudos hasta destrucción, con límites comprobados y errores controlados.
- [x] Core ajusta el coste de T1 al uso de cada contexto. La densidad multiinstancia y el rendimiento sostenido están documentados.
- [x] Full ofrece herramientas bajo demanda y evidencia del coste activo e inactivo. Las ampliaciones de biblioteca declaran su cobertura real.
- [x] El bytecode anterior se carga, la verificación sigue siendo obligatoria y las imágenes compartidas conservan aislamiento entre contextos.
- [x] Cada optimización tiene prueba de equivalencia, comparación reproducible y efecto documentado. Los perfiles mantienen sus listas de regresión sin ocultar casos pendientes.
- [x] AOT, SDK, ABI y portabilidad pasan sus comprobaciones. El host conserva el control de recursos, capacidades y microtareas.
- [ ] Performance dispone de los seis informes de validación nativa, activación explícita y retorno comprobado al intérprete. El resultado experimental incluye los casos en que T2 no compensa.
- [x] La documentación coincide con los artefactos disponibles. Toda tarea pendiente queda visible con su causa y el siguiente paso verificable.

### Primer paso al iniciar la implementación

Revisar HEAD y el estado del árbol. Fijar A1 con los límites del equipo y conservar la referencia de bibliotecas y Test262. Reproducir por separado los tres casos de AU1, aislar el fallo de desestructuración y continuar con AU2–AU4 antes de los cambios de rendimiento.
