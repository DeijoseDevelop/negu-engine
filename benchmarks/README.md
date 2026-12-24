# Laboratorio comparativo — Fase 0

Implementa el protocolo de las secciones 21–22 de la especificación v4.0.
Las decisiones arquitectónicas completas están en
`docs/adr/0002-laboratorio-comparativo.md` (harness) y
`docs/adr/0003-dimension-bytecode-del-laboratorio.md` (doble dimensión).

## Doble dimensión: fuente y precompilado

Cada carga se mide dos veces por motor: **fuente contra fuente** (series
sin sufijo) y **precompilado contra precompilado** (series `@hbc`/`@bc`).
La compilación a bytecode se mide aparte y ocurre en tiempo de build, como
en producción. Los pipelines por motor:

| Motor | Compilador | Ejecución del bytecode |
|---|---|---|
| hermes | `hermesc -emit-binary -O` | `hermes x.hbc` (directo) |
| quickjs-ng | `qjsc -b -s` | `qjs-bcrun` — cargador mínimo sobre `libqjs.a` (el CLI `qjs` no ejecuta `.bc` crudo; ver ADR-0003) |
| mquickjs | `mqjs -o x.bc` | `mqjs -b x.bc` |

Las cargas están escritas en el subconjunto ES5-compatible común para que
todos los motores reciban exactamente la misma entrada (ADR-0003, opción 4).
`app-bundle` (60 KiB, 80 módulos estilo framework) es la carga representativa
de arranque de aplicación real — donde la dimensión bytecode importa.

## Reproducir la línea base

Requisitos: Rust estable, cmake, ninja, gcc, git (todo disponible en CI de
Linux; en máquina local verificar `ninja` en PATH).

```sh
cargo build --release -p negu-lab

# 1. Clonar y compilar los motores fijados (primera vez: lento por Hermes)
./target/release/negu-lab setup

# 2. Medir (arranque en frío + cargas; escribe en results/<fecha>_<host>/)
./target/release/negu-lab measure
```

Subconjunto de motores: `negu-lab measure quickjs-ng negu`.

Las compilaciones corren con `nice -n 19` y la mitad de núcleos (forzar con
`NEGU_LAB_JOBS=N`), pensadas para estaciones de trabajo en uso.

## Importar Hermes precompilado

Hermes (`build = "prebuilt"`) no se compila aquí: su build de C++ excede lo
razonable en una estación ligera. Para importarlo desde un build existente:

```sh
mkdir -p benchmarks/vendor/hermes/build/bin
cp <build-externo>/bin/hermes <build-externo>/bin/hermesc \
   benchmarks/vendor/hermes/build/bin/
# Registrar commit, origen y flags del CMakeCache original:
#   benchmarks/vendor/hermes/PROVENANCE.txt (ver ADR-0002)
```

El `PROVENANCE.txt` exige la línea `commit: <sha>` y debe incluir compilador
y flags del build original; su contenido se embebe en `environment.json` de
cada corrida. Sin provenance no hay medición — es la guardia del protocolo.

## Estructura

- `engines.toml` — referencias fijadas (commit/tag exacto). Cambiar una
  versión exige regenerar la línea base completa y citar el cambio.
- `workloads/` — cargas ECMAScript con checksum impreso; la salida debe ser
  idéntica entre motores y modos o la comparación no es válida (el reporte
  la verifica automáticamente en «Validación cruzada de salidas»).
- `lab/` — crate dev-only `negu-lab` (única dependencia: `libc`).
- `vendor/`, `results/` — artefactos y datos crudos; ignorados por git.

## Lectura de resultados

Cada corrida genera `environment.json` (host, toolchain, commits y tamaños),
`raw.json` (cada ejecución individual), `summary.json` (mediana, dispersión,
p95/p99, primera corrida fría, tiempos de compilación y tamaños de artefacto
de bytecode) y `report.md`. Nunca publicar medias sin dispersión ni mezclar
arquitecturas —ni modos fuente/precompilado— en una cifra agregada.
