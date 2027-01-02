# ADR-0131: Separar el perfilado nativo del arranque release en Android

- **Estado:** propuesto
- **Fecha:** 2027-01-01
- **Fase del roadmap:** 5+, PM2.5 y PM6
- **Especificación v4.0:** secciones 21 y 23

## Contexto

El [piloto](0130-piloto-android-retencion-y-costes.md) observa supervivientes
y memoria por proceso. Falta atribuir asignaciones, medir la apertura de la
app distribuible y verificar la recuperación con el paquete original.

## Opciones consideradas

### Instrumentar el consumidor de referencia

Simplifica la correlación de eventos pero cambia los APK y el coste de
arranque. El bloqueo del cliente de heapprofd puede alterar las latencias.

### Separar los procesos y artefactos

Exige conservar más manifiestos y distinguir la revisión de la aplicación
de la versión de la ABI. Permite reutilizar el binario de referencia.

## Decisión

Usar heapprofd en la instrumentación de pruebas. Contar cada muestra una
vez en el marco de Negu más próximo al asignador. Medir por separado
la actividad release original, la corriente del dispositivo y la biblioteca
de ese APK desde clientes nativos. Reservar la consulta de almacenamiento
para una revisión del consumidor que se instala sobre la original.
Verificar el retorno mediante reinstalación limpia y cotejo de hashes.

## Evidencia

[Protocolo y resultados ARM64](../../platforms/android/pm6/README.md#segunda-campaña-arm64).
El primer intervalo de muestreo saturó el búfer. La repetición con 64 KiB
permitió analizar las dos cargas por variante. Los 200 arranques medidos
son descriptivos. Queda abierta la medición de energía atribuible.

## Consecuencias

El núcleo, los perfiles, la ABI y el SDK permanecen iguales. Se necesitan
símbolos coincidentes y Perfetto para repetir el diagnóstico. La prueba
de actualización cubre cambios del consumidor con imágenes compatibles.
El retorno limpio descarta sus datos de prueba. Una migración entre
versiones del SDK necesitará otro ensayo.
