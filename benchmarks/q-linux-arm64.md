# Coste y amortización de T2

20261228T213945.655455Z · aarch64 CPU implementer=0x41 CPU part=0xd49 CPU revision=0 · Linux-7.0.0-1020-azure-aarch64-with-glibc2.39 · base ee074c3

Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos.

## Amortización frente a T1

Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.

| Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple |
|---|---|---|---|---|---|---|---|
| cold-call | off | 5.44 | [-3.31, 11.84] | — | — | — | no |
| cold-call | forced | -1937.39 | [-2088.68, -1828.69] | — | — | — | no |
| cold-call | auto | 0.34 | [-16.09, 7.14] | — | — | — | no |
| tiny-calls | off | -2.81 | [-6.78, 0.50] | — | — | — | no |
| tiny-calls | forced | 3.94 | [1.56, 12.29] | 2989 | 2989 | 2283 | no |
| tiny-calls | auto | 8.66 | [1.06, 12.80] | 2874 | 2906 | 1899 | sí |
| type-switch | off | -1.6 | [-4.47, 0.85] | — | — | — | no |
| type-switch | forced | -4.49 | [-5.91, -2.34] | — | — | — | no |
| type-switch | auto | -4.61 | [-7.31, -0.41] | — | — | — | no |
| arithmetic-calls | off | -160.89 | [-163.85, -0.99] | — | — | — | no |
| arithmetic-calls | forced | 79.73 | [79.62, 79.91] | 1 | 1 | 1 | sí |
| arithmetic-calls | auto | 69.85 | [69.47, 70.05] | 1 | 33 | 33 | sí |
| fibonacci | off | -1.04 | [-4.41, 0.64] | — | — | — | no |
| fibonacci | forced | -0.39 | [-1.49, 3.05] | — | — | — | no |
| fibonacci | auto | 0.74 | [-2.14, 2.34] | — | — | — | no |
| app-bundle | off | 0.3 | [-1.30, 3.54] | — | — | — | no |
| app-bundle | forced | 0.3 | [-1.31, 1.80] | — | — | — | no |
| app-bundle | auto | 0.21 | [-2.49, 3.52] | — | — | — | no |
| arithmetic-loop | off | -0.13 | [-1.14, 1.08] | — | — | — | no |
| arithmetic-loop | forced | -1.1 | [-2.37, 2.18] | — | — | — | no |
| arithmetic-loop | auto | 0.12 | [-1.32, 1.13] | — | — | — | no |

## Tiempo en µs

Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.

| Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99 |
|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 1.544 | 0.000 | 2.792 | 0.0 | 1.544 | 0.408 | 2.608 | 2.792 |
| cold-call | off | 1.488 | 0.000 | 1.896 | 0.536 | 1.488 | 0.164 | 1.799 | 1.896 |
| cold-call | forced | 31.182 | 29.442 | 53.973 | 52.565 | 31.182 | 4.563 | 35.854 | 53.973 |
| cold-call | auto | 1.620 | 0.000 | 2.632 | 1.456 | 1.620 | 0.303 | 2.216 | 2.632 |
| tiny-calls | t1 | 1.996 | 0.000 | 24694.997 | 0.0 | 548.205 | 7122.709 | 25217.772 | 25217.772 |
| tiny-calls | off | 2.059 | 0.000 | 52.333 | 47.629 | 563.585 | 18.594 | 590.853 | 590.853 |
| tiny-calls | forced | 26.178 | 23.910 | 54.044 | 53.932 | 513.239 | 16.705 | 548.863 | 548.863 |
| tiny-calls | auto | 2.192 | 22.986 | 183.565 | 183.445 | 499.129 | 52.597 | 677.813 | 677.813 |
| type-switch | t1 | 2.144 | 0.000 | 56.565 | 0.0 | 860.494 | 20.005 | 913.126 | 913.126 |
| type-switch | off | 1.944 | 0.000 | 24695.396 | 24695.116 | 882.757 | 7131.138 | 25582.081 | 25582.081 |
| type-switch | forced | 25.370 | 22.939 | 63.02 | 62.748 | 898.948 | 16.511 | 943.977 | 943.977 |
| type-switch | auto | 2.056 | 22.959 | 26694.787 | 26694.491 | 900.622 | 7699.386 | 27569.021 | 27569.021 |
| arithmetic-calls | t1 | 64.388 | 0.000 | 109.322 | 0.0 | 15814.890 | 118.042 | 15954.934 | 15954.934 |
| arithmetic-calls | off | 63.276 | 0.000 | 25761.564 | 25702.655 | 41421.819 | 12562.917 | 41684.876 | 41684.876 |
| arithmetic-calls | forced | 53.269 | 36.190 | 57.668 | -6.792 | 3190.430 | 15.451 | 3232.996 | 3232.996 |
| arithmetic-calls | auto | 64.236 | 36.233 | 85.171 | 26.559 | 4769.019 | 24.544 | 4807.821 | 4807.821 |
| fibonacci | t1 | 21.407 | 0.000 | 375.497 | 0.0 | 2043.452 | 116.764 | 2435.116 | 2435.116 |
| fibonacci | off | 21.559 | 0.000 | 26708.481 | 26693.282 | 2100.149 | 7713.042 | 28806.793 | 28806.793 |
| fibonacci | forced | 24.142 | 2.151 | 52.045 | 36.317 | 2047.035 | 25.586 | 2097.649 | 2097.649 |
| fibonacci | auto | 21.674 | 1.872 | 46.037 | 24.998 | 2039.236 | 43.948 | 2123.951 | 2123.951 |
| app-bundle | t1 | 648.293 | 0.000 | 697.157 | 0.0 | 648.293 | 23.389 | 697.157 | 697.157 |
| app-bundle | off | 648.901 | 0.000 | 686.519 | 55.878 | 648.901 | 17.306 | 686.519 | 686.519 |
| app-bundle | forced | 654.932 | 0.000 | 674.591 | 42.31 | 654.932 | 14.454 | 674.591 | 674.591 |
| app-bundle | auto | 649.588 | 0.000 | 660.24 | 23.935 | 649.588 | 11.495 | 660.240 | 660.240 |
| arithmetic-loop | t1 | 1147319.047 | 0.000 | 1163001.6 | 0.0 | 1147319.047 | 13742.520 | 1163001.600 | 1163001.600 |
| arithmetic-loop | off | 1147168.056 | 0.000 | 1162774.486 | 30178.505 | 1147168.056 | 13892.783 | 1162774.486 | 1162774.486 |
| arithmetic-loop | forced | 1159597.947 | 0.000 | 1161895.871 | 28257.358 | 1159597.947 | 13756.046 | 1161895.871 | 1161895.871 |
| arithmetic-loop | auto | 1148299.293 | 0.000 | 1163497.76 | 29006.713 | 1148299.293 | 13970.768 | 1163497.760 | 1163497.760 |

