# Coste y amortización de T2

20261228T201436.838725Z · AMD Ryzen 7 7730U with Radeon Graphics · Linux-7.0.0-56-generic-x86_64-with-glibc2.43 · base 03ae3cc

Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos.

## Amortización frente a T1

Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.

| Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple |
|---|---|---|---|---|---|---|---|
| cold-call | off | 17.91 | [2.12, 31.67] | — | — | — | no |
| cold-call | forced | -1788.98 | [-1883.76, -1354.08] | — | — | — | no |
| cold-call | auto | 25.14 | [15.49, 30.63] | — | — | — | no |
| tiny-calls | off | -0.17 | [-9.41, 9.70] | — | — | — | no |
| tiny-calls | forced | 4.96 | [-9.24, 8.63] | 2145 | 2145 | — | no |
| tiny-calls | auto | 4.95 | [-9.83, 15.39] | — | — | — | no |
| type-switch | off | -0.48 | [-4.03, 9.17] | — | — | — | no |
| type-switch | forced | -3.14 | [-12.39, 6.82] | — | — | — | no |
| type-switch | auto | -9.11 | [-15.99, 7.72] | — | — | — | no |
| arithmetic-calls | off | -4.65 | [-153.26, 3.48] | — | — | — | no |
| arithmetic-calls | forced | 92.9 | [92.65, 93.08] | 1 | 1 | 1 | sí |
| arithmetic-calls | auto | 80.9 | [80.17, 81.92] | 1 | 33 | 35 | sí |
| fibonacci | off | -4.39 | [-19.03, 5.38] | — | — | — | no |
| fibonacci | forced | -3.97 | [-13.82, 5.36] | — | — | — | no |
| fibonacci | auto | 0.85 | [-9.36, 12.69] | — | — | — | no |
| app-bundle | off | 0.23 | [-1.94, 2.35] | — | — | — | no |
| app-bundle | forced | -0.49 | [-4.82, 1.14] | — | — | — | no |
| app-bundle | auto | -0.76 | [-10.07, 4.00] | — | — | — | no |
| arithmetic-loop | off | 0.38 | [-1.70, 3.42] | — | — | — | no |
| arithmetic-loop | forced | 0.45 | [-1.53, 2.75] | — | — | — | no |
| arithmetic-loop | auto | 0.9 | [0.10, 2.94] | — | — | — | no |

## Tiempo en µs

Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.

| Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99 |
|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 1.177 | 0.000 | 2.966 | 0.0 | 1.177 | 0.526 | 2.705 | 2.966 |
| cold-call | off | 0.957 | 0.000 | 3.717 | 2.455 | 0.957 | 0.733 | 2.856 | 3.717 |
| cold-call | forced | 22.657 | 21.110 | 80.4 | 79.378 | 22.657 | 12.068 | 54.142 | 80.400 |
| cold-call | auto | 0.931 | 0.000 | 2.074 | 0.491 | 0.931 | 0.277 | 1.553 | 2.074 |
| tiny-calls | t1 | 1.849 | 0.000 | 37.289 | 0.0 | 408.636 | 134.931 | 833.325 | 833.325 |
| tiny-calls | off | 1.744 | 0.000 | 37.039 | 15.519 | 414.087 | 105.695 | 695.805 | 695.805 |
| tiny-calls | forced | 23.058 | 21.450 | 47.729 | 46.176 | 390.943 | 153.922 | 912.333 | 912.333 |
| tiny-calls | auto | 1.813 | 21.329 | 43.732 | 43.591 | 432.452 | 99.297 | 631.870 | 631.870 |
| type-switch | t1 | 1.668 | 0.000 | 26125.918 | 0.0 | 740.342 | 7578.860 | 27006.202 | 27006.202 |
| type-switch | off | 1.754 | 0.000 | 48.721 | 24.105 | 727.771 | 107.453 | 1067.123 | 1067.123 |
| type-switch | forced | 24.441 | 22.998 | 41.117 | 28.734 | 762.060 | 101.031 | 1055.164 | 1055.164 |
| type-switch | auto | 1.533 | 20.578 | 42.91 | 31.98 | 803.472 | 84.098 | 941.017 | 941.017 |
| arithmetic-calls | t1 | 72.305 | 0.000 | 211.786 | 0.0 | 17253.598 | 484.898 | 17862.616 | 17862.616 |
| arithmetic-calls | off | 67.135 | 0.000 | 28238.135 | 28128.47 | 17622.209 | 13955.849 | 45503.021 | 45503.021 |
| arithmetic-calls | forced | 31.820 | 25.743 | 47.218 | -22.201 | 1211.533 | 175.441 | 1781.375 | 1781.375 |
| arithmetic-calls | auto | 66.760 | 31.104 | 204.943 | 144.239 | 3282.936 | 280.891 | 4008.176 | 4008.176 |
| fibonacci | t1 | 20.613 | 0.000 | 71.394 | 0.0 | 1848.268 | 402.891 | 2986.272 | 2986.272 |
| fibonacci | off | 20.424 | 0.000 | 24170.484 | 24143.604 | 1955.529 | 7064.567 | 26514.649 | 26514.649 |
| fibonacci | forced | 22.312 | 1.583 | 53.841 | 34.915 | 1917.809 | 264.139 | 2707.864 | 2707.864 |
| fibonacci | auto | 19.602 | 1.718 | 53.31 | 33.272 | 1815.263 | 381.904 | 2816.816 | 2816.816 |
| app-bundle | t1 | 513.179 | 0.000 | 23707.659 | 0.0 | 513.179 | 6694.988 | 23707.659 | 23707.659 |
| app-bundle | off | 515.288 | 0.000 | 702.032 | 193.572 | 515.288 | 54.500 | 702.032 | 702.032 |
| app-bundle | forced | 528.062 | 0.000 | 566.649 | 53.73 | 528.062 | 22.066 | 566.649 | 566.649 |
| app-bundle | auto | 516.961 | 0.000 | 1192.99 | 687.355 | 516.961 | 199.846 | 1192.990 | 1192.990 |
| arithmetic-loop | t1 | 1127176.345 | 0.000 | 1189141.631 | 0.0 | 1127176.345 | 25949.925 | 1189141.631 | 1189141.631 |
| arithmetic-loop | off | 1126545.231 | 0.000 | 1189935.495 | 68652.469 | 1126545.231 | 20702.820 | 1189935.495 | 1189935.495 |
| arithmetic-loop | forced | 1125811.219 | 0.000 | 1167651.107 | 42283.277 | 1125811.219 | 19039.751 | 1167651.107 | 1167651.107 |
| arithmetic-loop | auto | 1125278.803 | 0.000 | 1145479.188 | 10426.797 | 1125278.803 | 9145.521 | 1145479.188 | 1145479.188 |

