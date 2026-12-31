"""Valida los segmentos LOAD de llvm-readelf -lW."""
import sys
from pathlib import Path

rows = [line.split() for line in Path(sys.argv[1]).read_text().splitlines()]
loads = [r for r in rows if r and r[0] == "LOAD"]
if not loads:
    sys.exit("Faltan segmentos de carga")
for row in loads:
    align = int(row[-1], 0)
    if align < 16384 or align & (align - 1) or (int(row[1], 0) - int(row[2], 0)) % align:
        sys.exit("Segmento incompatible con páginas de 16 KiB")