## Actividad y memoria

Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.

| Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 4000 |
| cold-call | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 4000 |
| cold-call | forced | 1 | 1 | 0 | 0.0 | 0 | 4432 | 0 | 7190 | 70286 | 4000 |
| cold-call | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 4000 |
| tiny-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 4128 |
| tiny-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 4128 |
| tiny-calls | forced | 1 | 4096 | 0 | 0.0 | 3 | 4432 | 0 | 7190 | 70286 | 4128 |
| tiny-calls | auto | 33 | 4064 | 0 | 0.0 | 3 | 4432 | 0 | 7190 | 70286 | 4128 |
| type-switch | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 4128 |
| type-switch | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 4128 |
| type-switch | forced | 1 | 1028 | 2 | 0.195 | 3 | 4432 | 4432 | 7190 | 96398 | 4128 |
| type-switch | auto | 33 | 996 | 2 | 0.201 | 3 | 4432 | 4432 | 7190 | 96398 | 4128 |
| arithmetic-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 4000 |
| arithmetic-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 4000 |
| arithmetic-calls | forced | 1 | 256 | 0 | 0.0 | 3 | 5680 | 0 | 62522 | 70288 | 4000 |
| arithmetic-calls | auto | 33 | 224 | 0 | 0.0 | 3 | 5680 | 0 | 62522 | 70288 | 4000 |
| fibonacci | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 4000 |
| fibonacci | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 4000 |
| fibonacci | forced | 0 | 0 | 0 | — | 3 | 0 | 0 | 48212 | 70283 | 4000 |
| fibonacci | auto | 0 | 0 | 0 | — | 3 | 0 | 0 | 48212 | 70283 | 4000 |
| app-bundle | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 7644 |
| app-bundle | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 7646 |
| app-bundle | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 7644 |
| app-bundle | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 7644 |
| arithmetic-loop | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 4000 |
| arithmetic-loop | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 4000 |
| arithmetic-loop | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 4000 |
| arithmetic-loop | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 4000 |

## Curvas acumuladas

Mediana en µs tras N llamadas. El CSV local conserva cada punto.

