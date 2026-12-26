# ADR-0055: especializar el bucle T1 y validar las escrituras por época

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5
- **Especificación v4.0:** §§10–11, 21–23

## Contexto

Las operaciones de escritura, llamadas y accesos a celdas ocurren dentro de bucles con presupuesto por instrucción. Una IC que evita la búsqueda de setters debe invalidarse cuando cambia la cadena de prototipos. Las shapes de diccionario admiten cambios en el sitio.

## Opciones consideradas

### Opción A — Consultar siempre los descriptores

Conserva una ruta única pero repite búsquedas también en sitios monomórficos.

### Opción B — Validar una época y conservar el camino lento

Requiere más metadatos por sitio y puede invalidar entradas ajenas al cambio. Mantiene el límite de bytes por instancia y permite reutilizar slots de datos propios.

### Opción C — Generar código máquina

Se descarta por las condiciones de entrada de la fase 7.

## Decisión

Adoptar B. Las entradas propias de shapes rápidas usan época cero. Los diccionarios y transiciones comprueban la época actual, también en AOT. Se conserva el camino general para proxies, accesores y fallos de caché. El intérprete retiene el módulo activo, lee operandos del mismo slice, especializa booleanos, números, celdas y escrituras densas, y copia los argumentos antes de completar el marco. El compilador evita restaurar el valor antiguo de actualizaciones descartadas de identificadores. La división del despacho nativo conserva el límite de reentrada y la prueba de pila de 1 MiB.

## Evidencia

Para reproducir el árbol medido, aplicar `benchmarks/results/adr55/source.patch` (SHA-256 `b7ce9150d68a1fc486c8691335b304be6d625a65c1532d832c7f3ea5a3e3d67c`) a `290eead1dec497240645103c516f4c9b34696acb`. El SHA-256 del CLI fue `809e56b8af1218ae85be3d26a1d9580420f6876069297a633188e9acd6c3a19b`.

Se ejecutaron los cinco comandos de AGENTS.md §6, la matriz de perfiles, la suite AOT y la passlist previa (16409/16409). El corpus de 57 casos dio 1929 bytes idénticos en QuickJS-ng, Negu y AOT.

`cargo build --release -p negu-cli -p negu-lab` seguido de `target/release/negu-lab measure negu quickjs-ng`. Proceso completo con arranque, Core T1. En cada directorio local bajo `benchmarks/results/`, `raw.json`, `summary.json`, `environment.json` y `report.md` conservan muestras, entorno, tamaños y resultados. Ambas mediciones incluyen cambios locales sobre el commit indicado. La comparación histórica incluye los cambios de perfiles y las correcciones posteriores a la referencia. Las diferencias son descriptivas y no aíslan el efecto causal de cada optimización.

- `20261226T145700Z_deiver-HP-Laptop-15-fc0xxx`, base `893d9394905f7ec878570e32ec8087c756682a1b`, AMD Ryzen 7 7730U with Radeon Graphics, GNU/Linux 7.0.0-56-generic x86_64, rustc 1.97.1 (8bab26f4f 2026-07-14), cargo --release -p negu-cli (Core, --tier t1) (dirty=true, RUSTFLAGS=). CLI de 2598832 B.
- `20261226T191753Z_deiver-HP-Laptop-15-fc0xxx`, base `290eead1dec497240645103c516f4c9b34696acb`, AMD Ryzen 7 7730U with Radeon Graphics, GNU/Linux 7.0.0-56-generic x86_64, rustc 1.97.1 (8bab26f4f 2026-07-14), cargo --release -p negu-cli (Core, --tier t1) (dirty=true, RUSTFLAGS=). CLI de 2635856 B.

QuickJS-ng v0.19.0, `1be9d97be830a174ac53ff64fa3d819d264c62df`, GCC 15.2.0, `-O3 -DNDEBUG`. Cada celda indica antes → después. Tiempos en ms y mediana de los picos RSS en KiB.

### negu · fuente

