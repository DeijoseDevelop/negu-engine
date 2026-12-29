# Map y Set con 64 000 entradas

[ADR-0109](../docs/adr/0109-colecciones-ordenadas.md) · Linux x86-64 · 29 de diciembre de 2026

La carga de la captura no incluía el programa original. [La reproducción](experiments/collections.js) inserta 64 000 entradas y consulta cada una. En Map se suma el resultado de `get`. En Set se suma el índice si `has` devuelve verdadero. Cada proceso debe imprimir `64000 2047968000`. La ejecución de cada colección es independiente.

## Resultados

Con enteros consecutivos, Negu redujo la mediana del tiempo de pared por pareja frente a QuickJS-ng en un 37,5 % en Map y un 37,2 % en Set. Frente a Hermes las reducciones fueron del 21,4 % y del 17,9 %. La ventaja depende de las claves. Hermes empleó menos CPU con enteros permutados, cadenas y objetos.

El control previo de seis procesos por caso está en `benchmarks/results/collections/times.csv`, filas `before`. Esta serie previa y la campaña final son independientes. Los tiempos siguientes están en milisegundos.

| Base | Mediana de pared | MAD | p95 | p99 |
|---|---:|---:|---:|---:|
| Map | 9394.190 | 57.989 | 9462.794 | 9471.286 |
| Set | 6124.439 | 27.972 | 6199.586 | 6207.801 |

### Tiempo de pared en milisegundos

El ahorro compara Negu con el motor de la fila. Un valor negativo indica más tiempo en Negu.

| Caso | Motor | Mediana | MAD | p95 | p99 | Ahorro % [IC 95 %] |
|---|---|---:|---:|---:|---:|---:|
| Map-integers | negu | 9.889 | 0.188 | 35.285 | 36.392 | — |
| Map-integers | quickjs | 15.705 | 0.263 | 41.802 | 42.511 | 37.528 [36.054, 38.567] |
| Map-integers | hermes | 12.585 | 0.384 | 40.036 | 41.245 | 21.418 [19.179, 24.173] |
| Set-integers | negu | 10.039 | 0.458 | 36.815 | 37.306 | — |
| Set-integers | quickjs | 15.805 | 0.709 | 43.555 | 47.982 | 37.199 [35.532, 39.606] |
| Set-integers | hermes | 12.371 | 0.602 | 38.913 | 39.763 | 17.881 [14.716, 19.904] |
| Map-mixed | negu | 23.502 | 1.831 | 51.159 | 51.67 | — |
| Map-mixed | quickjs | 25.718 | 4.775 | 51.392 | 53.928 | 4.15 [-37.806, 52.724] |
| Map-mixed | hermes | 16.489 | 0.914 | 42.513 | 43.321 | -37.465 [-103.387, -32.194] |
| Set-mixed | negu | 22.41 | 1.681 | 47.894 | 49.282 | — |
| Set-mixed | quickjs | 31.894 | 11.498 | 54.449 | 58.523 | 14.77 [1.058, 52.857] |
| Set-mixed | hermes | 16.819 | 1.732 | 44.369 | 55.423 | -35.464 [-39.648, -30.548] |
| Map-strings | negu | 64.671 | 3.648 | 68.556 | 74.378 | — |
| Map-strings | quickjs | 28.84 | 3.13 | 56.589 | 58.006 | -90.59 [-144.855, 1.242] |
| Map-strings | hermes | 21.835 | 0.675 | 47.206 | 52.159 | -192.445 [-208.324, -87.247] |
| Set-strings | negu | 64.383 | 2.178 | 66.967 | 67.594 | — |
| Set-strings | quickjs | 27.467 | 1.425 | 54.806 | 56.363 | -132.937 [-144.908, -3.707] |
| Set-strings | hermes | 21.23 | 0.655 | 47.867 | 48.692 | -196.729 [-206.006, -90.584] |
| Map-objects | negu | 25.926 | 1.497 | 51.819 | 52.751 | — |
| Map-objects | quickjs | 39.179 | 5.791 | 67.331 | 67.602 | 30.785 [23.344, 57.316] |
| Map-objects | hermes | 21.968 | 1.488 | 47.163 | 48.345 | -18.107 [-26.099, -8.953] |
| Set-objects | negu | 25.387 | 1.626 | 52.268 | 53.095 | — |
| Set-objects | quickjs | 57.258 | 9.028 | 65.656 | 66.496 | 42.737 [28.784, 58.63] |
| Set-objects | hermes | 21.428 | 0.881 | 47.405 | 47.88 | -21.298 [-24.656, -13.511] |

### Tiempo de CPU en milisegundos

El ahorro compara Negu con el motor de la fila. Un valor negativo indica más tiempo en Negu.

