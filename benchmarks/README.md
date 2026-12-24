# Laboratorio comparativo — Fase 0

Implementa el protocolo de las secciones 21–22 de la especificación v4.0.
La decisión arquitectónica completa está en `docs/adr/0002-laboratorio-comparativo.md`.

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
  idéntica entre motores o la comparación no es válida.
- `lab/` — crate dev-only `negu-lab` (única dependencia: `libc`).
- `vendor/`, `results/` — artefactos y datos crudos; ignorados por git.

## Lectura de resultados

Cada corrida genera `environment.json` (host, toolchain, commits y tamaños),
`raw.json` (cada ejecución individual), `summary.json` (mediana, dispersión,
p95/p99, primera corrida fría) y `report.md`. Nunca publicar medias sin
dispersión ni mezclar arquitecturas en una cifra agregada.
