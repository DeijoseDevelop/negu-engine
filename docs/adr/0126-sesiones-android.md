# ADR-0126: Mantener cada sesión Android en un hilo propietario

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1, PM2.3 y PM2.4
- **Especificación v4.0:** §§16–17, 20–23

## Contexto

El control numérico de ADR-0123 recrea el contexto con cada llamada. El host debe conservar globales, decidir cuándo drenar promesas y poder interrumpir JS desde la UI sin destruir la máquina virtual durante una llamada. La ABI 1.2 ya proporciona estas operaciones, pero exige afinidad física de hilo.

## Opciones consideradas

### Opción A. HandlerThread por sesión y registro JNI

Un hilo estable ejecuta todas las operaciones ordinarias en orden. El propietario libera la sesión y las referencias globales. Cada sesión consume un hilo y el host debe cerrarla. El registro nativo sincroniza la cancelación y la retirada sin bloquear durante JS.

### Opción B. Ejecutor compartido o punteros en Long

Un pool reduce el número de hilos, pero puede cambiar el hilo físico entre llamadas. Publicar direcciones nativas como identificadores deja a los callbacks tardíos expuestos a reutilización de memoria y obliga a proteger la vida útil de cada puntero desde Kotlin.

## Decisión

Adoptar A con un programa instalado por sesión. Los identificadores son generaciones enteras crecientes que nunca se reutilizan dentro de la biblioteca cargada. Las operaciones se solicitan mediante futuros. La señal de interrupción es la única operación sobre la VM permitida desde otro hilo. Se limpia antes de aceptar la siguiente operación. El cierre rechaza entradas, interrumpe trabajo activo y retira el identificador en el hilo dueño antes de liberar el contexto. Una respuesta de una ventana anterior se descarta.

Usar JavaVM para obtener JNIEnv en el hilo actual y finalizadores de la ABI para soltar las referencias globales a callbacks. Convertir texto mediante UTF-8 con longitud explícita. Propagar la excepción original del host al futuro después de salir de la VM. Reservar los identificadores ASCII para nombres de globales. Kotlin obtiene números o texto, sin acceso a direcciones del heap.

## Evidencia

[SDK](../../sdk/android/README.md) y [campaña de portabilidad](../../platforms/portable.md). Pasaron 42 pruebas instrumentadas y seis ensayos de la aplicación minificada en Android 15 x86-64 (4 y 16 KiB) y 16 x86-64 (4 KiB) con ambas variantes Core. Se verificaron sesiones independientes, control de trabajos, rechazo de generaciones retiradas, excepciones, interrupción, cierre bajo carga y recreación de actividad. El contador de referencias solo cubre los recursos registrados del puente. No mide fugas generales ni permite afirmar ventajas de memoria o velocidad. Antes de recomendar una cantidad de sesiones por dispositivo, comparar el coste incremental de hilos y contextos con la referencia de una aplicación vacía.

## Consecuencias

La API es experimental y conserva la ABI C y los perfiles de ejecución. Los callbacks del host deben retornar y evitar esperas en el propio ejecutor. Cerrar una sesión no persiste su heap. La app guarda datos de aplicación y vuelve a instalar la imagen en cada apertura.
