# Coste y amortización de T2

20261228T142432.340028Z · AMD Ryzen 7 7730U with Radeon Graphics · Linux-7.0.0-56-generic-x86_64-with-glibc2.43 · base ff58df4

Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos.

## Amortización frente a T1

Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.

| Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple |
|---|---|---|---|---|---|---|---|
| cold-call | off | 12.19 | [-10.08, 21.37] | — | — | — | no |
| cold-call | forced | -1844.84 | [-1924.04, -1539.63] | — | — | — | no |
| cold-call | auto | 14.14 | [7.44, 19.96] | — | — | — | no |
| tiny-calls | off | -1.01 | [-9.12, 5.56] | — | — | — | no |
| tiny-calls | forced | 4.86 | [-3.29, 11.71] | 1556 | 1556 | — | no |
| tiny-calls | auto | 5.44 | [-1.48, 9.41] | 2452 | 2484 | — | no |
| type-switch | off | -10.63 | [-25.09, -2.84] | — | — | — | no |
| type-switch | forced | -7.72 | [-26.61, 2.17] | — | — | — | no |
| type-switch | auto | -1.01 | [-13.39, 0.43] | — | — | — | no |
| arithmetic-calls | off | -144.01 | [-153.83, -61.61] | — | — | — | no |
| arithmetic-calls | forced | 92.37 | [91.86, 92.46] | 1 | 1 | 1 | sí |
| arithmetic-calls | auto | 79.69 | [79.12, 80.96] | 1 | 33 | 34 | sí |
| fibonacci | off | -6.92 | [-11.49, 5.70] | — | — | — | no |
| fibonacci | forced | -0.41 | [-8.72, 10.42] | — | — | — | no |
| fibonacci | auto | 4.22 | [-2.56, 10.80] | — | — | — | no |
| app-bundle | off | -0.71 | [-13.20, 7.87] | — | — | — | no |
| app-bundle | forced | -3.96 | [-21.63, 3.59] | — | — | — | no |
| app-bundle | auto | 4.39 | [-3.13, 8.62] | — | — | — | no |
| arithmetic-loop | off | -1.33 | [-3.69, 1.35] | — | — | — | no |
| arithmetic-loop | forced | 0.14 | [-1.03, 1.15] | — | — | — | no |
| arithmetic-loop | auto | -0.31 | [-1.22, 1.97] | — | — | — | no |

## Tiempo en µs

Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.

| Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99 |
|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 1.368 | 0.000 | 6.653 | 0.0 | 1.368 | 1.057 | 2.996 | 6.653 |
| cold-call | off | 1.202 | 0.000 | 2.726 | 1.362 | 1.202 | 0.575 | 2.696 | 2.726 |
| cold-call | forced | 25.231 | 24.130 | 34.0 | 31.725 | 25.231 | 3.914 | 32.276 | 34.000 |
| cold-call | auto | 1.023 | 0.000 | 3.598 | 1.323 | 1.023 | 0.728 | 2.966 | 3.598 |
| tiny-calls | t1 | 2.164 | 0.000 | 26.384 | 0.0 | 446.164 | 47.071 | 564.007 | 564.007 |
| tiny-calls | off | 2.099 | 0.000 | 47.417 | 27.907 | 427.235 | 133.705 | 871.494 | 871.494 |
| tiny-calls | forced | 25.828 | 24.109 | 44.4 | 42.637 | 408.810 | 38.716 | 518.022 | 518.022 |
| tiny-calls | auto | 1.748 | 23.287 | 51.335 | 51.234 | 420.603 | 25.732 | 476.266 | 476.266 |
| type-switch | t1 | 1.698 | 0.000 | 36.995 | 0.0 | 728.312 | 99.822 | 972.407 | 972.407 |
| type-switch | off | 1.804 | 0.000 | 44.451 | 38.498 | 821.950 | 149.246 | 1131.124 | 1131.124 |
| type-switch | forced | 24.360 | 22.697 | 46.405 | 45.132 | 785.029 | 118.078 | 1057.833 | 1057.833 |
| type-switch | auto | 1.522 | 24.290 | 26861.402 | 26861.181 | 776.557 | 7827.759 | 27914.968 | 27914.968 |
| arithmetic-calls | t1 | 68.816 | 0.000 | 161.88 | 0.0 | 16848.940 | 792.761 | 19173.417 | 19173.417 |
| arithmetic-calls | off | 69.532 | 0.000 | 26963.152 | 26899.531 | 41502.112 | 11366.975 | 44920.024 | 44920.024 |
| arithmetic-calls | forced | 37.081 | 31.034 | 48.96 | -18.157 | 1314.916 | 99.063 | 1579.121 | 1579.121 |
| arithmetic-calls | auto | 72.974 | 31.619 | 133.172 | 71.927 | 3445.495 | 160.476 | 3618.487 | 3618.487 |
| fibonacci | t1 | 20.582 | 0.000 | 77.188 | 0.0 | 1881.639 | 386.162 | 3079.646 | 3079.646 |
| fibonacci | off | 20.291 | 0.000 | 24892.84 | 24869.733 | 1952.829 | 7350.330 | 27467.774 | 27467.774 |
| fibonacci | forced | 21.759 | 1.147 | 21921.937 | 21905.012 | 1891.147 | 6426.020 | 24168.443 | 24168.443 |
| fibonacci | auto | 22.250 | 1.989 | 26882.02 | 26868.012 | 1890.454 | 7826.467 | 28988.788 | 28988.788 |
| app-bundle | t1 | 539.856 | 0.000 | 895.868 | 0.0 | 539.856 | 107.185 | 895.868 | 895.868 |
| app-bundle | off | 556.540 | 0.000 | 697.603 | 191.651 | 556.540 | 61.659 | 697.603 | 697.603 |
| app-bundle | forced | 569.196 | 0.000 | 24953.486 | 24446.792 | 569.196 | 7030.427 | 24953.486 | 24953.486 |
| app-bundle | auto | 513.603 | 0.000 | 672.362 | 166.41 | 513.603 | 52.599 | 672.362 | 672.362 |
| arithmetic-loop | t1 | 1110872.837 | 0.000 | 1144250.446 | 0.0 | 1110872.837 | 16318.236 | 1144250.446 | 1144250.446 |
| arithmetic-loop | off | 1128595.609 | 0.000 | 1164731.046 | 55186.984 | 1128595.609 | 23620.095 | 1164731.046 | 1164731.046 |
| arithmetic-loop | forced | 1112388.583 | 0.000 | 1227180.884 | 82930.438 | 1112388.583 | 34884.210 | 1227180.884 | 1227180.884 |
| arithmetic-loop | auto | 1112200.228 | 0.000 | 1150485.382 | 21342.213 | 1112200.228 | 12825.103 | 1150485.382 | 1150485.382 |

