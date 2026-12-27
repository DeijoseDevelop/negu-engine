#!/usr/bin/env bash
# Comprobar el ejecutable release sin strip, en Linux con GNU nm.
set -euo pipefail
symbols=$(nm -C "${1:?uso: check-nano-symbols.sh ejecutable}")
if [[ -z "$symbols" ]]; then
    echo "Se requiere una tabla de símbolos sin eliminar." >&2
    exit 2
fi
if grep -E 'Tier1State>::(lookup_|record_)|::(call_native_layer2|call_native_async_intl|new_regexp_val|start_generator_or_async|proxy_get|bigint_binop)|negu_builtins::(regexp|unicode_norm)::' <<<"$symbols"; then
    echo "Nano conserva rutas de ejecución de T1 o de la biblioteca moderna." >&2
    exit 1
fi
