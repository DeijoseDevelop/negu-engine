# Coste y amortización de T2

20261229T002141.398839Z · AMD EPYC 7763 64-Core Processor · Windows-2025Server-10.0.26100-SP0 · base 387edf6

Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos.

Piloto de Windows sin AOT ni medición de RSS. GitHub Actions Windows, workers=1, sin cuota de CPU ni de RAM. Comparar únicamente modos dentro del mismo ejecutor.

## Amortización frente a T1

Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.

| Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple |
|---|---|---|---|---|---|---|---|
| cold-call | off | -11.86 | [-14.39, -8.17] | — | — | — | no |
| cold-call | forced | -346.25 | [-358.37, -327.48] | — | — | — | no |
| cold-call | auto | -13.73 | [-15.02, -10.60] | — | — | — | no |
| tiny-calls | off | 2.92 | [-6.16, 4.08] | — | — | — | no |
| tiny-calls | forced | 6.62 | [3.75, 8.10] | — | — | — | no |
| tiny-calls | auto | 5.55 | [-0.43, 7.00] | — | — | — | no |
| type-switch | off | -4.03 | [-7.76, -2.49] | — | — | — | no |
| type-switch | forced | -8.73 | [-13.71, -3.80] | — | — | — | no |
| type-switch | auto | -6.5 | [-7.93, -4.59] | — | — | — | no |
| arithmetic-calls | off | -0.0 | [-0.24, 5.46] | — | — | — | no |
| arithmetic-calls | forced | 92.92 | [92.89, 93.38] | 1 | 1 | 1 | sí |
| arithmetic-calls | auto | 81.35 | [81.26, 82.26] | 1 | 33 | 33 | sí |
| fibonacci | off | 1.49 | [-1.25, 3.88] | — | — | — | no |
| fibonacci | forced | 0.31 | [-1.67, 5.63] | — | — | — | no |
| fibonacci | auto | 2.66 | [0.16, 4.76] | — | — | — | no |
| app-bundle | off | -0.02 | [-2.89, 2.96] | — | — | — | no |
| app-bundle | forced | 0.87 | [-2.57, 3.62] | — | — | — | no |
| app-bundle | auto | -1.47 | [-5.71, 1.34] | — | — | — | no |
| arithmetic-loop | off | -0.32 | [-0.50, 0.49] | — | — | — | no |
| arithmetic-loop | forced | 0.51 | [-1.27, 0.70] | — | — | — | no |
| arithmetic-loop | auto | -0.81 | [-1.80, 0.69] | — | — | — | no |

## Tiempo en µs

Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.

| Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99 |
|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 9.750 | 0.000 | 14.3 | 0.0 | 9.750 | 1.381 | 14.100 | 14.300 |
| cold-call | off | 10.800 | 0.000 | 17.7 | 5.4 | 10.800 | 1.499 | 14.600 | 17.700 |
| cold-call | forced | 43.750 | 33.800 | 87.8 | 77.2 | 43.750 | 9.283 | 60.500 | 87.800 |
| cold-call | auto | 10.700 | 0.000 | 16.8 | 7.5 | 10.700 | 1.329 | 14.000 | 16.800 |
| tiny-calls | t1 | 10.600 | 0.000 | 39.7 | 0.0 | 650.500 | 17.966 | 696.200 | 696.200 |
| tiny-calls | off | 12.300 | 0.000 | 44.0 | 35.0 | 633.500 | 178.453 | 1097.000 | 1097.000 |
| tiny-calls | forced | 44.000 | 33.450 | 69.8 | 59.4 | 606.800 | 27.450 | 687.900 | 687.900 |
| tiny-calls | auto | 11.400 | 34.050 | 70.6 | 70.5 | 613.650 | 29.723 | 700.000 | 700.000 |
| type-switch | t1 | 10.300 | 0.000 | 46.7 | 0.0 | 1168.200 | 43.136 | 1298.000 | 1298.000 |
| type-switch | off | 11.900 | 0.000 | 92.0 | 59.2 | 1218.000 | 275.566 | 2169.200 | 2169.200 |
| type-switch | forced | 47.200 | 34.900 | 72.3 | 56.7 | 1259.700 | 74.732 | 1472.000 | 1472.000 |
| type-switch | auto | 11.450 | 35.000 | 58.5 | 49.2 | 1238.800 | 279.901 | 2208.200 | 2208.200 |
| arithmetic-calls | t1 | 105.600 | 0.000 | 2528.5 | 0.0 | 24011.900 | 2876.657 | 33462.500 | 33462.500 |
| arithmetic-calls | off | 105.700 | 0.000 | 226.0 | 134.3 | 23941.000 | 826.369 | 26810.700 | 26810.700 |
| arithmetic-calls | forced | 66.750 | 50.300 | 93.9 | -20.2 | 1697.200 | 411.000 | 3118.200 | 3118.200 |
| arithmetic-calls | auto | 105.450 | 56.700 | 198.7 | 106.5 | 4487.000 | 219.858 | 5250.900 | 5250.900 |
| fibonacci | t1 | 37.500 | 0.000 | 155.0 | 0.0 | 2782.250 | 83.302 | 2930.400 | 2930.400 |
| fibonacci | off | 37.000 | 0.000 | 117.3 | 60.2 | 2721.050 | 554.760 | 4628.500 | 4628.500 |
| fibonacci | forced | 44.750 | 7.950 | 65.6 | 45.5 | 2744.800 | 68.744 | 2880.600 | 2880.600 |
| fibonacci | auto | 36.350 | 8.800 | 132.2 | 75.1 | 2719.600 | 513.808 | 4475.900 | 4475.900 |
| app-bundle | t1 | 1144.650 | 0.000 | 1206.0 | 0.0 | 1144.650 | 33.111 | 1206.000 | 1206.000 |
| app-bundle | off | 1138.050 | 0.000 | 1223.6 | 74.3 | 1138.050 | 38.085 | 1223.600 | 1223.600 |
| app-bundle | forced | 1124.600 | 0.000 | 1198.9 | 60.8 | 1124.600 | 27.564 | 1198.900 | 1198.900 |
| app-bundle | auto | 1158.650 | 0.000 | 1945.1 | 761.7 | 1158.650 | 256.109 | 1945.100 | 1945.100 |
| arithmetic-loop | t1 | 1149212.750 | 0.000 | 1182662.4 | 0.0 | 1149212.750 | 12323.606 | 1182662.400 | 1182662.400 |
| arithmetic-loop | off | 1149332.100 | 0.000 | 1167264.0 | 22729.3 | 1149332.100 | 8973.065 | 1167264.000 | 1167264.000 |
| arithmetic-loop | forced | 1153831.450 | 0.000 | 1164394.8 | 22623.0 | 1153831.450 | 11094.224 | 1164394.800 | 1164394.800 |
| arithmetic-loop | auto | 1161134.850 | 0.000 | 1178418.3 | 27751.9 | 1161134.850 | 11013.952 | 1178418.300 | 1178418.300 |

## Actividad y memoria

Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.

| Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| cold-call | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| cold-call | forced | 1 | 1 | 0 | 0.0 | 0 | 4384 | 0 | 16430 | 70825 | — |
| cold-call | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70825 | — |
| tiny-calls | forced | 1 | 4096 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70825 | — |
| tiny-calls | auto | 33 | 4064 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70825 | — |
| type-switch | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96937 | — |
| type-switch | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96937 | — |
| type-switch | forced | 1 | 1028 | 2 | 0.195 | 3 | 4384 | 4384 | 16430 | 96937 | — |
| type-switch | auto | 33 | 996 | 2 | 0.201 | 3 | 4384 | 4384 | 16430 | 96937 | — |
| arithmetic-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70827 | — |
| arithmetic-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70827 | — |
| arithmetic-calls | forced | 1 | 256 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70827 | — |
| arithmetic-calls | auto | 33 | 224 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70827 | — |
| fibonacci | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70822 | — |
| fibonacci | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70822 | — |
| fibonacci | forced | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70822 | — |
| fibonacci | auto | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70822 | — |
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
| cold-call | 1 | 9.75 | 10.8 | 43.75 | 10.7 |
| tiny-calls | 1 | 10.6 | 12.3 | 44.0 | 11.4 |
| tiny-calls | 8 | 11.85 | 13.55 | 45.3 | 12.7 |
| tiny-calls | 32 | 15.4 | 17.0 | 48.4 | 16.1 |
| tiny-calls | 33 | 15.5 | 17.15 | 48.55 | 50.75 |
| tiny-calls | 34 | 15.65 | 17.3 | 48.75 | 51.05 |
| tiny-calls | 64 | 19.85 | 21.3 | 53.35 | 54.85 |
| tiny-calls | 128 | 29.0 | 29.95 | 61.05 | 62.65 |
| tiny-calls | 256 | 47.05 | 47.4 | 76.35 | 78.25 |
| tiny-calls | 512 | 83.15 | 82.5 | 107.85 | 109.6 |
| tiny-calls | 1024 | 155.75 | 153.35 | 169.8 | 173.15 |
| tiny-calls | 1028 | 187.15 | 181.95 | 201.3 | 201.4 |
| tiny-calls | 2048 | 331.3 | 322.25 | 325.8 | 327.2 |
| tiny-calls | 4096 | 650.5 | 633.5 | 606.8 | 613.65 |
| type-switch | 1 | 10.3 | 11.9 | 47.2 | 11.45 |
| type-switch | 8 | 11.55 | 13.1 | 48.4 | 12.85 |
| type-switch | 32 | 14.95 | 16.3 | 51.3 | 16.35 |
| type-switch | 33 | 15.1 | 16.45 | 51.4 | 52.6 |
| type-switch | 34 | 15.25 | 16.55 | 51.5 | 52.85 |
| type-switch | 64 | 19.4 | 20.65 | 55.05 | 56.65 |
| type-switch | 128 | 28.25 | 29.5 | 62.85 | 64.45 |
| type-switch | 256 | 46.15 | 46.65 | 78.75 | 80.55 |
| type-switch | 512 | 82.3 | 81.9 | 109.75 | 113.05 |
| type-switch | 1024 | 153.85 | 152.4 | 172.8 | 176.6 |
| type-switch | 1028 | 192.65 | 190.0 | 221.65 | 221.35 |
| type-switch | 2048 | 524.65 | 536.25 | 584.4 | 563.5 |
| type-switch | 4096 | 1168.2 | 1218.0 | 1259.7 | 1238.8 |
| arithmetic-calls | 1 | 105.6 | 105.7 | 66.75 | 105.45 |
| arithmetic-calls | 8 | 748.15 | 748.1 | 109.35 | 749.0 |
| arithmetic-calls | 32 | 3000.95 | 2989.05 | 254.75 | 2993.6 |
| arithmetic-calls | 33 | 3097.4 | 3080.7 | 260.75 | 3060.85 |
| arithmetic-calls | 34 | 3195.9 | 3175.15 | 266.75 | 3067.2 |
| arithmetic-calls | 64 | 5987.55 | 6001.6 | 446.7 | 3247.25 |
| arithmetic-calls | 128 | 11996.85 | 11988.05 | 863.5 | 3684.65 |
| arithmetic-calls | 256 | 24011.9 | 23941.0 | 1697.2 | 4487.0 |
| fibonacci | 1 | 37.5 | 37.0 | 44.75 | 36.35 |
| fibonacci | 8 | 183.05 | 180.8 | 189.25 | 178.1 |
| fibonacci | 32 | 677.85 | 683.85 | 682.65 | 682.1 |
| fibonacci | 33 | 725.8 | 730.45 | 728.25 | 744.2 |
| fibonacci | 34 | 746.5 | 750.6 | 748.3 | 763.8 |
| fibonacci | 64 | 1397.2 | 1382.05 | 1394.65 | 1369.6 |
| fibonacci | 128 | 2782.25 | 2721.05 | 2744.8 | 2719.6 |
| app-bundle | 1 | 1144.65 | 1138.05 | 1124.6 | 1158.65 |
| arithmetic-loop | 1 | 1149212.75 | 1149332.1 | 1153831.45 | 1161134.85 |