## Actividad y memoria

Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.

| Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5202 |
| cold-call | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5116 |
| cold-call | forced | 1 | 1 | 0 | 0.0 | 0 | 4384 | 0 | 16430 | 70286 | 5164 |
| cold-call | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5150 |
| tiny-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 5242 |
| tiny-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 5218 |
| tiny-calls | forced | 1 | 4096 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70286 | 5240 |
| tiny-calls | auto | 33 | 4064 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70286 | 5230 |
| type-switch | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 5340 |
| type-switch | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 5258 |
| type-switch | forced | 1 | 1028 | 2 | 0.195 | 3 | 4384 | 4384 | 16430 | 96398 | 5304 |
| type-switch | auto | 33 | 996 | 2 | 0.201 | 3 | 4384 | 4384 | 16430 | 96398 | 5338 |
| arithmetic-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 5074 |
| arithmetic-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 5100 |
| arithmetic-calls | forced | 1 | 256 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70288 | 5132 |
| arithmetic-calls | auto | 33 | 224 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70288 | 5116 |
| fibonacci | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 5098 |
| fibonacci | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 5188 |
| fibonacci | forced | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70283 | 5134 |
| fibonacci | auto | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70283 | 5190 |
| app-bundle | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8742 |
| app-bundle | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8686 |
| app-bundle | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8774 |
| app-bundle | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8762 |
| arithmetic-loop | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5172 |
| arithmetic-loop | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5128 |
| arithmetic-loop | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5134 |
| arithmetic-loop | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5150 |

## Curvas acumuladas

Mediana en µs tras N llamadas. El CSV local conserva cada punto.

