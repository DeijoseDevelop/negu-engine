# ADR-0042: Preasignar las tablas de handles de Nano bajo petición

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§16 y 21

## Contexto

El presupuesto de bytes vivos no controla la capacidad de los vectores de
handles. El host de Nano necesita poder acotar las tablas por instancia
sin cambiar la ABI ni la configuración de Core.

## Opciones consideradas

- Mantener únicamente el crecimiento dinámico simplifica la configuración,
  pero puede exigir reasignaciones durante la ejecución.
- Reservar las tablas y limitar sus entradas permite reutilizar las listas
  libres actuales. Exige dimensionar objetos y cadenas por separado.
- Usar una arena única cubriría también datos indirectos. Requiere rediseñar
  la propiedad de buffers y el espacio de trabajo del GC.

## Decisión

La feature aditiva `fixed-handles` habilita `Nano::with_fixed_handles`.
El constructor reserva ambas tablas de forma falible y limita las entradas
aunque el asignador entregue capacidad adicional. BigInt queda sin plazas.
El límite de bytes vivos sigue siendo independiente. Una tabla llena falla
antes del cargo, sin introducir puntos de recolección adicionales. El host
puede recoger entre ejecuciones. Si falla la instalación de un módulo se
retiran sus raíces parciales. Durante la carga se trazan también las raíces
del contexto para conservar constantes anteriores.

## Evidencia

Ejecutar en el commit de este ADR desde la raíz con Rust 1.97.1 en Linux
x86_64, AMD Ryzen 7 7730U.

```sh
cargo build -p negu-engine --profile release-size --no-default-features --features fixed-handles
rustc --edition 2024 -C panic=abort -C opt-level=z benchmarks/experiments/nano-handles.rs --extern negu_engine=target/release-size/libnegu_engine.rlib -L dependency=target/release-size/deps -o /tmp/negu-handles
mkdir -p benchmarks/results/handles
/tmp/negu-handles > benchmarks/results/handles/raw
uniq -c benchmarks/results/handles/raw
```

Las 30 parejas recién inicializadas dieron valores idénticos (mediana,
p95 y p99 coinciden, dispersión cero). Las columnas indican objetos vivos
(166), cadenas vivas (141), bytes vivos contabilizados (26 082), bytes de
tablas dinámicas (28 672) y bytes con límites de 192 objetos y 256 cadenas
(23 552). La capacidad se calcula por tamaño de entrada. No mide RSS,
sobrecoste del asignador ni tiempo. Otros límites cambian la reserva.

## Consecuencias

El host debe prever margen para la biblioteca, constantes y temporales.
Las tablas pueden agotarse aunque queden bytes disponibles. Los vectores
de datos, átomos, shapes, módulos y estructuras auxiliares del GC siguen
siendo dinámicos. Queda pendiente la arena integral. Los constructores
habituales conservan su política y la ABI C permanece intacta.