| Carga | N | T1 | Desactivado | Forzado | Automático |
|---|---|---|---|---|---|
| cold-call | 1 | 1.544 | 1.488 | 31.182 | 1.62 |
| tiny-calls | 1 | 1.996 | 2.0595 | 26.178 | 2.1915 |
| tiny-calls | 8 | 3.2035 | 3.196 | 27.506 | 3.464 |
| tiny-calls | 32 | 6.2435 | 6.376 | 31.222 | 6.544 |
| tiny-calls | 33 | 6.3675 | 6.5 | 31.334 | 30.29 |
| tiny-calls | 34 | 6.4795 | 6.62 | 31.442 | 30.466 |
| tiny-calls | 64 | 10.0475 | 10.3 | 34.594 | 34.414 |
| tiny-calls | 128 | 17.59 | 18.2955 | 41.3655 | 41.2215 |
| tiny-calls | 256 | 32.6295 | 34.5015 | 54.849 | 54.593 |
| tiny-calls | 512 | 62.777 | 65.641 | 81.8435 | 81.57 |
| tiny-calls | 1024 | 122.783 | 128.2755 | 136.1965 | 135.687 |
| tiny-calls | 1028 | 142.506 | 148.091 | 154.7315 | 155.014 |
| tiny-calls | 2048 | 262.114 | 273.7 | 264.216 | 262.18 |
| tiny-calls | 4096 | 548.205 | 563.5845 | 513.239 | 499.129 |
| type-switch | 1 | 2.144 | 1.944 | 25.3705 | 2.056 |
| type-switch | 8 | 3.392 | 3.3 | 26.5545 | 3.304 |
| type-switch | 32 | 6.304 | 6.56 | 29.3985 | 6.3835 |
| type-switch | 33 | 6.416 | 6.68 | 29.5065 | 29.938 |
| type-switch | 34 | 6.536 | 6.796 | 29.6265 | 30.146 |
| type-switch | 64 | 10.1395 | 10.5115 | 32.8225 | 34.106 |
| type-switch | 128 | 17.7995 | 18.4355 | 39.694 | 41.0895 |
| type-switch | 256 | 32.7945 | 34.1265 | 53.246 | 54.8365 |
| type-switch | 512 | 62.766 | 65.249 | 80.3395 | 81.715 |
| type-switch | 1024 | 122.7185 | 127.8975 | 134.728 | 136.044 |
| type-switch | 1028 | 145.164 | 149.3035 | 170.046 | 171.022 |
| type-switch | 2048 | 382.258 | 392.679 | 427.9065 | 410.357 |
| type-switch | 4096 | 860.494 | 882.757 | 898.9485 | 900.622 |
| arithmetic-calls | 1 | 64.388 | 63.276 | 53.269 | 64.236 |
| arithmetic-calls | 8 | 506.0735 | 495.358 | 136.9755 | 496.27 |
| arithmetic-calls | 32 | 1985.155 | 1978.316 | 432.226 | 1964.696 |
| arithmetic-calls | 33 | 2046.5195 | 2043.9035 | 444.133 | 2019.0615 |
| arithmetic-calls | 34 | 2107.724 | 2105.3485 | 456.096 | 2031.1445 |
| arithmetic-calls | 64 | 3953.7435 | 3962.1875 | 817.32 | 2389.195 |
| arithmetic-calls | 128 | 7922.1865 | 7972.659 | 1614.306 | 3191.299 |
| arithmetic-calls | 256 | 15814.8905 | 41421.8185 | 3190.4305 | 4769.019 |
| fibonacci | 1 | 21.407 | 21.559 | 24.142 | 21.6745 |
| fibonacci | 8 | 129.38 | 133.452 | 133.556 | 131.148 |
| fibonacci | 32 | 511.7205 | 516.373 | 516.337 | 515.1245 |
| fibonacci | 33 | 550.034 | 552.0825 | 552.326 | 552.6985 |
| fibonacci | 34 | 565.357 | 567.7615 | 567.885 | 568.0135 |
| fibonacci | 64 | 1025.2855 | 1058.884 | 1031.5895 | 1030.705 |
| fibonacci | 128 | 2043.452 | 2100.149 | 2047.035 | 2039.236 |
| app-bundle | 1 | 648.2925 | 648.901 | 654.932 | 649.5885 |
| arithmetic-loop | 1 | 1147319.047 | 1147168.0555 | 1159597.9465 | 1148299.2935 |

## AOT LLVM O2

Programa completo con arranque en µs. Una compilación con enlace por carga. El conductor difiere de las llamadas del host.

| Carga | Compilación | Bytes | Proceso | DE | p95 | p99 |
|---|---|---|---|---|---|---|
| cold-call | 313901.149 | 8261992 | 1702.469 | 4706.731 | 1947.970 | 27486.770 |
| tiny-calls | 352206.214 | 8261992 | 4544.232 | 56.017 | 4631.559 | 4631.559 |
| type-switch | 400536.903 | 8261992 | 25742.993 | 12594.774 | 52763.835 | 52763.835 |
| arithmetic-calls | 387633.357 | 8262016 | 231662.472 | 13469.915 | 257162.306 | 257162.306 |
| fibonacci | 329412.814 | 8261992 | 22621.226 | 11466.275 | 48428.923 | 48428.923 |
| app-bundle | 16197516.354 | 9399008 | 3214.229 | 7460.659 | 29077.723 | 29077.723 |
| arithmetic-loop | 317636.19 | 8261960 | 316907.550 | 11559.604 | 343026.194 | 343026.194 |
