# Coste y amortización de T2

20261229T002523.664583Z · Cobalt 200 · Windows-11-10.0.26200-SP0 · base 387edf6

Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos.

Piloto de Windows sin AOT ni medición de RSS. GitHub Actions Windows, workers=1, sin cuota de CPU ni de RAM. Comparar únicamente modos dentro del mismo ejecutor.

## Amortización frente a T1

Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.

| Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple |
|---|---|---|---|---|---|---|---|
| cold-call | off | 1.02 | [-2.08, 6.06] | — | — | — | no |
| cold-call | forced | -428.22 | [-449.47, -412.66] | — | — | — | no |
| cold-call | auto | 3.06 | [0.00, 4.12] | — | — | — | no |
| tiny-calls | off | -4.74 | [-7.11, -3.26] | — | — | — | no |
| tiny-calls | forced | 13.49 | [11.67, 15.19] | — | — | — | no |
| tiny-calls | auto | 10.27 | [9.38, 12.73] | — | — | — | no |
| type-switch | off | -3.65 | [-4.93, -0.82] | — | — | — | no |
| type-switch | forced | -2.46 | [-4.78, -0.67] | — | — | — | no |
| type-switch | auto | -1.91 | [-3.71, 1.90] | — | — | — | no |
| arithmetic-calls | off | 4.88 | [1.14, 8.64] | — | — | — | no |
| arithmetic-calls | forced | 84.7 | [84.09, 85.07] | 1 | 1 | 1 | sí |
| arithmetic-calls | auto | 73.25 | [72.03, 73.80] | 1 | 33 | 33 | sí |
| fibonacci | off | 1.68 | [-2.96, 3.16] | — | — | — | no |
| fibonacci | forced | -0.45 | [-2.19, 3.18] | — | — | — | no |
| fibonacci | auto | -0.67 | [-1.93, 2.01] | — | — | — | no |
| app-bundle | off | -0.13 | [-1.60, 1.79] | — | — | — | no |
| app-bundle | forced | -4.09 | [-7.78, -1.39] | — | — | — | no |
| app-bundle | auto | -0.63 | [-3.48, 0.61] | — | — | — | no |
| arithmetic-loop | off | -0.02 | [-0.22, 0.19] | — | — | — | no |
| arithmetic-loop | forced | -0.12 | [-0.43, 0.13] | — | — | — | no |
| arithmetic-loop | auto | 0.0 | [-0.31, 0.11] | — | — | — | no |

## Tiempo en µs

Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.

| Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99 |
|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 4.900 | 0.000 | 9.1 | 0.0 | 4.900 | 0.925 | 6.800 | 9.100 |
| cold-call | off | 4.750 | 0.000 | 8.2 | 2.2 | 4.750 | 0.696 | 6.100 | 8.200 |
| cold-call | forced | 25.850 | 21.700 | 34.8 | 30.0 | 25.850 | 2.441 | 30.900 | 34.800 |
| cold-call | auto | 4.700 | 0.000 | 5.4 | 0.4 | 4.700 | 0.150 | 5.000 | 5.400 |
| tiny-calls | t1 | 4.900 | 0.000 | 32.4 | 0.0 | 519.800 | 8.833 | 530.400 | 530.400 |
| tiny-calls | off | 4.850 | 0.000 | 22.3 | 13.1 | 548.050 | 7.705 | 557.400 | 557.400 |
| tiny-calls | forced | 25.550 | 21.550 | 42.5 | 37.6 | 446.050 | 7.918 | 468.300 | 468.300 |
| tiny-calls | auto | 4.800 | 20.450 | 30.5 | 28.8 | 459.550 | 21.305 | 521.900 | 521.900 |
| type-switch | t1 | 4.750 | 0.000 | 63.9 | 0.0 | 925.950 | 35.996 | 1005.700 | 1005.700 |
| type-switch | off | 4.700 | 0.000 | 62.4 | 61.0 | 959.800 | 31.512 | 1055.000 | 1055.000 |
| type-switch | forced | 24.500 | 20.400 | 76.3 | 43.1 | 948.550 | 26.739 | 1032.100 | 1032.100 |
| type-switch | auto | 4.700 | 20.150 | 33.6 | 25.7 | 947.600 | 11.611 | 967.100 | 967.100 |
| arithmetic-calls | t1 | 60.800 | 0.000 | 438.1 | 0.0 | 14628.150 | 443.326 | 15192.100 | 15192.100 |
| arithmetic-calls | off | 58.850 | 0.000 | 100.8 | 34.0 | 13768.450 | 555.682 | 14721.400 | 14721.400 |
| arithmetic-calls | forced | 39.400 | 26.250 | 44.9 | -15.7 | 2247.150 | 86.603 | 2323.500 | 2323.500 |
| arithmetic-calls | auto | 60.300 | 35.500 | 77.0 | 21.4 | 3918.050 | 167.365 | 4106.300 | 4106.300 |
| fibonacci | t1 | 21.950 | 0.000 | 39.9 | 0.0 | 1585.800 | 112.768 | 1936.900 | 1936.900 |
| fibonacci | off | 20.500 | 0.000 | 35.6 | 17.7 | 1570.650 | 63.172 | 1741.400 | 1741.400 |
| fibonacci | forced | 27.150 | 6.050 | 82.0 | 70.0 | 1564.500 | 41.009 | 1644.000 | 1644.000 |
| fibonacci | auto | 20.500 | 4.900 | 59.6 | 24.2 | 1599.650 | 39.582 | 1644.600 | 1644.600 |
| app-bundle | t1 | 702.700 | 0.000 | 732.6 | 0.0 | 702.700 | 14.465 | 732.600 | 732.600 |
| app-bundle | off | 701.950 | 0.000 | 721.9 | 26.3 | 701.950 | 10.049 | 721.900 | 721.900 |
| app-bundle | forced | 729.550 | 0.000 | 808.0 | 75.4 | 729.550 | 30.541 | 808.000 | 808.000 |
| app-bundle | auto | 704.100 | 0.000 | 787.8 | 95.8 | 704.100 | 27.579 | 787.800 | 787.800 |
| arithmetic-loop | t1 | 645534.600 | 0.000 | 648441.0 | 0.0 | 645534.600 | 1546.572 | 648441.000 | 648441.000 |
| arithmetic-loop | off | 645334.950 | 0.000 | 652468.5 | 7595.0 | 645334.950 | 2449.233 | 652468.500 | 652468.500 |
| arithmetic-loop | forced | 646156.950 | 0.000 | 680950.1 | 35116.5 | 646156.950 | 11000.733 | 680950.100 | 680950.100 |
| arithmetic-loop | auto | 646186.450 | 0.000 | 679511.6 | 34896.9 | 646186.450 | 9796.035 | 679511.600 | 679511.600 |

## Actividad y memoria

Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.

| Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| cold-call | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| cold-call | forced | 1 | 1 | 0 | 0.0 | 0 | 4432 | 0 | 7190 | 70825 | — |
| cold-call | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | forced | 1 | 4096 | 0 | 0.0 | 3 | 4432 | 0 | 7190 | 70825 | — |
| tiny-calls | auto | 33 | 4064 | 0 | 0.0 | 3 | 4432 | 0 | 7190 | 70825 | — |
| type-switch | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96937 | — |
| type-switch | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96937 | — |
| type-switch | forced | 1 | 1028 | 2 | 0.195 | 3 | 4432 | 4432 | 7190 | 96937 | — |
| type-switch | auto | 33 | 996 | 2 | 0.201 | 3 | 4432 | 4432 | 7190 | 96937 | — |
| arithmetic-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70827 | — |
| arithmetic-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70827 | — |
| arithmetic-calls | forced | 1 | 256 | 0 | 0.0 | 3 | 5680 | 0 | 62522 | 70827 | — |
| arithmetic-calls | auto | 33 | 224 | 0 | 0.0 | 3 | 5680 | 0 | 62522 | 70827 | — |
| fibonacci | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70822 | — |
| fibonacci | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70822 | — |
| fibonacci | forced | 0 | 0 | 0 | — | 3 | 0 | 0 | 48212 | 70822 | — |
| fibonacci | auto | 0 | 0 | 0 | — | 3 | 0 | 0 | 48212 | 70822 | — |
| app-bundle | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314780 | — |
| app-bundle | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314780 | — |
| app-bundle | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314780 | — |
| app-bundle | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314780 | — |
| arithmetic-loop | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70603 | — |
| arithmetic-loop | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70603 | — |
| arithmetic-loop | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70603 | — |
| arithmetic-loop | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70603 | — |

