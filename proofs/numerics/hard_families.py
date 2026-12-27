"""Cycles, stalls or wandering at SpinSAT's real memory cap on the harder planted families.

Families (no competition files are needed):
  barthel: Barthel et al. planting, clause ratio 4.3, p0 = 0.08 (three true literals with
           probability p0, two with (1-4 p0)/2, else one), as in sat-competition/hybrid/gen.py.
  qhid:    q-hidden style planting, clause ratio 5.5: a random clause with t >= 1 true literals
           is kept with probability q^(t-1). q = 0.34, the median q implied by the clause mix of
           the 2017/2018 competition qhid files (strongly deceptive); q = (sqrt5-1)/2 would zero
           the local field and is easy for these dynamics (n = 1000 solved in 3,875 steps).
Dynamics: large_caps.sim (paper equations, zeta 0.1, linear x_s, rigidity q*C^2, SpinSAT's
adaptive Euler step), cap x_l <= 1e4*M, no restarts, no alpha_m heuristic.
An unsolved run is classified from its last stretch (classify in large_caps.py). It also
reports how many clauses kept x_s strictly inside (0,1) and x_l strictly inside (1, X) for the
whole stretch: by the Lean lemma `no_periodic_unclamped`, any such clause rules out a periodic
orbit with a period that fits inside the stretch.

Usage:  python hard_families.py out.jsonl   (needs numpy and numba)
"""
import importlib.util
import json
import os
import sys
from multiprocessing import Pool

import numpy as np

_here = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("lc", os.path.join(_here, "large_caps.py"))
lc = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lc)

Q = 0.34


def barthel(rng, n, m, p0=0.08):
    a = rng.integers(0, 2, n) * 2 - 1
    idx = np.zeros((m, 3), np.int64)
    q = np.zeros((m, 3))
    p3, p2 = p0, (1 - 4 * p0) / 2
    for j in range(m):
        vs = rng.choice(n, 3, replace=False)
        u = rng.random()
        t = 3 if u < p3 else 2 if u < p3 + p2 else 1
        true = np.zeros(3, bool)
        true[rng.choice(3, t, replace=False)] = True
        idx[j] = vs
        q[j] = np.where(true, a[vs], -a[vs])
    return idx, q


def qhidden(rng, n, m):
    a = rng.integers(0, 2, n) * 2 - 1
    idx = np.zeros((m, 3), np.int64)
    q = np.zeros((m, 3))
    j = 0
    while j < m:
        vs = rng.choice(n, 3, replace=False)
        qq = rng.integers(0, 2, 3) * 2 - 1
        t = int(np.sum(qq == a[vs]))
        if t >= 1 and rng.random() < Q ** (t - 1):
            idx[j], q[j] = vs, qq
            j += 1
    return idx, q


def job(args):
    fam, n, seed, max_steps, h, nrec = args
    rng = np.random.default_rng(seed)
    ratio = 4.3 if fam == "barthel" else 5.5
    m = int(round(ratio * n))
    idx, q = (barthel if fam == "barthel" else qhidden)(rng, n, m)
    v = rng.uniform(-1, 1, n)
    xs = np.min(0.5 * (1 - q * v[idx]), axis=1)
    xl = np.ones(m)
    X = 1e4 * m
    k, t, U, out, s = lc.sim(idx, q, n, v, xs, xl, X, 2, max_steps, h, nrec)
    row = dict(family=fam, n=n, m=m, seed=seed, steps=int(k if k >= 0 else max_steps), t=float(t))
    if k >= 0:
        row["status"] = "solved"
        return row
    tr = np.roll(out, -(s % nrec), axis=0) if s >= nrec else out[:s]
    S, L = tr[:, n:n + m], tr[:, n + m:]
    free = np.all((S > 0) & (S < 1), axis=0) & np.all((L > 1) & (L < X), axis=0)
    row.update(U=int(U), xl_max=float(xl.max()), xl_mean=float(xl.mean()), free_clauses=int(free.sum()),
               window=float(len(tr) * h))
    row["status"], row["period"] = lc.classify(tr, h)
    return row


def main(out_path="hard_families.jsonl"):
    jobs = [(f, 1000, 7000 + i, 1_000_000, 1.0, 400) for f in ("barthel", "qhid") for i in range(16)]
    jobs += [(f, 2000, 9000 + i, 1_000_000, 1.0, 300) for f in ("barthel", "qhid") for i in range(6)]
    with Pool(4) as pool, open(out_path, "w") as f:
        for r in pool.imap_unordered(job, jobs[::-1], chunksize=1):
            f.write(json.dumps(r) + "\n")
            f.flush()
            print(r, flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:2])
