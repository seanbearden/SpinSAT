"""Search small satisfiable formulas for runs that never solve (bounded-memory traps).

Formulas: every satisfiable set of distinct 3-literal clauses on n = 3 variables (all 255
nonempty proper subsets of the 8 possible clauses), and random satisfiable formulas on n = 4
(M = 6..28) and n = 5 (M = 10..40). For each formula: 24 random starts plus 6 structured
starts that sit where a trap would be (v near 0; x_s all 0 or all 1; x_l large), integrated with
SpinSAT's adaptive Euler step and, separately, a fixed step 2^-7. A run that has not solved
after 200k steps is rerun to 5M steps and its memory growth recorded.
Also: the LP value val(F) = max_w min_a sum_m w_m [a violates m] of the UNSAT formulas of
unsolved_orbits.py (WCore.lean: memory unbounded on every run if val(F) > delta).
"""
import itertools
import json
import sys
import zlib
from multiprocessing import Pool

import numba as nb
import numpy as np
from scipy.optimize import linprog

import unsolved_orbits as uo

A, BE, GA, DE, EP, ZE = uo.A, uo.BE, uo.GA, uo.DE, uo.EP, uo.ZE


@nb.njit(cache=True)
def run(idx, q, n, v, xs, xl, X, max_steps, fixed_dt):
    m = idx.shape[0]
    L = np.empty(3)
    vd = np.empty(n)
    Cm = np.empty(m)
    t = 0.0
    for k in range(max_steps):
        vd[:] = 0.0
        nviol = 0
        for j in range(m):
            for a in range(3):
                L[a] = 0.5 * (1.0 - q[j, a] * v[idx[j, a]])
            amin = 0
            for a in range(1, 3):
                if L[a] < L[amin]:
                    amin = a
            C = L[amin]
            Cm[j] = C
            if C >= 0.5:
                nviol += 1
            for a in range(3):
                o = 1e9
                for b in range(3):
                    if b != a and L[b] < o:
                        o = L[b]
                g = 0.5 * q[j, a] * o
                r = q[j, a] * C * C if a == amin else 0.0
                vd[idx[j, a]] += xl[j] * xs[j] * g + (1.0 + ZE * xl[j]) * (1.0 - xs[j]) * r
        if nviol == 0:
            return k, t, xl.sum()
        if fixed_dt > 0:
            dt = fixed_dt
        else:
            mx = 0.0
            for i in range(n):
                if abs(vd[i]) > mx:
                    mx = abs(vd[i])
            dt = uo.DT_MAX if mx == 0.0 else max(uo.DT_MIN, min(uo.DT_MAX, 1.0 / mx))
        for j in range(m):
            xs[j] = min(1.0, max(0.0, xs[j] + dt * BE * (xs[j] + EP) * (Cm[j] - GA)))
            xl[j] = min(X, max(1.0, xl[j] + dt * A * (Cm[j] - DE)))
        for i in range(n):
            v[i] = min(1.0, max(-1.0, v[i] + dt * vd[i]))
        t += dt
    return -1, t, xl.sum()


ALL3 = [(list(c), list(s)) for c in itertools.combinations(range(3), 3)
        for s in itertools.product((-1, 1), repeat=3)]


def is_sat(idx, q, n):
    for bits in itertools.product((-1, 1), repeat=n):
        a = np.array(bits)
        if np.all(np.any(q == a[idx], axis=1)):
            return True
    return False


def formulas():
    out = []
    for r in range(1, 8):
        for sub in itertools.combinations(range(8), r):
            idx = np.array([ALL3[i][0] for i in sub])
            q = np.array([ALL3[i][1] for i in sub], float)
            out.append(("n3", 3, idx, q, sub))
    rng = np.random.default_rng(5)
    for n, Ms, cnt in ((4, range(6, 29), 300), (5, range(10, 41), 300)):
        pool = [(list(c), list(s)) for c in itertools.combinations(range(n), 3)
                for s in itertools.product((-1, 1), repeat=3)]
        made = 0
        while made < cnt:
            m = int(rng.choice(list(Ms)))
            sub = rng.choice(len(pool), m, replace=False)
            idx = np.array([pool[i][0] for i in sub])
            q = np.array([pool[i][1] for i in sub], float)
            if is_sat(idx, q, n):
                out.append((f"n{n}", n, idx, q, tuple(int(x) for x in sub)))
                made += 1
    return out


