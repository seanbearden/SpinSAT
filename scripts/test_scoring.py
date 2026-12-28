"""Run from scripts/: python3 -m unittest test_scoring"""

import stat
import tempfile
import unittest
from pathlib import Path

from benchmark_suite import par2
from perf_compare import run_solver


class Par2(unittest.TestCase):
    def test_every_unsolved_instance_costs_twice_the_limit(self):
        records = [
            {"status": "SATISFIABLE", "time_s": 3.0, "verified": "VERIFIED"},
            {"status": "UNSATISFIABLE", "time_s": 4.0},
            {"status": "TIMEOUT", "time_s": 60.0},
            {"status": "UNKNOWN", "time_s": 1.0},
            {"status": "SATISFIABLE", "time_s": 2.0, "verified": "WRONG"},
        ]
        self.assertEqual(par2(records, 60), 3 + 4 + 3 * 120)


class PerfCompare(unittest.TestCase):
    def run_fake(self, stdout, stderr):
        with tempfile.TemporaryDirectory() as d:
            solver = Path(d) / "solver"
            solver.write_text(f"#!/bin/sh\necho '{stdout}'\necho '{stderr}' >&2\n")
            solver.chmod(solver.stat().st_mode | stat.S_IXUSR)
            return run_solver(str(solver), "x.cnf", timeout=5)[1:]

    def test_reads_the_step_count(self):
        self.assertEqual(self.run_fake("s SATISFIABLE", "c steps: 1234"), ("SAT", "1234"))

    def test_unsatisfiable_is_not_sat(self):
        self.assertEqual(self.run_fake("s UNSATISFIABLE", "c steps: 7"), ("UNSAT", "7"))


if __name__ == "__main__":
    unittest.main()
