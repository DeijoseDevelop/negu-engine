"""Normaliza ubicaciones de enlace. No compara el contenido de los destinos RIP."""
from hashlib import sha256
from pathlib import Path
import re
import subprocess
import sys


def normalize(binary, symbol):
    start_text, size_text, *_ = symbol.split()
    start, size = int(start_text, 16), int(size_text, 16)
    dump = subprocess.check_output([
        "objdump", "--no-show-raw-insn", "-dC", f"--start-address={start}",
        f"--stop-address={start + size}", binary,
    ], text=True)
    lines = []
    for line in dump.splitlines():
        match = re.match(r"\s*([0-9a-f]+):\s+(.*)", line)
        if not match:
            continue
        addr, instruction = match.groups()
        instruction = instruction.split(" #", 1)[0].strip()
        instruction = re.sub(r"-?0x[0-9a-f]+\(%rip\)", "(%rip)", instruction)
        instruction = re.sub(r"^((?:j\w+|call)\s+)[0-9a-f]+ <", r"\1<", instruction)
        lines.append(f"{int(addr, 16) - start:04x} {instruction}")
    if not lines:
        raise ValueError(symbol)
    return start, size, "\n".join(lines) + "\n"


if __name__ == "__main__":
    for path in sorted(Path(sys.argv[1]).glob("*/symbols")):
        for symbol in path.read_text().splitlines():
            name = "dispatch" if "dispatch_until" in symbol else "call"
            start, size, text = normalize(path.with_name("nano"), symbol)
            path.with_name(name + ".asm").write_text(text)
            print(path.parent.name, name, hex(start), start % 64, size,
                  sha256(text.encode()).hexdigest()[:16])