| Carga | n | Mediana | Desviación estándar | p95 | p99 | RSS |
|---|---:|---:|---:|---:|---:|---:|
| startup | 30 | 1.777 → 1.785 | 0.179 → 0.165 | 2.039 → 2.138 | 2.073 → 2.217 | 4336 → 4400 |
| fibonacci | 10 | 123.786 → 107.451 | 1.448 → 2.865 | 126.552 → 112.567 | 126.828 → 113.474 | 4488 → 4424 |
| arithmetic-loop | 10 | 3137.899 → 1331.271 | 88.839 → 10.929 | 3338.399 → 1352.599 | 3374.700 → 1356.184 | 4398 → 4436 |
| string-build | 10 | 36.184 → 17.177 | 1.114 → 0.413 | 37.775 → 17.611 | 37.892 → 17.749 | 8284 → 8328 |
| array-ops | 10 | 769.320 → 685.100 | 14.391 → 19.467 | 798.760 → 724.642 | 809.772 → 736.506 | 18106 → 18088 |
| object-shapes | 10 | 224.023 → 142.142 | 152.543 → 3.301 | 508.806 → 148.876 | 667.710 → 149.144 | 22250 → 22620 |
| closures | 10 | 215.365 → 122.454 | 2.603 → 3.724 | 218.505 → 129.489 | 218.637 → 130.603 | 5012 → 4874 |
| app-bundle | 10 | 9.861 → 10.209 | 0.993 → 0.771 | 11.709 → 11.446 | 11.928 → 11.717 | 8090 → 8018 |
| richards | 10 | 1276.514 → 1022.374 | 19.328 → 79.143 | 1294.117 → 1149.686 | 1296.310 → 1172.180 | 5060 → 5008 |
| deltablue | 10 | 1851.800 → 1490.166 | 19.725 → 34.893 | 1875.815 → 1563.194 | 1876.458 → 1582.221 | 6046 → 5954 |

### quickjs-ng · fuente

| Carga | n | Mediana | Desviación estándar | p95 | p99 | RSS |
|---|---:|---:|---:|---:|---:|---:|
| startup | 30 | 1.452 → 1.327 | 0.213 → 0.554 | 1.911 → 1.971 | 1.939 → 3.533 | 3500 → 3470 |
| fibonacci | 10 | 30.557 → 31.882 | 0.682 → 1.502 | 31.512 → 34.322 | 31.810 → 34.498 | 3480 → 3432 |
| arithmetic-loop | 10 | 225.177 → 237.602 | 9.475 → 27.412 | 239.944 → 286.307 | 243.790 → 311.798 | 3440 → 3464 |
| string-build | 10 | 9.532 → 7.750 | 0.449 → 0.425 | 10.178 → 8.451 | 10.209 → 8.502 | 3828 → 3752 |
| array-ops | 10 | 313.427 → 321.349 | 3.761 → 56.026 | 318.159 → 449.512 | 318.328 → 481.765 | 26904 → 26826 |
| object-shapes | 10 | 103.005 → 105.162 | 8.748 → 4.145 | 123.259 → 113.301 | 124.630 → 114.489 | 33178 → 33116 |
| closures | 10 | 29.302 → 31.358 | 0.867 → 1.484 | 31.046 → 33.858 | 31.284 → 34.303 | 3664 → 3682 |
| app-bundle | 10 | 7.456 → 7.394 | 0.471 → 0.422 | 8.228 → 8.209 | 8.255 → 8.355 | 4108 → 4156 |
| richards | 10 | 418.252 → 436.929 | 28.469 → 9.115 | 479.261 → 456.165 | 500.839 → 460.622 | 3560 → 3610 |
| deltablue | 10 | 796.358 → 832.546 | 5.335 → 7.257 | 807.414 → 839.611 | 807.684 → 840.311 | 3830 → 3854 |

### negu · precompilado

