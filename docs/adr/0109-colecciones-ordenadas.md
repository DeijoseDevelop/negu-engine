# ADR-0109: Indexar Map y Set y conservar el orden al mutar

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Fase del roadmap:** 5+, biblioteca de capa 2
- **Especificación v4.0:** §§9, 14, 15, 20 y 21

## Contexto

[ADR-0022](0022-biblioteca-estandar-capa-2-y-ephemerons.md) dejó la búsqueda lineal como compromiso inicial. En `98ec1e7` también se clonaba la colección para consultar o eliminar una clave. En un Set de cuatro enteros, borrar el valor actual en cada paso de `for..of` dejaba dos elementos. Eliminar una posición física desplazaba las siguientes. Los callbacks de `forEach` observaban una copia.

## Opciones consideradas

1. Conservar los vectores y recorrerlos por referencia elimina las copias. Llenar la colección con claves distintas todavía exige un número cuadrático de comparaciones.
2. Dos árboles ordenados por inserción y por hash resuelven el borrado y acotan la búsqueda habitual a coste logarítmico. El prototipo necesita nodos e índices incluso para enteros consecutivos.
3. [QuickJS-ng v0.19.0](https://github.com/quickjs-ng/quickjs/blob/1be9d97be830a174ac53ff64fa3d819d264c62df/quickjs.c#L54232-L54415) combina cubetas y lista de inserción. Reserva un registro por entrada y difiere liberarlo cuando lo retiene un iterador. [Hermes](https://github.com/facebook/hermes/blob/2d3084618ed93f82db11d22562c094a76ca9f007/include/hermes/VM/OrderedHashMap.h#L31-L69) separa datos e índice con sondeo lineal. Reajusta los iteradores registrados al compactar. Ambas opciones requieren controlar la vida de los iteradores.
4. Un vector con índices auxiliares diferidos y números de inserción estables permite prescindir del índice en rangos contiguos y compactar sin registrar iteradores. Cuesta más espacio por entrada con claves heterogéneas.

## Decisión

Adoptar la última opción en [ordered.rs](../../crates/negu-gc/src/ordered.rs). En rangos consecutivos de enteros o de handles de objetos, la posición se obtiene por diferencia respecto al primer ordinal. La ruta distingue ambos tipos. Al perder la continuidad, construir cubetas con enlaces de 32 bits y hash almacenado. Las colisiones se comprueban con SameValueZero. Las cadenas y BigInt se comparan por contenido, los objetos por identidad y los ceros se normalizan. No se añade una dependencia.

Borrar retira las referencias y deja un hueco. Si falta espacio con al menos un cuarto de huecos, se compacta antes de insertar. El cursor representa la siguiente inserción y sobrevive a la compactación y a `clear`. Un iterador agotado queda desconectado. El GC recorre solo las entradas vivas y carga la capacidad reservada. La caché de propiedades T1 admite ambos receptores. La llamada directa comprueba la identidad del builtin resuelto y mantiene la comprobación de interrupciones.

Los constructores consumen el iterable paso a paso y respetan las redefiniciones de `set` y `add`. La misma operación de consumo sirve a `Map.groupBy` y `Object.groupBy`. Ante un error del visitante se cierra el iterador conservando la excepción original, incluso durante GC. El retorno de un generador síncrono suspendido entra en los bloques `finally` correspondientes.

## Evidencia

[Ensayo reproducible](../../benchmarks/colecciones.md), [regresiones T0 y T1](../../crates/negu-engine/tests/audit_au1.rs) y [pruebas con GC forzado](../../crates/negu-engine/tests/gc_rooting_zeal.rs).

## Consecuencias

Core y Full comparten la implementación. Nano, las colecciones débiles, la ABI C y el formato NBC conservan su alcance. En Linux x86-64 los pares ocupan 16 bytes por posición reservada, también en Set. El índice general añade 8 bytes por enlace y 4 por cabecera de cubeta. Solo tras compactar se reserva una tabla de números de inserción de 8 bytes por posición para recuperar los cursores del prefijo compactado. Borrar libera referencias inmediatamente y la última eliminación libera los búferes. El coste medio de consulta es constante respecto al número de entradas con hashes bien distribuidos. Muchas colisiones pueden exigir recorrer una cadena entera.
