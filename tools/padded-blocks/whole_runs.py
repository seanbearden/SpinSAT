"""Whole solver runs, old against new binary: same output, steps and final numbers, and CPU time.

python3 whole_runs.py <old> <new> <file.cnf>...
"""
import re
import resource
import statistics
import subprocess
import sys
from pathlib import Path

RUNS = 3
METHODS = ("euler", "trapezoid", "rk4", "bs3", "strang")


def run(binary: str, cnf: str, args: list[str]) -> tuple[float, tuple]:
    """CPU seconds of one run, and what it printed that must not change."""
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime
    out = subprocess.run([binary, cnf, "-s", "1", "-t", "600", *args], capture_output=True, text=True)
    cpu = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime - before
    kept = re.findall(r"c (?:steps|peak_xl_max|final_dt|integration_time): .*", out.stderr)
    assert any(line.startswith("c steps") for line in kept), out.stderr[-500:]
    return cpu, (out.returncode, out.stdout, tuple(kept))


def main() -> None:
    old, new, *files = sys.argv[1:]
    same = total = 0
    settings = [["-m", m, "--no-restart", "--max-steps", "8000"] for m in METHODS]
    settings.append(["--preset", "wide", "--max-steps", "8000"])
    for args in settings:
        for cnf in files:
            ratios = []
            for turn in range(RUNS):
                order = [old, new] if turn % 2 else [new, old]
                got = {b: run(b, cnf, args) for b in order}
                ratios.append(got[old][0] / got[new][0])
                same += got[old][1] == got[new][1]
                total += 1
            steps = next(x for x in got[new][1][2] if x.startswith("c steps"))
            print(
                f"{' '.join(args[:2]):15} {Path(cnf).stem:24} old/new {statistics.median(ratios):.2f}"
                f" [{min(ratios):.2f}-{max(ratios):.2f}] {got[new][0]:.2f} s  {steps}",
                flush=True,
            )
    print(f"same output, steps and final numbers: {same} of {total}")


main()
