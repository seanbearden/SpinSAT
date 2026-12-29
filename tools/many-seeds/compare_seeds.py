#!/usr/bin/env python3
"""Time `--seeds` against one run per seed, on one core, and check that both say the same.

    python3 tools/many-seeds/compare_seeds.py target/release/spinsat [--kernel avx2] [--repeats 5]

Each round runs every seed alone (the program started once per seed) and then
all of them with `--seeds`, on the same core. The ratio is wall time by wall
time, start-up, reading and preprocessing included. One CSV row per round goes
to stdout. Exits with 1 if any seed's steps, integration time, peak long-term
memory or last time step differ.
"""
import argparse
import csv
import io
import os
import random
import re
import statistics
import subprocess
import sys
import tempfile
import time

# name, literals per clause, variables, clauses per variable, seeds, steps per seed
CASES = [
    ("3sat-100", 3, 100, 4.3, 64, 30000),
    ("3sat-250", 3, 250, 4.3, 32, 20000),
    ("3sat-500", 3, 500, 4.3, 24, 15000),
    ("3sat-1000", 3, 1000, 4.3, 24, 8000),
    ("3sat-2000", 3, 2000, 4.3, 24, 4000),
    ("3sat-8000", 3, 8000, 4.3, 16, 1000),
    ("3sat-50000", 3, 50000, 4.3, 16, 100),
    ("5sat-200", 5, 200, 20.0, 24, 4000),
    ("7sat-90", 7, 90, 85.0, 24, 1000),
]


def planted(rng, k, n, m):
    """Clauses true under a hidden assignment. For 3-SAT the number of true
    literals is drawn so that no literal leans to its hidden value (Barthel et
    al. 2002 with p0 = 0.08), else the formula is far easier than a random one."""
    hidden = [rng.random() < 0.5 for _ in range(n)]
    clauses = []
    while len(clauses) < m:
        variables = rng.sample(range(n), k)
        if k == 3:
            true = rng.choices((3, 2, 1), (0.08, 0.34, 0.58))[0]
            agree = [i < true for i in range(3)]
        else:
            agree = [rng.random() < 0.5 for _ in range(k)]
        if any(agree):
            clauses.append([v + 1 if hidden[v] == a else -v - 1 for v, a in zip(variables, agree)])
    return clauses


def run(cmd, env):
    done = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if done.returncode:
        sys.exit(f"{cmd}: {done.stderr}")
    return done


def alone(solver, path, seed, steps, env):
    done = run([solver, path, "-s", str(seed), "--max-steps", str(steps)], env)
    said = dict(re.findall(r"^c (steps|integration_time|peak_xl_max|final_dt): (\S+)", done.stderr, re.M))
    status = re.search(r"^s (\w+)", done.stdout, re.M).group(1)
    return status, said["steps"], said["integration_time"], said["peak_xl_max"], said["final_dt"]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("solver")
    p.add_argument("--kernel", help="SPINSAT_KERNEL for both (default: the best)")
    p.add_argument("--repeats", type=int, default=5)
    p.add_argument("--only", default="", help="cases whose name contains this")
    a = p.parse_args()
    if hasattr(os, "sched_setaffinity"):
        os.sched_setaffinity(0, {max(os.sched_getaffinity(0))})
    env = dict(os.environ, **({"SPINSAT_KERNEL": a.kernel} if a.kernel else {}))
    out = csv.writer(sys.stdout)
    out.writerow(["case", "kernel", "round", "seeds", "steps", "solved", "alone_s", "together_s", "ratio"])
    differ = 0
    with tempfile.TemporaryDirectory() as tmp:
        for name, k, n, ratio, seeds, steps in CASES:
            if a.only not in name:
                continue
            path = f"{tmp}/{name}.cnf"
            clauses = planted(random.Random(name), k, n, round(ratio * n))
            with open(path, "w") as f:
                f.write(f"p cnf {n} {len(clauses)}\n")
                f.writelines(" ".join(map(str, c)) + " 0\n" for c in clauses)
            ratios = []
            for i in range(a.repeats):
                t = time.perf_counter()
                single = {s: alone(a.solver, path, s, steps, env) for s in range(1, seeds + 1)}
                t_alone = time.perf_counter() - t
                t = time.perf_counter()
                done = run([a.solver, path, "--seeds", f"1-{seeds}", "--max-steps", str(steps)], env)
                t_together = time.perf_counter() - t
                rows = {
                    int(r["seed"]): (r["status"], r["steps"], r["integration_time"], r["peak_xl_max"], r["final_dt"])
                    for r in csv.DictReader(io.StringIO(done.stdout))
                }
                differ += sum(single[s] != rows.get(s) for s in single)
                ratios.append(t_alone / t_together)
                out.writerow([
                    name, a.kernel or "best", i + 1, seeds, sum(int(r[1]) for r in single.values()),
                    sum(r[0] == "SATISFIABLE" for r in single.values()),
                    f"{t_alone:.3f}", f"{t_together:.3f}", f"{ratios[-1]:.3f}",
                ])
                sys.stdout.flush()
            print(f"{name:12} median {statistics.median(ratios):.2f}, {min(ratios):.2f} to {max(ratios):.2f}", file=sys.stderr)
    print(f"{differ} seeds differ", file=sys.stderr)
    sys.exit(differ > 0)


if __name__ == "__main__":
    main()