| Caso | Motor | Mediana | MAD | p95 | p99 | Ahorro % [IC 95 %] |
|---|---|---:|---:|---:|---:|---:|
| Map-integers | negu | 9.746 | 0.176 | 10.331 | 10.673 | — |
| Map-integers | quickjs | 15.56 | 0.241 | 16.293 | 16.944 | 37.853 [36.357, 38.922] |
| Map-integers | hermes | 12.538 | 0.369 | 13.723 | 13.987 | 22.236 [19.805, 24.706] |
| Set-integers | negu | 9.875 | 0.375 | 11.573 | 11.815 | — |
| Set-integers | quickjs | 15.622 | 0.606 | 19.881 | 22.361 | 39.026 [37.094, 40.242] |
| Set-integers | hermes | 12.235 | 0.514 | 13.89 | 14.134 | 19.401 [18.094, 21.578] |
| Map-mixed | negu | 22.245 | 0.867 | 24.846 | 24.954 | — |
| Map-mixed | quickjs | 23.159 | 1.243 | 27.026 | 27.397 | 5.6 [1.714, 7.559] |
| Map-mixed | hermes | 16.312 | 0.787 | 18.0 | 19.395 | -34.663 [-36.729, -30.336] |
| Set-mixed | negu | 21.584 | 1.014 | 24.927 | 26.286 | — |
| Set-mixed | quickjs | 21.879 | 1.629 | 32.817 | 39.66 | 3.234 [1.106, 5.521] |
| Set-mixed | hermes | 16.243 | 1.036 | 19.742 | 29.833 | -34.4 [-36.669, -29.872] |
| Map-strings | negu | 39.933 | 0.816 | 45.719 | 49.459 | — |
| Map-strings | quickjs | 26.915 | 0.749 | 31.388 | 32.422 | -48.363 [-51.454, -44.461] |
| Map-strings | hermes | 21.548 | 0.525 | 23.744 | 25.983 | -85.141 [-89.493, -82.915] |
| Set-strings | negu | 39.571 | 0.712 | 44.709 | 46.561 | — |
| Set-strings | quickjs | 26.826 | 0.721 | 30.034 | 31.987 | -48.881 [-49.778, -46.307] |
| Set-strings | hermes | 21.106 | 0.513 | 22.716 | 23.822 | -91.146 [-92.786, -87.696] |
| Map-objects | negu | 24.669 | 0.506 | 26.893 | 27.424 | — |
| Map-objects | quickjs | 35.17 | 1.45 | 39.608 | 40.645 | 29.357 [27.776, 31.378] |
| Map-objects | hermes | 21.535 | 0.548 | 22.898 | 23.439 | -15.589 [-19.663, -14.0] |
| Set-objects | negu | 24.789 | 0.866 | 26.399 | 27.251 | — |
| Set-objects | quickjs | 34.621 | 1.638 | 39.917 | 40.323 | 30.07 [28.913, 32.592] |
| Set-objects | hermes | 21.034 | 0.474 | 22.377 | 22.63 | -18.963 [-22.134, -14.951] |

## Regresión

Test262 `3bdf15a6e251`, Core ampliado. Se conservaron los 29 506 identificadores protegidos y se ganaron 95. Hubo 29 601 aprobados, 7 547 fallidos, 1 052 omitidos y cero cierres inesperados. Map aprobó 163 de 207, Set 360 de 384 y Object 3 168 de 3 415. Pasaron los 16 casos de Map.groupBy y los 18 de Object.groupBy. Los cinco controles del workspace pasaron, incluido el destino WebAssembly sin compilador.

## Método

- Base `98ec1e7fd076dc7c4c41e7a25de2635a06a92421` y cambios locales de ADR-0109. Core, T1 predeterminado, `cargo build --release -p negu-cli` y `rustc 1.97.1`. QuickJS-ng `v0.19.0` (`1be9d97`) y Hermes `static_h` (`2d30846`, binario `hermes` en Release con `-O3 -DNDEBUG`). Los tres leen el mismo archivo fuente. No interviene AOT.
- Ryzen 7 7730U, Linux 7.0.0-56-generic. Un proceso de carga a la vez. Cuota del 75 % de un núcleo, nice 15, memoria alta a 2 GiB, máxima a 3 GiB y sin swap. El grupo original de systemd persistía sin tareas. Se usó una copia de `scripts/limit-load.sh` con nombre de unidad por ejecución, el mismo bloqueo y los mismos límites.
- El [corredor](experiments/measure_collections.py) descarta un calentamiento por motor y caso. Alterna las seis permutaciones de tres motores en 30 rondas. Cada muestra arranca un proceso nuevo. Mide tiempo de pared desde el lanzamiento hasta la salida y CPU de usuario más sistema mediante `getrusage`. El límite de CPU puede introducir pausas en la pared. Se informa cada métrica por separado.
- Los enteros consecutivos se generan en el propio bucle. Las variantes con enteros permutados, cadenas y objetos incluyen construir el array de claves y volver a leerlo. La permutación usa `(i * 7919) % 64000`. Los resultados incluyen el coste de preparar las claves y ejecutar JavaScript.
- La dispersión es la mediana de las desviaciones absolutas respecto a la mediana. Los percentiles p95 y p99 se interpolan y son descriptivos. El ahorro por pareja es `100 × (1 − Negu / referencia)`. Los intervalos individuales del 95 % sobre su mediana usan 5 000 remuestreos de rondas con reposición y semilla 109. Se trata de un diagnóstico local, sin corrección por comparaciones múltiples.

## Reproducción

Desde la raíz y con los [motores fijados](README.md) disponibles, ejecutar en serie. Para repetir el control histórico, guardar antes el CLI de la revisión base como `benchmarks/results/collections/before`. Cambiar el nombre de campaña para obtener muestras nuevas. Con un directorio existente se recalculan los estadísticos a partir del CSV.

```sh
scripts/limit-load.sh cargo build --release -p negu-cli -p negu-test262
scripts/limit-load.sh python3 benchmarks/experiments/measure_collections.py candidate
scripts/limit-load.sh python3 benchmarks/experiments/measure_collections.py baseline --before
scripts/limit-load.sh target/release/negu-test262 run --profile core --expanded --compare-passlist conformance/regression_passlist.txt
```

El directorio local `benchmarks/results/collections/` conserva las muestras en `times.csv`, los programas de cada campaña y los hashes SHA-256 de los ejecutables en `environment.json` bajo el nombre de cada campaña. Los datos crudos se excluyen de Git.
