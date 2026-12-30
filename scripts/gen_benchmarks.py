#!/usr/bin/env python3
"""Generate 20 benchmark instances for SAT Competition 2026 submission.

Generates planted CDC-style 3-SAT instances at various sizes and difficulties.
These are hard for local-search solvers but solvable by DMM.
"""
import os
import random
import sys

from planted_threshold import barthel, kappa


def satisfies(solution, clauses):
    """True if the assignment (list of bool, index = variable - 1) satisfies every clause."""
    return all(any(solution[abs(l) - 1] == (l > 0) for l in c) for c in clauses)


def gen_planted_3sat(n_vars, ratio, p0, seed):
    """Generate a planted-solution CDC-style 3-SAT instance.

    p0: probability that the hidden solution makes all 3 literals true (controls difficulty).
    Lower p0 = harder (larger backbone). Paper uses p0=0.08 for hard instances.
    """
    rng = random.Random(seed)
    n_clauses = int(n_vars * ratio)

    # The hidden solution. Clauses are drawn for the all-true assignment and
    # then gauge-transformed: variable i is negated everywhere when
    # solution[i] is False. The gauge is one sign per VARIABLE. (It used to be
    # drawn per literal position in each clause, which gave random signs and
    # no planted solution, patched by flipping a literal in violated clauses.)
    solution = [rng.random() < 0.5 for _ in range(n_vars)]

    clauses = []
    for _ in range(n_clauses):
        vars_chosen = rng.sample(range(n_vars), 3)

        # Number of literals the solution makes true (Barthel et al. 2002):
        # 3 with probability p0, 2 with (1 - 4 p0)/2, 1 with (1 + 2 p0)/2.
        r = rng.random()
        if r < p0:
            signs = [1, 1, 1]
        elif r < p0 + (1 - 4 * p0) / 2:
            signs = [1, 1, 1]
            signs[rng.randrange(3)] = -1
        else:
            signs = [-1, -1, -1]
            signs[rng.randrange(3)] = 1

        lits = []
        for j in range(3):
            v = vars_chosen[j]
            gauge = 1 if solution[v] else -1
            lits.append(signs[j] * gauge * (v + 1))
        clauses.append(lits)

    assert satisfies(solution, clauses), "planted solution must satisfy every clause"
    return n_vars, n_clauses, clauses

def write_cnf(filepath, n_vars, n_clauses, clauses, comment=""):
    with open(filepath, 'w') as f:
        f.write(f"c SpinSAT benchmark instance\n")
        f.write(f"c {comment}\n")
        f.write(f"p cnf {n_vars} {n_clauses}\n")
        for clause in clauses:
            f.write(" ".join(str(l) for l in clause) + " 0\n")

def main():
    outdir = sys.argv[1] if len(sys.argv) > 1 else "benchmarks/submission"
    os.makedirs(outdir, exist_ok=True)

    # 20 instances across difficulty levels
    configs = [
        # (n_vars, ratio, p0, count, description)
        (500,  4.3, 0.08, 4, "500v hard CDC"),
        (750,  4.3, 0.08, 4, "750v hard CDC"),
        (1000, 4.3, 0.08, 4, "1000v hard CDC"),
        (1500, 4.3, 0.08, 4, "1500v hard CDC"),
        (2000, 4.3, 0.08, 4, "2000v hard CDC"),
    ]

    idx = 1
    for n_vars, ratio, p0, count, desc in configs:
        for i in range(count):
            seed = 2026_000 + idx * 137
            n_vars_actual, n_clauses, clauses = gen_planted_3sat(n_vars, ratio, p0, seed)
            fname = f"spinsat-{idx:02d}-n{n_vars}-r{ratio}-p{p0}.cnf"
            fpath = os.path.join(outdir, fname)
            comment = f"{desc}, seed={seed}, p0={p0}, ratio={ratio}"
            write_cnf(fpath, n_vars_actual, n_clauses, clauses, comment)
            print(f"Generated {fname} ({n_vars}v, {n_clauses}c, kappa {kappa(barthel(p0), ratio):.2f})")
            idx += 1

if __name__ == "__main__":
    main()
