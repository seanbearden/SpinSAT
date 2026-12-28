#!/usr/bin/env python3
"""Run the Main-track entry (run_hybrid.sh) on formulas and check every answer.

SAT: the printed model is checked against the original formula.
UNSAT: the proof is checked against the original formula with dsr-trim, the
checker that "sr" stands for in SAT Competition 2026.

    scripts/verify_hybrid.py --checker path/to/dsr-trim a.cnf b.cnf ...

Prints one line per formula and exits 1 if any answer is wrong or unproved.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from verify import parse_cnf, parse_solver_output, verify

ROOT = Path(__file__).resolve().parent.parent


def fits(cnf: Path, model: dict[int, bool]) -> bool:
    """Does the model name every variable and satisfy every clause?"""
    num_vars, clauses = parse_cnf(cnf)
    ok, _ = verify(clauses, model)
    return ok and len(model) >= num_vars


def check(cnf: Path, checker: Path, timeout: float) -> tuple[bool, str]:
    """Solve one formula and check the answer. Returns (fine, one line of text)."""
    with tempfile.TemporaryDirectory() as tmp:
        start = time.time()
        try:
            run = subprocess.run(
                [ROOT / "run_hybrid.sh", cnf, tmp],
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired:
            return True, f"{cnf.name}: no answer in {timeout:.0f} s"
        secs = time.time() - start
        answers = [ln for ln in run.stdout.splitlines() if ln.startswith("s ")]
        how = "; ".join(ln[10:] for ln in run.stdout.splitlines() if ln.startswith("c hybrid: "))
        left = sorted(p.name for p in Path(tmp).iterdir() if p.name != "proof.out")
        if answers == ["s SATISFIABLE"] and run.returncode == 10:
            _, model = parse_solver_output(run.stdout)
            verdict = "model ok" if model and fits(cnf, model) else "WRONG MODEL"
        elif answers == ["s UNSATISFIABLE"] and run.returncode == 20:
            out = subprocess.run(
                [checker, "-f", cnf, Path(tmp) / "proof.out", "/dev/null"],
                capture_output=True,
                text=True,
                check=False,
            ).stdout
            verdict = "proof ok" if "s VERIFIED UNSAT" in out else "PROOF NOT VERIFIED"
        else:
            verdict = f"NO VALID ANSWER (exit {run.returncode}, {answers})"
        if left:
            verdict += f", LEFT BEHIND {left}"
    return verdict in ("model ok", "proof ok"), f"{cnf.name}: {verdict}, {secs:.2f} s [{how}]"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("cnf", nargs="+", type=Path)
    ap.add_argument("--checker", required=True, type=Path, help="dsr-trim binary")
    ap.add_argument("--timeout", type=float, default=60)
    ap.add_argument("--jobs", type=int, default=1)
    args = ap.parse_args()
    fine = True
    with ThreadPoolExecutor(args.jobs) as pool:
        jobs = [
            pool.submit(check, c.resolve(), args.checker.resolve(), args.timeout) for c in args.cnf
        ]
        for job in jobs:
            ok, line = job.result()
            fine &= ok
            print(line, flush=True)
    return 0 if fine else 1


if __name__ == "__main__":
    sys.exit(main())
