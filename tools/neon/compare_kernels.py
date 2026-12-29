"""Times two kernels of one solver binary against each other, whole runs in turn.

python3 compare_kernels.py <spinsat binary> <kernel> <kernel> [turns]

Makes its own formulas, so it runs anywhere the solver does. Prints the median
of first/second CPU time over the turns, with the quartiles, and stops if the
two kernels disagree in the output, the steps or the final numbers.
"""

import os
import random
import re
import resource
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

# name, variables, clause widths to draw from, clauses, steps
FORMULAS = (
    ("3-SAT", 500, [3], 2150, 12000),
    ("3-SAT", 2000, [3], 8600, 3000),
    ("3-SAT", 8000, [3], 34400, 800),
    ("3-SAT", 50000, [3], 215000, 120),
    ("5-SAT", 400, [5], 7200, 2500),
    ("7-SAT", 150, [7], 10500, 1500),
    ("2 to 4 literals", 2000, [2, 2, 3, 3, 3, 4], 6000, 3000),
)
METHODS = (("euler", 1), ("trapezoid", 2), ("rk4", 4), ("bs3", 3), ("strang", 5))


def formula(variables: int, widths: list[int], clauses: int, rng: random.Random) -> str:
    """Random clauses without a planted solution."""
    lines = [f"p cnf {variables} {clauses}"]
    for _ in range(clauses):
        chosen = rng.sample(range(1, variables + 1), rng.choice(widths))
        lines.append(" ".join(str(v * rng.choice((1, -1))) for v in chosen) + " 0")
    return "\n".join(lines) + "\n"


def run(binary: str, kernel: str, cnf: str, args: list[str]) -> tuple[float, tuple[str, ...]]:
    """CPU seconds, and everything that must be the same with either kernel."""
    env = {**os.environ, "SPINSAT_KERNEL": kernel}
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime
    out = subprocess.run([binary, cnf, "-s", "1", "-t", "600", *args], capture_output=True, text=True, env=env)
    cpu = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime - before
    assert f"c Kernel: {kernel} " in out.stderr, out.stderr
    kept = re.findall(r"c (?:steps|peak_xl_max|final_dt|integration_time): .*", out.stderr)
    assert kept, out.stderr
    return cpu, (out.stdout, *kept)


def main() -> None:
    binary, first, second = sys.argv[1:4]
    turns = int(sys.argv[4]) if len(sys.argv) > 4 else 9
    rng = random.Random(1)
    print(f"{first} / {second}: median [quartiles], CPU time of {second} per step")
    with tempfile.TemporaryDirectory() as folder:
        for name, variables, widths, clauses, steps in FORMULAS:
            path = Path(folder) / "f.cnf"
            path.write_text(formula(variables, widths, clauses, rng))
            for method, cost in METHODS:
                limit = max(steps // cost, 1)
                args = ["-m", method, "--no-restart", "--no-preprocess", "--max-steps", str(limit)]
                ratios, times = [], []
                for turn in range(turns):
                    order = (first, second) if turn % 2 else (second, first)
                    got = {k: run(binary, k, str(path), args) for k in order}
                    assert got[first][1] == got[second][1], f"{name} {variables} {method}: results differ"
                    ratios.append(got[first][0] / got[second][0])
                    times.append(got[second][0])
                taken = int(re.search(r"c steps: (\d+)", "\n".join(got[second][1])).group(1))
                low, mid, high = statistics.quantiles(ratios, n=4)
                per_step = 1e6 * statistics.median(times) / taken
                print(f"{name:16} {variables:6} {method:10} {mid:.2f} [{low:.2f}-{high:.2f}] {per_step:9.1f} us", flush=True)


main()
