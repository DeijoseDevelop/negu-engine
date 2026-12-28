"""Casos deterministas para el cálculo de amortización P4."""
import unittest
from promotion_report import compare


def group(step, compile_ns=0, warm=0, deopts=0):
    times = [10 * min(i, warm) + step * max(0, i-warm)
             + (compile_ns if i > warm else 0) for i in range(1, 101)]
    return [({"steady_ns": step, "publish_ns": compile_ns, "max_ns": step+compile_ns,
              "first_native": warm+1, "entries": 100-warm, "deopts": deopts,
              "retired": 0}, times, "") for _ in range(12)]


class Payback(unittest.TestCase):
    def test_rounding_and_warmup(self):
        data = compare(group(10), group(7, 31, 8))
        self.assertEqual((data["additional_calls"], data["predicted"], data["observed"]),
                         (11, 19, 19))
        self.assertTrue(data["passes"])
        self.assertEqual(data["max_extra_ns"], 28)

    def test_tie_is_not_a_win(self):
        data = compare(group(10), group(7, 30))
        self.assertEqual((data["predicted"], data["observed"]), (10, 11))

    def test_no_stable_saving_or_no_recovery(self):
        for candidate in [group(10), group(11), group(8, 400), group(6, 1, 0, 2)]:
            data = compare(group(10), candidate)
            self.assertIsNone(data["observed"])
            self.assertFalse(data["passes"])
