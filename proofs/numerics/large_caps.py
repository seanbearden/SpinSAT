"""Do the capped-memory limit cycles survive at realistic sizes and caps?

2-hidden planted 3-SAT at clause ratio 4.3, n = 50..800, x_l cap X in {3, 10, 100, 1e3, 1e4*M}.
Dynamics as in periodic_orbits.py (paper equations, zeta=0.1, linear x_s update,
rigidity q*C^p), but with SpinSAT's adaptive Euler step dt = clip(1/max|dv/dt|, 2^-7, 2^10),
no restarts and no per-clause alpha heuristic. Each unsolved run is classified from
its last stretch of states sampled at fixed time intervals.

Usage:  python large_caps.py   (needs numpy and numba; under an hour on 4 cores)
"""
import json
import sys
from multiprocessing import Pool

import numba as nb
import numpy as np

A, BE, GA, DE, EP, ZE = 5.0, 20.0, 0.25, 0.05, 1e-3, 0.1
DT_MIN, DT_MAX = 2.0**-7, 2.0**10


@nb.njit(cache=True)
def sim(idx, q, n, v, xs, xl, X, p, max_steps, h, nrec):
    m = idx.shape[0]
    L = np.empty(3)
    vd = np.empty(n)
    Cm = np.empty(m)
    out = np.zeros((nrec, n + 2 * m))
    t = 0.0
    nxt = h
    s = 0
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
                r = q[j, a] * C**p if a == amin else 0.0
                vd[idx[j, a]] += xl[j] * xs[j] * g + (1.0 + ZE * xl[j]) * (1.0 - xs[j]) * r
        if nviol == 0:
            return k, t, 0, out, s
        mx = 0.0
        for i in range(n):
            if abs(vd[i]) > mx:
                mx = abs(vd[i])
        dt = DT_MAX if mx == 0.0 else max(DT_MIN, min(DT_MAX, 1.0 / mx))
        for j in range(m):
            xs[j] = min(1.0, max(0.0, xs[j] + dt * BE * (xs[j] + EP) * (Cm[j] - GA)))
            xl[j] = min(X, max(1.0, xl[j] + dt * A * (Cm[j] - DE)))
        for i in range(n):
            v[i] = min(1.0, max(-1.0, v[i] + dt * vd[i]))
        t += dt
        while t >= nxt:
            out[s % nrec, :n] = v
            out[s % nrec, n:n + m] = xs
            out[s % nrec, n + m:] = xl
            s += 1
            nxt += h
    return -1, t, nviol, out, s


def planted(rng, n, m):
    """2-hidden planted 3-SAT: every clause has one or two literals true under a random
    assignment a, so both a and -a satisfy it and the local bias of plain planting is gone."""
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
    return idx, q


def classify(tr, h):
    """'fixed', 'periodic' (regular full-state returns, period) or 'moving'."""
    sp = np.linalg.norm(np.diff(tr, axis=0), axis=1)
    scale = np.sqrt((tr.std(0) ** 2).sum())
    if np.median(sp[-50:]) < 1e-9:
        return "fixed", None
    d = np.linalg.norm(tr - tr[-1], axis=1)
    tol = 1e-2 * scale
    lm = [i for i in range(1, len(d) - 2) if d[i] < d[i - 1] and d[i] <= d[i + 1] and d[i] < tol]
    if len(lm) < 3:
        return "moving", None
    g = np.diff(lm) * h
    return ("periodic" if np.std(g) <= h else "moving"), float(np.median(g))


def job(args):
    n, seed, X, p, max_steps, h, nrec = args
    rng = np.random.default_rng(seed)
    m = int(round(4.3 * n))
    idx, q = planted(rng, n, m)
    v = rng.uniform(-1, 1, n)
    xs = np.min(0.5 * (1 - q * v[idx]), axis=1)
    xl = np.ones(m)
    k, t, U, out, s = sim(idx, q, n, v, xs, xl, float(X), p, max_steps, h, nrec)
    row = dict(n=n, seed=seed, X=float(X), p=p, steps=int(k if k >= 0 else max_steps), t=float(t))
    if k >= 0:
        row["status"] = "solved"
        return row
    tr = np.roll(out, -(s % nrec), axis=0) if s >= nrec else out[:s]
    row.update(U=int(U), xl_max=float(xl.max()), at_cap=float(np.mean(xl >= X)), at_floor=float(np.mean(xl <= 1.0)))
    row["status"], row["period"] = classify(tr, h) if len(tr) > 10 else ("moving", None)
    return row


def main(out_path="large_caps.jsonl", per_n=8, max_steps=500_000):
    jobs = []
    for n in (50, 100, 200, 400, 800):
        m = int(round(4.3 * n))
        for X in (3, 10, 100, 1000, 1e4 * m):
            for p in (2, 1):
                for i in range(per_n):
                    jobs.append((n, 1000 * n + i, X, p, max_steps, 0.5, 600))
    with Pool(4) as pool, open(out_path, "w") as f:
        for r in pool.imap_unordered(job, jobs, chunksize=1):
            f.write(json.dumps(r) + "\n")
            f.flush()
            if r["status"] != "solved":
                print(r, flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:2])
