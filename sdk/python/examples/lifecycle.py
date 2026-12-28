"""Ejemplo alineado SDK Python 3: crear, capacidades, instalar, ejecutar, interrumpir y destruir."""

import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from negu import Engine, ExecutionTier, NeguError, Status  # noqa: E402


def main() -> None:
    with Engine(instruction_budget=50_000_000, execution_tier=ExecutionTier.T1) as eng:
        with eng.create_context() as ctx:
            if eng.supports_abi_1_2():
                cc = eng.compiled_capabilities()
                assert cc.abi_version == eng.abi_version()
                ctxc = ctx.capabilities()
                assert ctxc.instruction_budget == 50_000_000

            nbc = eng.compile_nbc(
                "globalThis.sum = (globalThis.sum || 0) + 21; globalThis.sum;",
                strip_debug=True,
            )
            mod = eng.load_nbc(nbc)
            prog = ctx.install_module(mod)
            mod.close()
            assert ctx.invoke(prog).as_number() == 21.0
            assert ctx.invoke(prog).as_number() == 42.0

            ih = ctx.interrupt_handle()
            def stop() -> None:
                time.sleep(0.02)
                ih.interrupt()

            t = threading.Thread(target=stop)
            t.start()
            interrupted = False
            try:
                ctx.eval("try { while (true) {} } catch (e) { 1; }")
            except NeguError as err:
                interrupted = err.status == Status.INTERRUPTED
            t.join()
            assert interrupted
            ih.clear()
            ih.close()
            assert ctx.eval("20 + 22;").as_number() == 42.0
            ctx.uninstall(prog)
    print("py_lifecycle: ok")


if __name__ == "__main__":
    main()
