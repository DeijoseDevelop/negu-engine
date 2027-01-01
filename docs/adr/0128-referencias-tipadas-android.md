# ADR-0128: Acotar los préstamos y reciclar referencias JNI en sesiones Android

- **Estado:** aceptado
- **Fecha:** 2026-12-31
- **Fase del roadmap:** Portabilidad P1, PM1.10 y PM2
- **Especificación v4.0:** §§16–17 y 20–23

## Contexto

[ADR-0126](0126-sesiones-android.md) mantiene cada contexto en un hilo físico. La
[ABI 1.3](0127-interoperabilidad-nativa-abi-1-3.md) permite devolver objetos
reales. Un callback que espera un futuro de su propia cola impide que esa cola
avance. Encolar una lectura para después de retornar también es incorrecto si
el préstamo ya caducó. El primer prototipo conservaba una entrada por cruce
aunque el consumidor liberase la referencia.

## Opciones consideradas

### Opción A. Convertir cada argumento en una referencia persistente

Facilita diferir cualquier trabajo. Obliga a liberar todos los argumentos
incluso en callbacks que lanzan y multiplica las raíces vivas.

### Opción B. Préstamos por llamada con promoción explícita

El puente libera los argumentos al salir, después de convertir el resultado.
El consumidor elige las referencias que han de sobrevivir. Requiere comprobar
hilo y vigencia y distinguir las operaciones síncronas permitidas.

### Opción C. Serializar a texto

El modo anterior resulta útil para controles numéricos. Pierde identidad,
funciones y la distinción entre un valor nulo y una cadena.

## Decisión

Adoptar B conservando la API textual, incluidos los constructores JVM previos.
Usar `getNow`, `setNow` y `retainNow` únicamente durante un callback tipado de
la misma sesión. La liberación de los préstamos ocurre también al propagar
una excepción Kotlin. El cierre sigue serializado en el hilo propietario.

Las referencias propias a objetos, símbolos y enteros grandes se liberan con
`release()` o al cerrar. El registro nativo reserva las ranuras necesarias para
el máximo simultáneo. En cada alta asigna una generación atómica de 39 bits y
un índice local de 24 bits con base uno. Rechaza el agotamiento de cualquiera
de los dos campos. Valida la sesión en Kotlin y la generación en JNI antes de
acceder a la referencia C. Las cadenas y las descripciones viajan en UTF-8
con longitud explícita.

Exponer propiedades virtuales de nombre fijo mediante `hostObject`. El host
provee lector y, opcionalmente, escritor. La ausencia de escritura rechaza
la asignación. El finalizador de la ABI libera la referencia global JNI al
recolectar el objeto o cerrar el contexto.

## Evidencia

[Pruebas de sesión](../../sdk/android/src/androidTest/java/dev/negu/SessionTest.kt)
y [matriz por APK](../../platforms/portable.md). Con CheckJNI pasaron 72/72 pruebas en x86-64 con Android 15 (4 y 16 KiB)
y Android 16 (4 KiB), en `runtime` y `compiler`. Pasaron también 6/6 ensayos
de ciclo de vida de la aplicación minificada con R8. El control reserva y retira
768 referencias en 256 rondas en una sola sesión. Exige menos de 16 ranuras
usadas, retorno al contador inicial y rechazo de una referencia retirada
tras reutilizar la ranura. También conserva un préstamo durante GC, verifica
el acceso inmediato, la enumeración desde JS y la copia binaria acotada.
Estos contadores miden la tabla del puente. El análisis de memoria retenida
del proceso continúa en PM2.

## Consecuencias

El host debe liberar los resultados propios de lecturas síncronas y asíncronas.
Una operación lenta dentro de un callback retiene el hilo JS. Conviene copiar
los datos mínimos o promover el préstamo y volver a la cola. No cambia la ABI
C, el formato de bytecode ni los perfiles. La creación de propiedades nativas
dinámicas desde Kotlin y las vistas compartidas sin copia quedan fuera del AAR.
