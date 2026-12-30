# ADR-0122: Retirar generaciones individuales y despachar hojas desde JavaScript

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 7 experimental, AO
- **Especificación v4.0:** §§10, 11, 19, 21 y 23

## Contexto

En AB2 dos fallos de guarda de `mixHash` retiraban también `sumRange`.
El piloto medía entradas desde el host. Para medir llamadas internas deben
conservarse las raíces, el PC pendiente, las excepciones y el saldo exacto.

## Opciones consideradas

### A. Retirada total y promoción desde el host

Simplifica la contabilidad y el ciclo de vida. Una hoja inestable invalida
todas las demás y las llamadas internas quedan fuera del experimento.

### B. Identificadores generacionales y adaptador de hojas

Reutiliza la identidad opaca y el contrato de desoptimización. Introduce una
búsqueda lineal al publicar y mantiene el coste de las posiciones vacías.
La entrada al código publicado conserva acceso directo por índice.

### C. Enlazar llamadas nativas entre sí

Evitaría volver al intérprete en cada llamada. Exige mapas y retirada diferida
para direcciones de retorno en páginas ejecutables. Se aplaza hasta contar
con pruebas específicas de recursión y puntos seguros.

## Decisión

Probar B en `jit-hooks`. La VM ofrece al adaptador de confianza el marco
recién creado por las rutas rápidas de `CALL` y `CALL_METHOD` del mismo
módulo. Se omiten Nano, observación paso a paso y llamadas con super pendiente.
El adaptador vincula cada publicación a la imagen verificada. La VM conserva
la validación de registros y PC de `dispatch_leaf`. Un desbordamiento sale
antes de cobrar la operación y el intérprete completa la promoción a f64.

El préstamo exclusivo de `execute` impide liberar páginas con un marco
nativo activo. La retirada ocurre al regresar, mientras el llamador JS puede
seguir activo. La última retirada libera la tabla. Mientras queden entradas
se descuenta el mapeo y la capacidad de los mapas de la función retirada,
y se conserva el cargo del hueco para reutilizarlo. Los identificadores
antiguos o de otra instancia se rechazan antes de entrar. La gestión de W^X
permanece en el backend aislado.

## Evidencia

[AO](../../benchmarks/al-ao.md#ao-performance) separa cuota dinámica de
tiempo caliente. Las pruebas incluyen 32 ciclos de reutilización, rechazo de
identificadores caducados y un llamador con `finally`. El experimento con
desbordamiento conserva una hoja publicada tras dos salidas.

## Consecuencias

No cambia la disponibilidad de Performance. Los perfiles distribuidos
conservan `has_jit = false`. Quedan fuera las llamadas nativas anidadas,
las capturas, las propiedades y los arrays dentro de la hoja. La emisión
de f64 nativo y los estudios de rentabilidad por plataforma siguen abiertos.