## Actividad y memoria

Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.

| Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cold-call | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5130 |
| cold-call | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5106 |
| cold-call | forced | 1 | 1 | 0 | 0.0 | 0 | 4384 | 0 | 16430 | 70286 | 5134 |
| cold-call | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70286 | 5124 |
| tiny-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 5236 |
| tiny-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70286 | 5196 |
| tiny-calls | forced | 1 | 4096 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70286 | 5226 |
| tiny-calls | auto | 33 | 4064 | 0 | 0.0 | 3 | 4384 | 0 | 16430 | 70286 | 5220 |
| type-switch | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 5346 |
| type-switch | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 96398 | 5302 |
| type-switch | forced | 1 | 1028 | 2 | 0.195 | 3 | 4384 | 4384 | 16430 | 96398 | 5274 |
| type-switch | auto | 33 | 996 | 2 | 0.201 | 3 | 4384 | 4384 | 16430 | 96398 | 5292 |
| arithmetic-calls | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 5080 |
| arithmetic-calls | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70288 | 5060 |
| arithmetic-calls | forced | 1 | 256 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70288 | 5120 |
| arithmetic-calls | auto | 33 | 224 | 0 | 0.0 | 3 | 5176 | 0 | 148322 | 70288 | 5102 |
| fibonacci | t1 | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 5130 |
| fibonacci | off | 0 | 0 | 0 | — | 3 | 0 | 0 | 0 | 70283 | 5102 |
| fibonacci | forced | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70283 | 5096 |
| fibonacci | auto | 0 | 0 | 0 | — | 3 | 0 | 0 | 114212 | 70283 | 5092 |
| app-bundle | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8808 |
| app-bundle | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8752 |
| app-bundle | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8706 |
| app-bundle | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 314241 | 8704 |
| arithmetic-loop | t1 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5138 |
| arithmetic-loop | off | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5132 |
| arithmetic-loop | forced | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5108 |
| arithmetic-loop | auto | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 | 70064 | 5142 |

## Curvas acumuladas

Mediana en µs tras N llamadas. El CSV local conserva cada punto.

