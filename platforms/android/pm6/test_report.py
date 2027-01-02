import tempfile
import unittest
from pathlib import Path

from report import report, summary


class ReportTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        for variant in ("runtime", "compiler"):
            for series in ("timings1", "timings2", "timings3", "memory"):
                prefix = self.folder / f"{variant}-{series}"
                if series == "memory":
                    rows = [f"contexts,{i//3},{(1,2,10)[(i//3+i%3)%3]},1,1,1,2,2,2"
                            for i in range(18)] + [f"batch,{i},0,0,0,1,1,1" for i in range(11)]
                else:
                    rows = ["before,1,1,1", "first,1,1,1,1"] + [
                        f"time,{i}" + ",1" * 12 for i in range(100)]
                prefix.with_suffix(".log").write_text("".join(f"PM6,{row}\n" for row in rows) + "OK (1 test)\n")
                prefix.with_suffix(".csv").write_text("\n".join(rows))

    def test_complete(self):
        report(self.folder)
        self.assertEqual(summary(range(1, 101)), (50.5, 50, 95, 99))

    def test_invalid(self):
        for name, old, new in [
            ("runtime-memory", "batch,10,0", "batch,10,1"),
            ("compiler-memory", "contexts,0,1,", "contexts,0,2,"),
            ("compiler-timings2", "time,99,", "time,98,"),
            ("runtime-timings1", "time,0" + ",1"*9, "time,0" + ",1"*8 + ",0"),
        ]:
            with self.subTest(name=name):
                file = self.folder / f"{name}.csv"
                data = file.read_text()
                log = file.with_suffix(".log")
                original = log.read_text()
                log.write_text(original.replace(old, new, 1))
                file.write_text(data.replace(old, new, 1))
                with self.assertRaises(ValueError):
                    report(self.folder)
                file.write_text(data)
                log.write_text(original)


if __name__ == "__main__":
    unittest.main()
