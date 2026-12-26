# ADR-0036: Separar la configuración del producto de los niveles de ejecución

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** consolidación posterior a 6
- **Especificación v4.0:** §§11, 12, 15, 16 y 23

## Contexto

La fachada pública admitía retirar el compilador, pero creaba una tabla
T1 por defecto antes de instalar la configuración del host. El despacho y
las raíces de AOT estaban presentes incluso en la VM interpretada.

## Opciones consideradas

- Cuatro árboles de fuentes facilitarían recortes locales, con riesgo de
  divergencia semántica y duplicación del verificador.
- Una fachada con capacidades aditivas permite reutilizar la VM y combinar
  perfiles en pruebas. Exige verificar cada receta por separado.

## Decisión

Se adopta la segunda opción. Core mantiene el comportamiento por defecto.
La receta Nano usa un constructor explícito, T0 sin IC y biblioteca esencial.
La receta Full añade depuración. Performance se reserva para la investigación
de T2 y T3. El compilador, Intl y los ganchos AOT se seleccionan por separado.

El constructor recibe el nivel y presupuesto definitivos. La feature
`aot-hooks` agrupa despacho y trazado de raíces. El workspace AOT la activa
en su runtime. El lanzador del CLI conserva la invocación externa.

## Evidencia

La prueba de construcción cubre T0, T1 sin IC y T1 con presupuesto limitado.
La suite diferencial del workspace AOT cubre las ocho cargas y los casos de
fallback. Se conservan los ensayos locales previos y posteriores a separar
los ganchos en las corridas 234924Z y 235104Z del 25 de diciembre, bajo
`benchmarks/results/`. Los cambios locales impiden atribuir una ventaja
publicable. La receta de tamaños del ADR-0037 permite repetir la medición.

## Consecuencias

Permanece la forma histórica de usar Core sin compilador. La selección de
Nano es explícita y todavía comparte código de T1 y capa 2. Quedan abiertos
el recorte físico adicional y la política de heap fijo. No cambia la ABI C.