| Carga | N | T1 | Desactivado | Forzado | Automático |
|---|---|---|---|---|---|
| cold-call | 1 | 1.368 | 1.2025 | 25.231 | 1.023 |
| tiny-calls | 1 | 2.1645 | 2.0995 | 25.8275 | 1.7485 |
| tiny-calls | 8 | 3.0015 | 2.9105 | 26.7695 | 2.7915 |
| tiny-calls | 32 | 5.111 | 5.141 | 28.8495 | 5.1715 |
| tiny-calls | 33 | 5.1965 | 5.236 | 28.9345 | 28.793 |
| tiny-calls | 34 | 5.2815 | 5.3215 | 29.0195 | 29.023 |
| tiny-calls | 64 | 8.391 | 8.112 | 31.5765 | 31.7715 |
| tiny-calls | 128 | 14.7405 | 14.089 | 37.127 | 37.3015 |
| tiny-calls | 256 | 27.3435 | 25.853 | 48.087 | 48.1155 |
| tiny-calls | 512 | 52.7445 | 49.376 | 70.052 | 69.8845 |
| tiny-calls | 1024 | 101.8775 | 99.062 | 114.618 | 113.5825 |
| tiny-calls | 1028 | 121.7095 | 120.16 | 134.7305 | 130.3625 |
| tiny-calls | 2048 | 222.2005 | 216.6525 | 219.7075 | 220.182 |
| tiny-calls | 4096 | 446.1645 | 427.235 | 408.8105 | 420.6025 |
| type-switch | 1 | 1.6985 | 1.804 | 24.3595 | 1.5225 |
| type-switch | 8 | 2.501 | 2.6805 | 25.2575 | 2.555 |
| type-switch | 32 | 4.801 | 5.0135 | 27.2315 | 4.6655 |
| type-switch | 33 | 4.901 | 5.1085 | 27.312 | 29.655 |
| type-switch | 34 | 5.001 | 5.2035 | 27.392 | 29.9005 |
| type-switch | 64 | 7.872 | 8.4915 | 29.782 | 32.6325 |
| type-switch | 128 | 13.805 | 15.9055 | 35.054 | 38.476 |
| type-switch | 256 | 26.16 | 31.545 | 45.5195 | 49.7875 |
| type-switch | 512 | 50.249 | 61.5375 | 66.525 | 72.248 |
| type-switch | 1024 | 97.6085 | 121.332 | 108.484 | 117.351 |
| type-switch | 1028 | 121.017 | 146.258 | 133.8205 | 141.6395 |
| type-switch | 2048 | 323.4235 | 378.6125 | 341.831 | 360.04 |
| type-switch | 4096 | 728.312 | 821.95 | 785.0285 | 776.5565 |
| arithmetic-calls | 1 | 68.8155 | 69.532 | 37.081 | 72.9735 |
| arithmetic-calls | 8 | 535.333 | 548.224 | 71.978 | 548.1395 |
| arithmetic-calls | 32 | 2138.429 | 2223.7885 | 186.7415 | 2177.1295 |
| arithmetic-calls | 33 | 2206.1145 | 2288.18 | 191.4715 | 2213.654 |
| arithmetic-calls | 34 | 2275.247 | 2352.5665 | 196.201 | 2218.604 |
| arithmetic-calls | 64 | 4266.5005 | 4450.5335 | 338.16 | 2362.654 |
| arithmetic-calls | 128 | 8479.361 | 21075.437 | 669.1915 | 2701.3145 |
| arithmetic-calls | 256 | 16848.94 | 41502.112 | 1314.9155 | 3445.495 |
| fibonacci | 1 | 20.582 | 20.291 | 21.7595 | 22.25 |
| fibonacci | 8 | 124.4795 | 125.12 | 129.4435 | 132.1235 |
| fibonacci | 32 | 468.383 | 489.704 | 475.5365 | 494.774 |
| fibonacci | 33 | 497.1515 | 519.986 | 503.0825 | 525.928 |
| fibonacci | 34 | 510.7645 | 534.761 | 517.537 | 540.4775 |
| fibonacci | 64 | 960.3965 | 977.179 | 950.8215 | 973.6675 |
| fibonacci | 128 | 1881.6395 | 1952.8285 | 1891.147 | 1890.454 |
| app-bundle | 1 | 539.8565 | 556.54 | 569.196 | 513.603 |
| arithmetic-loop | 1 | 1110872.8375 | 1128595.609 | 1112388.5835 | 1112200.2275 |

## AOT LLVM O2

Programa completo con arranque en µs. Una compilación con enlace por carga. El conductor difiere de las llamadas del host.

| Carga | Compilación | Bytes | Proceso | DE | p95 | p99 |
|---|---|---|---|---|---|---|
| cold-call | 416975.378 | 8374352 | 3042.526 | 7028.233 | 25376.074 | 34696.287 |
| tiny-calls | 484952.336 | 8374352 | 4012.354 | 150.730 | 4238.727 | 4238.727 |
| type-switch | 505158.273 | 8378448 | 26955.922 | 12761.397 | 53482.658 | 53482.658 |
| arithmetic-calls | 483660.957 | 8378448 | 123160.620 | 11587.784 | 145288.748 | 145288.748 |
| fibonacci | 441208.632 | 8374352 | 20295.757 | 12149.297 | 46140.126 | 46140.126 |
| app-bundle | 15929189.437 | 9736640 | 3538.184 | 253.621 | 3953.906 | 3953.906 |
| arithmetic-loop | 433352.214 | 8374320 | 137166.399 | 14028.928 | 167008.707 | 167008.707 |