def starts(rng, n, m, q, idx):
    S = []
    for _ in range(24):
        v = rng.uniform(-1, 1, n)
        S.append((v, np.min(0.5 * (1 - q * v[idx]), axis=1), np.ones(m)))
    v0 = rng.uniform(-1e-3, 1e-3, n)
    S.append((v0.copy(), np.ones(m), np.ones(m)))
    S.append((v0.copy(), np.zeros(m), np.ones(m)))
    S.append((np.zeros(n), np.ones(m), np.ones(m)))
    S.append((rng.uniform(-1, 1, n), np.ones(m), np.full(m, 1e3)))
    S.append((rng.uniform(-1, 1, n), np.zeros(m), np.full(m, 1e3)))
    S.append((rng.uniform(-0.1, 0.1, n), rng.uniform(0, 1, m), rng.uniform(1, 100, m)))
    return S


def job(f):
    tag, n, idx, q, sub = f
    m = len(idx)
    idx = idx.astype(np.int64)
    rng = np.random.default_rng(zlib.crc32(repr((tag, sub)).encode()))
    res = dict(tag=tag, n=n, m=m, sub=list(sub), runs=0, unsolved=[], max_steps=0)
    for si, (v, xs, xl) in enumerate(starts(rng, n, m, q, idx)):
        for fdt in (0.0, 2.0**-7):
            k, t, S = run(idx, q, n, v.copy(), xs.copy(), xl.copy(), 1e4 * m, 200_000, fdt)
            res["runs"] += 1
            if k < 0:
                k2, t2, S2 = run(idx, q, n, v.copy(), xs.copy(), xl.copy(), 1e4 * m, 5_000_000, fdt)
                res["unsolved"].append(dict(start=si, fixed_dt=fdt, k5M=int(k2), t=float(t2),
                                            sumxl=float(S2), sumxl_200k=float(S)))
            else:
                res["max_steps"] = max(res["max_steps"], int(k))
    return res


def lpval(idx, q, n):
    m = len(idx)
    V = []
    for bits in itertools.product((-1, 1), repeat=n):
        a = np.array(bits)
        V.append((~np.any(q == a[idx], axis=1)).astype(float))
    V = np.array(V)
    # max t s.t. V w >= t, sum w = 1, w >= 0  ->  min -t
    c = np.zeros(m + 1)
    c[-1] = -1
    A_ub = np.hstack([-V, np.ones((len(V), 1))])
    r = linprog(c, A_ub=A_ub, b_ub=np.zeros(len(V)), A_eq=[[1.0] * m + [0.0]], b_eq=[1.0],
                bounds=[(0, None)] * m + [(None, None)])
    return float(-r.fun)


def lpjob(a):
    n, m, seed = a
    rng = np.random.default_rng(seed)
    while True:
        idx, q = uo.rand3(rng, n, m)
        if uo.nsol(idx, q, n) == 0:
            break
    return dict(kind="lp", n=n, m=m, seed=seed, val=lpval(idx, q, n))


def main(out_path="sat_trap_search.jsonl"):
    lp = []
    for n, ms in ((4, (8, 12, 20)), (5, (12, 20, 30)), (6, (20, 30, 45)), (8, (40, 60, 80)),
                  (10, (50, 70, 100)), (12, (60, 90, 120))):
        for m in ms:
            for i in range(4):
                lp.append((n, m, 10_000 * n + 100 * m + i))
    with Pool(4) as pool, open(out_path, "w") as f:
        for r in pool.imap_unordered(lpjob, lp, chunksize=1):
            f.write(json.dumps(r) + "\n")
        for r in pool.imap_unordered(job, formulas(), chunksize=4):
            f.write(json.dumps(r) + "\n")
            f.flush()
            if r["unsolved"]:
                print(json.dumps(r), flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:2])
