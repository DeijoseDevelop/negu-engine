import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from negu import Engine, ExecutionTier, NeguError, Status, ValueKind  # noqa: E402


class TestNeguPythonSdk(unittest.TestCase):
    def test_eval_bigint_and_nbc_roundtrip(self) -> None:
        with Engine(instruction_budget=500_000, execution_tier=ExecutionTier.T1) as eng:
            self.assertEqual(eng.abi_version(), (1 << 24) | (3 << 16))
            self.assertTrue(eng.supports_abi_1_2())
            self.assertTrue(eng.has_compiler())
            cc = eng.compiled_capabilities()
            self.assertTrue(cc.has_t1)
            self.assertFalse(cc.has_jit)
            with eng.create_context() as ctx:
                v = ctx.eval("20 + 22;")
                self.assertEqual(v.kind, ValueKind.NUMBER)
                self.assertEqual(v.as_number(), 42.0)

                s = ctx.eval("'hola-' + 'py';")
                self.assertEqual(s.kind, ValueKind.STRING)
                self.assertEqual(ctx.to_string(s), "hola-py")

                bi = ctx.eval("123456789012345678901234567890n;")
                self.assertEqual(bi.kind, ValueKind.BIGINT)
                self.assertEqual(ctx.to_string(bi), "123456789012345678901234567890")

                nbc = eng.compile_nbc("let acc = 0; for (let i = 1; i <= 4; i++) acc += i; acc;")
                with eng.load_nbc(nbc) as mod:
                    self.assertTrue(len(mod.disassemble()) > 0)
                    self.assertEqual(ctx.run_module(mod).as_number(), 10.0)

    def test_promises_native_callback_and_errors(self) -> None:
        with Engine(instruction_budget=500_000) as eng:
            with eng.create_context() as ctx:
                ctx.eval("var out = 0; Promise.resolve(21).then(x => { out = x * 2; });")
                self.assertGreaterEqual(ctx.pending_jobs(), 1)
                self.assertGreaterEqual(ctx.poll_jobs(100), 1)
                self.assertEqual(ctx.global_get("out").as_number(), 42.0)

                ctx.register_native(
                    "pyMul",
                    2,
                    lambda c, _this, args: c.number(args[0].as_number() * args[1].as_number()),
                )
                self.assertEqual(ctx.eval("pyMul(6, 7);").as_number(), 42.0)

                with self.assertRaises(NeguError) as caught:
                    ctx.eval("throw new TypeError('py-boom');")
                self.assertEqual(caught.exception.status, Status.EXCEPTION)
                self.assertIn("py-boom", str(caught.exception))

    def test_budget_and_heap_limits(self) -> None:
        with Engine(instruction_budget=200) as eng:
            with eng.create_context() as ctx:
                with self.assertRaises(NeguError) as caught:
                    ctx.eval("while (true) {}")
                self.assertEqual(caught.exception.status, Status.BUDGET_EXCEEDED)

        with Engine(instruction_budget=500_000, heap_limit_bytes=128 * 1024) as eng:
            with eng.create_context() as ctx:
                with self.assertRaises(NeguError) as caught:
                    ctx.eval("var a = []; while (true) { a.push({ k: 'payload-grande' }); }")
                self.assertEqual(caught.exception.status, Status.OOM)

    def test_abi_1_2_installed_program_and_error_info(self) -> None:
        with Engine(instruction_budget=500_000) as eng:
            nbc = eng.compile_nbc("globalThis.n = (globalThis.n || 0) + 21; globalThis.n;", strip_debug=True)
            with eng.create_context() as ctx:
                ctxc = ctx.capabilities()
                self.assertTrue(ctxc.modern_stdlib)
                self.assertEqual(ctxc.installed_programs, 0)
                mod = eng.load_nbc(nbc)
                prog = ctx.install_module(mod)
                mod.close()
                self.assertEqual(ctx.invoke(prog).as_number(), 21.0)
                self.assertEqual(ctx.invoke(prog).as_number(), 42.0)
                ctx.uninstall(prog)
                with self.assertRaises(NeguError) as caught:
                    ctx.invoke(prog)
                self.assertEqual(caught.exception.status, Status.INVALID_PROGRAM)
                info = ctx.last_error_info()
                self.assertEqual(info.status, Status.INVALID_PROGRAM)
                self.assertTrue(info.resumable)
                ctx.clear_error()
                self.assertEqual(ctx.last_error_info().status, Status.OK)


if __name__ == "__main__":
    unittest.main()
