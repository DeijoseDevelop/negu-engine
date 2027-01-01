# ADR-0129: Separar la validación de sesiones, ventanas y distribución Android

- **Estado:** propuesto
- **Fecha:** 2027-01-01
- **Fase del roadmap:** 5+, PM2.4 y PM2.5
- **Especificación v4.0:** secciones 21 y 23

## Contexto

La campaña de ADR-0128 verifica sesiones secuenciales y APK universales.
La independencia entre ventanas y el contenido por ABI requieren controles propios.

## Opciones consideradas

### Opción A: reutilizar un AVD personal

Reduce el tiempo de arranque pero introduce estado previo y riesgo de borrar datos.

### Opción B: AVD desechable y controles independientes

Cuesta otro arranque y requiere una imagen compatible. Permite distinguir
un fallo de interfaz, un error JNI y un error de empaquetado.

## Decisión

Probar la opción B con 2048 MiB y un núcleo. Si la presión de memoria
impide completar las pruebas, registrar por separado las ejecuciones con 1024, 1536 o 1792 MiB.
Comprobar MemTotal en Android porque Emulator puede elevar la RAM solicitada.
En el teléfono USB limitar la instalación a paquetes de prueba ausentes y
evitar cambios globales. Exigir dos actividades visibles
en multiventana antes del cierre, probar la cola de sesiones con barreras y
verificar los APK por ABI contra el universal. Mantener los adaptadores
de prueba fuera del núcleo. Separar las ejecuciones Linux de Android.

## Evidencia

Provisional. Véase [protocolo PM2](../../platforms/android/pm2.md).
No cambia el motor. El tamaño de un conjunto de APK no mide descarga
comprimida ni espacio instalado. La matriz Lite pasó 136/136 con CheckJNI. En ARM64 físico se verificaron ambos órdenes de cierre y la sustitución
del universal por el conjunto de la misma versión. Las series de memoria
de diez lotes no permiten descartar fugas nativas.

## Consecuencias

La falta de soporte de multiventana o de un ejecutor deja la prueba pendiente.
El resultado del AVD no certifica hardware ni autoriza una publicación.