| Carga | n | Mediana | Desviación estándar | p95 | p99 | RSS |
|---|---:|---:|---:|---:|---:|---:|
| startup@nbc | 30 | 1.744 → 1.703 | 0.168 → 0.169 | 2.036 → 1.948 | 2.154 → 2.113 | 3860 → 3832 |
| fibonacci@nbc | 10 | 126.082 → 104.924 | 14.213 → 2.430 | 153.515 → 110.069 | 167.074 → 111.126 | 3868 → 3838 |
| arithmetic-loop@nbc | 10 | 3164.788 → 1337.775 | 58.456 → 23.945 | 3278.115 → 1385.897 | 3292.180 → 1391.681 | 3852 → 3816 |
| string-build@nbc | 10 | 33.265 → 19.512 | 1.372 → 1.408 | 35.403 → 21.388 | 35.541 → 21.659 | 7728 → 7774 |
| array-ops@nbc | 10 | 777.299 → 681.602 | 6.611 → 27.080 | 785.741 → 733.032 | 786.554 → 752.237 | 17526 → 17248 |
| object-shapes@nbc | 10 | 229.714 → 146.757 | 3.974 → 4.850 | 233.960 → 154.481 | 234.717 → 155.856 | 21676 → 21932 |
| closures@nbc | 10 | 218.537 → 121.254 | 5.701 → 16.172 | 229.889 → 152.071 | 234.344 → 167.407 | 4430 → 4260 |
| app-bundle@nbc | 10 | 3.601 → 3.525 | 0.355 → 0.264 | 4.330 → 3.898 | 4.489 → 3.921 | 4718 → 4528 |
| richards@nbc | 10 | 1276.661 → 935.903 | 53.769 → 9.888 | 1390.283 → 953.492 | 1423.014 → 961.353 | 4250 → 4264 |
| deltablue@nbc | 10 | 1839.468 → 1475.053 | 8.711 → 13.531 | 1853.454 → 1501.559 | 1855.807 → 1507.560 | 5250 → 5236 |

### quickjs-ng · precompilado

| Carga | n | Mediana | Desviación estándar | p95 | p99 | RSS |
|---|---:|---:|---:|---:|---:|---:|
| startup@bc | 30 | 1.208 → 1.146 | 0.174 → 0.455 | 1.501 → 1.837 | 1.716 → 2.936 | 3474 → 3218 |
| fibonacci@bc | 10 | 30.278 → 31.858 | 1.098 → 0.618 | 32.482 → 32.749 | 32.759 → 32.844 | 3468 → 3214 |
| arithmetic-loop@bc | 10 | 229.910 → 237.362 | 22.762 → 6.810 | 273.515 → 244.102 | 295.036 → 244.904 | 3420 → 3140 |
| string-build@bc | 10 | 8.761 → 8.093 | 0.384 → 0.509 | 9.395 → 8.818 | 9.395 → 9.027 | 3884 → 3750 |
| array-ops@bc | 10 | 311.353 → 320.431 | 2.260 → 2.629 | 315.456 → 323.974 | 316.190 → 324.193 | 26870 → 26608 |
| object-shapes@bc | 10 | 112.884 → 108.866 | 51.379 → 4.184 | 216.954 → 116.449 | 258.075 → 116.928 | 33314 → 33242 |
| closures@bc | 10 | 28.502 → 28.963 | 0.875 → 0.835 | 29.629 → 30.474 | 29.706 → 30.990 | 3662 → 3514 |
| app-bundle@bc | 10 | 1.924 → 1.832 | 0.318 → 0.088 | 2.509 → 1.940 | 2.563 → 1.976 | 3870 → 3626 |
| richards@bc | 10 | 426.139 → 439.656 | 14.641 → 9.779 | 453.768 → 457.037 | 464.400 → 460.726 | 3594 → 3334 |
| deltablue@bc | 10 | 795.492 → 823.435 | 12.320 → 30.938 | 817.109 → 888.310 | 819.659 → 904.300 | 3794 → 3586 |

## Consecuencias

Una mutación puede enfriar varios sitios. El tamaño por entrada limita el número de IC que caben en el presupuesto. Los vectores de registros y marcos reservan capacidad inicial incluso en programas cortos. Se mantiene T0 como referencia y no cambia el formato de imagen, la ABI ni la política de JIT.