## Curvas acumuladas

Mediana en µs tras N llamadas. El CSV local conserva cada punto.

| Carga | N | T1 | Desactivado | Forzado | Automático |
|---|---|---|---|---|---|
| cold-call | 1 | 4.9 | 4.75 | 25.85 | 4.7 |
| tiny-calls | 1 | 4.9 | 4.85 | 25.55 | 4.8 |
| tiny-calls | 8 | 6.05 | 5.95 | 26.6 | 5.9 |
| tiny-calls | 32 | 8.8 | 9.0 | 29.15 | 8.8 |
| tiny-calls | 33 | 8.9 | 9.1 | 29.25 | 29.75 |
| tiny-calls | 34 | 9.0 | 9.2 | 29.3 | 29.95 |
| tiny-calls | 64 | 12.35 | 12.95 | 32.25 | 33.15 |
| tiny-calls | 128 | 19.6 | 20.7 | 38.4 | 39.25 |
| tiny-calls | 256 | 34.4 | 36.5 | 50.35 | 51.5 |
| tiny-calls | 512 | 63.85 | 67.35 | 74.6 | 76.45 |
| tiny-calls | 1024 | 122.55 | 129.2 | 123.05 | 125.4 |
| tiny-calls | 1028 | 146.05 | 151.2 | 142.2 | 146.0 |
| tiny-calls | 2048 | 267.1 | 283.85 | 240.1 | 250.15 |
| tiny-calls | 4096 | 519.8 | 548.05 | 446.05 | 459.55 |
| type-switch | 1 | 4.75 | 4.7 | 24.5 | 4.7 |
| type-switch | 8 | 5.75 | 5.7 | 25.65 | 5.85 |
| type-switch | 32 | 8.65 | 8.7 | 28.1 | 8.75 |
| type-switch | 33 | 8.75 | 8.8 | 28.2 | 29.3 |
| type-switch | 34 | 8.85 | 8.9 | 28.3 | 29.5 |
| type-switch | 64 | 12.3 | 12.45 | 31.15 | 32.95 |
| type-switch | 128 | 19.7 | 20.25 | 37.25 | 39.05 |
| type-switch | 256 | 35.1 | 35.85 | 49.55 | 50.9 |
| type-switch | 512 | 64.15 | 66.6 | 78.1 | 74.95 |
| type-switch | 1024 | 123.4 | 129.0 | 126.0 | 122.75 |
| type-switch | 1028 | 148.15 | 154.7 | 156.25 | 152.35 |
| type-switch | 2048 | 428.25 | 436.1 | 425.75 | 422.55 |
| type-switch | 4096 | 925.95 | 959.8 | 948.55 | 947.6 |
| arithmetic-calls | 1 | 60.8 | 58.85 | 39.4 | 60.3 |
| arithmetic-calls | 8 | 461.3 | 436.95 | 94.45 | 460.6 |
| arithmetic-calls | 32 | 1810.9 | 1776.45 | 292.0 | 1801.2 |
| arithmetic-calls | 33 | 1866.75 | 1832.05 | 299.7 | 1840.6 |
| arithmetic-calls | 34 | 1924.6 | 1889.5 | 307.45 | 1848.8 |
| arithmetic-calls | 64 | 3633.3 | 3560.5 | 540.1 | 2119.65 |
| arithmetic-calls | 128 | 7332.5 | 6906.4 | 1083.95 | 2717.5 |
| arithmetic-calls | 256 | 14628.15 | 13768.45 | 2247.15 | 3918.05 |
| fibonacci | 1 | 21.95 | 20.5 | 27.15 | 20.5 |
| fibonacci | 8 | 103.4 | 99.85 | 107.45 | 99.75 |
| fibonacci | 32 | 388.9 | 382.55 | 391.95 | 380.75 |
| fibonacci | 33 | 423.45 | 414.4 | 423.0 | 419.0 |
| fibonacci | 34 | 434.5 | 425.5 | 434.6 | 430.5 |
| fibonacci | 64 | 777.4 | 773.5 | 789.5 | 771.95 |
| fibonacci | 128 | 1585.8 | 1570.65 | 1564.5 | 1599.65 |
| app-bundle | 1 | 702.7 | 701.95 | 729.55 | 704.1 |
| arithmetic-loop | 1 | 645534.6 | 645334.95 | 646156.95 | 646186.45 |
