"""Never-solving runs with bounded memory? Three checks on the conjecture.

1. UNSAT formulas of unsolved_orbits.py: k* = fewest violated clauses over all assignments.
   Core.lean proves memory gains at least alpha (k* - M delta) per unit time on any run.
2. Gated cores (satisfiable): the four 2-literal clauses on (x1, x2) each widened by a gate z,
   (z | +-x1 | +-x2), which only z = true satisfies, plus J clauses (-z | a_j | b_j) and random
   filler clauses satisfied by a planted assignment with z = true. Started with z near -1.
3. 2-hidden planted 3-SAT at ratio 4.3, n = 100..300, code cap 1e4*M, 1e7 steps: for runs that
   never solve, the growth exponent of total memory over the second half (d log S / d log t).
Dynamics: unsolved_orbits.sim (paper equations, zeta 0.1, linear x_s, rigidity q C^2,
SpinSAT's adaptive Euler step, no restarts, fixed alpha).
"""
import itertools
import json
import sys
from multiprocessing import Pool

import numpy as np

import unsolved_orbits as uo

DE = uo.DE


def kstar(idx, q, n):
    best = len(idx)
    for bits in itertools.product((-1, 1), repeat=n):
        a = np.array(bits)
        best = min(best, int(np.sum(~np.any(q == a[idx], axis=1))))
    return best


def unsat_formula(n, m, seed):
    rng = np.random.default_rng(seed)
    while True:
        idx, q = uo.rand3(rng, n, m)
        if uo.nsol(idx, q, n) == 0:
            return idx, q


def gated(rng, J, nfill):
    # variables: 0 = z, 1 = x1, 2 = x2, then a_j, b_j pairs, then filler vars
    nf = 10
    n = 3 + 2 * J + nf
    a = rng.integers(0, 2, n) * 2 - 1
    a[0] = 1
    cl = []
    for s1 in (1, -1):
        for s2 in (1, -1):
            cl.append(([0, 1, 2], [1, s1, s2]))
    for j in range(J):
        cl.append(([0, 3 + 2 * j, 4 + 2 * j], [-1, a[3 + 2 * j], a[4 + 2 * j]]))
    while len(cl) < 4 + J + nfill:
        vs = rng.choice(n, 3, replace=False)
        qq = rng.integers(0, 2, 3) * 2 - 1
        if np.any(qq == a[vs]):
            cl.append((list(vs), list(qq)))
    idx = np.array([c[0] for c in cl])
    q = np.array([c[1] for c in cl], float)
    return idx, q, n


def growth(log):
    T, S = log[:, 0], log[:, 1]
    h = len(T) // 2
    ok = (T[h:] > 0) & (S[h:] > 0)
    if ok.sum() < 3:
        return None
    return float(np.polyfit(np.log(T[h:][ok]), np.log(S[h:][ok]), 1)[0])


def job(args):
    kind = args[0]
    if kind == "kstar":
        _, n, m, seed = args
        idx, q = unsat_formula(n, m, seed)
        return dict(kind=kind, n=n, m=m, seed=seed, kstar=kstar(idx, q, n))
    if kind == "gated":
        _, J, nfill, seed, steps = args
        rng = np.random.default_rng(seed)
        idx, q, n = gated(rng, J, nfill)
        m = len(idx)
        v = rng.uniform(-1, 1, n)
        v[0] = -0.99
        X = 1e4 * m
    else:
        _, n, seed, steps = args
        rng = np.random.default_rng(seed)
        m = int(round(4.3 * n))
        a = rng.integers(0, 2, n) * 2 - 1
        idx = np.zeros((m, 3), np.int64)
        q = np.zeros((m, 3))
        j = 0
        while j < m:
            vs = rng.choice(n, 3, replace=False)
            qq = rng.integers(0, 2, 3) * 2 - 1
            if 1 <= np.sum(qq == a[vs]) <= 2:
                idx[j], q[j] = vs, qq
                j += 1
        v = rng.uniform(-1, 1, n)
        X = 1e4 * m
    xs = np.min(0.5 * (1 - q * v[idx]), axis=1)
    xl = np.ones(m)
    k, t, out, s, log = uo.sim(idx.astype(np.int64), q, n, v, xs, xl, X, 2, steps, 1000, 1.0, 50)
    row = dict(kind=kind, args=[a for a in args[1:]], n=n, m=m, t=float(t),
               steps=int(k if k >= 0 else steps), solved=bool(k >= 0))
    if k < 0:
        row.update(sumxl_end=float(log[-1, 1]), sumxl_mid=float(log[len(log) // 2, 1]),
                   xl_max=float(log[-1, 2]), growth_exp=growth(log),
                   mean_viol=float(log[len(log) // 2:, 3].mean()))
    return row


def main(out_path="core_search.jsonl"):
    jobs = []
    for n, ms in ((4, (8, 12, 20)), (5, (12, 20, 30)), (6, (20, 30, 45)), (8, (40, 60, 80)),
                  (10, (50, 70, 100)), (12, (60, 90, 120))):
        for m in ms:
            for i in range(4):
                jobs.append(("kstar", n, m, 10_000 * n + 100 * m + i))
    for J in (2, 8, 20):
        for nfill in (0, 20, 60):
            for i in range(6):
                jobs.append(("gated", J, nfill, 1000 * J + 10 * nfill + i, 2_000_000))
    for n in (100, 200, 300):
        for i in range(8):
            jobs.append(("planted", n, 7000 + 100 * n + i, 10_000_000))
    with Pool(4) as pool, open(out_path, "w") as f:
        for r in pool.imap_unordered(job, jobs, chunksize=1):
            f.write(json.dumps(r) + "\n")
            f.flush()
            print(json.dumps(r), flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:2])
