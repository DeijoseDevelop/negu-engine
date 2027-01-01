# Aplicación Kotlin externa para Core

La [actividad](src/main/java/dev/negu/consumer/MainActivity.kt) carga `control.nbc`, `number.nbc` e `interop.nbc` desde los assets y llama al SDK en un hilo de trabajo. Cada variante enlaza un único AAR local. La [integración Prefab](../../../sdk/android/README.md#prefab-y-cmake) usa C11 y C++17 desde un segundo puente JNI, además de cargar una biblioteca Rust de prueba que se invoca antes y después de Negu. La aplicación ejecuta el control 100 veces, comprueba que el SDK rechace una imagen truncada, ejercita la ruta tipada 1.3 sobre `interop.nbc` (objeto anidado, array, `ArrayBuffer`, función retenida tras GC y cierre) bajo R8 y muestra el valor 42 tras abrir otro contexto. La función `Negu.check` pertenece al ensayo experimental del puente. Para ejecutar una imagen numérica propia se usa `Negu.runNumber`.

## Construcción aislada

Preparar [los dos AAR](../../portable.md#android-primero) y sus imágenes antes de comenzar. Desde la raíz, con Gradle 8.13 en `GRADLE` o en PATH, JDK 17, CMake del SDK 3.22.1, NDK 28.2.13676358, los dos targets Android de Rust, Build Tools 36.0.0, Python 3.9+, unzip y una clave de depuración local para bundletool, ejecutar en serie bajo los límites del proyecto.

```sh
scripts/limit-load.sh platforms/android/consumer.sh
scripts/limit-load.sh platforms/android/emulator.sh 16384 consumer
scripts/limit-load.sh platforms/android/emulator.sh 4096 consumer
```

El primer comando copia este proyecto, las opciones de Gradle, los AAR y los tres assets a un directorio temporal externo. Resuelve las dependencias estándar de Android y Kotlin. R8 minifica cada variante release y bundletool produce un APK universal desde cada AAB. La firma del APK es solo para pruebas. El script verifica la firma y la alineación ZIP para páginas de 16 KiB. [El verificador](../../android/check_consumer.py) compara las bibliotecas del AAR y las imágenes originales byte a byte con los archivos del AAB y el APK.

Las salidas se conservan en `target/portable/android/<variante>/consumer/`. Se puede repetir la inspección con `python3 platforms/android/check_consumer.py` sin recompilar. El mapa de R8 sirve para interpretar errores de la aplicación minificada. Para cada emulador se guarda la respuesta de la actividad en `result-<página>.txt`.

La actividad abre una [sesión por ventana](../../../sdk/android/README.md#sesiones-persistentes), drena trabajos bajo control del host y cierra con una promesa pendiente. Al recibir presión de memoria solicita GC. Para rotación, pausa y recreación tras muerte del proceso, consulta [el guion de ciclo de vida](../../android/lifecycle.sh). Guarda 42 en preferencias para comprobar la restauración de datos. Los identificadores del motor nunca se persisten. La distribución por APK divididos y la ejecución en ARM64 físico siguen fuera de este ensayo.