| Carga | N | T1 | Desactivado | Forzado | Automático |
|---|---|---|---|---|---|
| cold-call | 1 | 1.1775 | 0.9565 | 22.6575 | 0.9315 |
| tiny-calls | 1 | 1.8485 | 1.744 | 23.0585 | 1.8135 |
| tiny-calls | 8 | 2.585 | 2.5895 | 23.91 | 2.5495 |
| tiny-calls | 32 | 4.769 | 4.7135 | 25.7985 | 4.939 |
| tiny-calls | 33 | 4.854 | 4.7935 | 25.8785 | 26.3495 |
| tiny-calls | 34 | 4.944 | 4.874 | 25.9585 | 26.605 |
| tiny-calls | 64 | 7.73 | 7.549 | 28.3985 | 29.2055 |
| tiny-calls | 128 | 13.517 | 13.266 | 33.647 | 35.545 |
| tiny-calls | 256 | 24.953 | 24.4885 | 46.167 | 46.995 |
| tiny-calls | 512 | 47.487 | 46.8825 | 66.6775 | 69.678 |
| tiny-calls | 1024 | 91.7275 | 91.6875 | 108.979 | 113.5475 |
| tiny-calls | 1028 | 118.128 | 114.1395 | 125.599 | 129.948 |
| tiny-calls | 2048 | 208.148 | 210.457 | 212.358 | 212.0285 |
| tiny-calls | 4096 | 408.636 | 414.087 | 390.943 | 432.4525 |
| type-switch | 1 | 1.668 | 1.7535 | 24.4405 | 1.533 |
| type-switch | 8 | 2.479 | 2.565 | 25.703 | 2.4295 |
| type-switch | 32 | 4.5585 | 4.769 | 27.8085 | 4.729 |
| type-switch | 33 | 4.6385 | 4.859 | 27.8935 | 25.7125 |
| type-switch | 34 | 4.7285 | 4.944 | 27.9835 | 25.9225 |
| type-switch | 64 | 7.2885 | 7.579 | 30.493 | 28.592 |
| type-switch | 128 | 12.889 | 13.3495 | 35.66 | 34.1535 |
| type-switch | 256 | 24.0045 | 24.534 | 45.985 | 44.339 |
| type-switch | 512 | 48.3565 | 47.1355 | 66.6195 | 68.1265 |
| type-switch | 1024 | 92.814 | 93.409 | 109.5495 | 108.1595 |
| type-switch | 1028 | 114.842 | 111.949 | 134.365 | 131.24 |
| type-switch | 2048 | 310.215 | 318.4045 | 351.7725 | 352.0845 |
| type-switch | 4096 | 740.3425 | 727.771 | 762.06 | 803.472 |
| arithmetic-calls | 1 | 72.3045 | 67.135 | 31.8195 | 66.7595 |
| arithmetic-calls | 8 | 600.2115 | 512.5875 | 63.213 | 517.978 |
| arithmetic-calls | 32 | 2159.104 | 2040.1875 | 170.4675 | 2171.965 |
| arithmetic-calls | 33 | 2228.2285 | 2125.0265 | 174.8605 | 2209.796 |
| arithmetic-calls | 34 | 2297.3525 | 2209.1 | 179.264 | 2214.9805 |
| arithmetic-calls | 64 | 4175.253 | 4258.0535 | 312.1875 | 2365.007 |
| arithmetic-calls | 128 | 8533.9285 | 8350.798 | 617.9085 | 2698.3135 |
| arithmetic-calls | 256 | 17253.598 | 17622.2085 | 1211.533 | 3282.9355 |
| fibonacci | 1 | 20.6135 | 20.4235 | 22.312 | 19.6015 |
| fibonacci | 8 | 125.3735 | 120.936 | 129.3825 | 119.9945 |
| fibonacci | 32 | 486.572 | 465.916 | 490.402 | 454.5965 |
| fibonacci | 33 | 513.833 | 531.6575 | 519.311 | 487.503 |
| fibonacci | 34 | 527.724 | 547.4015 | 534.0635 | 501.284 |
| fibonacci | 64 | 973.1475 | 1024.7415 | 968.4955 | 916.395 |
| fibonacci | 128 | 1848.2685 | 1955.529 | 1917.8085 | 1815.263 |
| app-bundle | 1 | 513.179 | 515.288 | 528.062 | 516.961 |
| arithmetic-loop | 1 | 1127176.345 | 1126545.231 | 1125811.2195 | 1125278.8035 |

## AOT LLVM O2

Programa completo con arranque en µs. Una compilación con enlace por carga. El conductor difiere de las llamadas del host.

| Carga | Compilación | Bytes | Proceso | DE | p95 | p99 |
|---|---|---|---|---|---|---|
| cold-call | 420772.318 | 8374352 | 2085.238 | 4538.934 | 4136.892 | 26949.418 |
| tiny-calls | 429996.387 | 8374352 | 4022.052 | 7171.364 | 28773.977 | 28773.977 |
| type-switch | 508364.434 | 8378448 | 24852.518 | 12679.840 | 50832.625 | 50832.625 |
| arithmetic-calls | 470800.668 | 8378448 | 126104.800 | 12944.320 | 150361.119 | 150361.119 |
| fibonacci | 422358.131 | 8374352 | 18127.840 | 11678.746 | 45695.363 | 45695.363 |
| app-bundle | 15715074.044 | 9736640 | 3362.019 | 276.895 | 4011.898 | 4011.898 |
| arithmetic-loop | 424435.013 | 8374320 | 133496.866 | 12636.275 | 157286.422 | 157286.422 |
