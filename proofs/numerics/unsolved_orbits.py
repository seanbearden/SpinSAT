"""Never-solving orbits below the memory cap: do they exist, and does memory stay bounded?

Dynamics exactly as large_caps.py (paper equations, zeta 0.1, linear x_s update, rigidity
q*C^p, SpinSAT's adaptive Euler step, no restarts, fixed alpha). Two families:
  * UNSAT random 3-SAT on n = 4..12 variables (checked by brute force), M = 8..120: no run can
    solve, so the question is whether long-term memory diverges (as the Lean theorem
    euler_unsolved_growth forces when M*delta < 1/2) or stays bounded (a bounded never-solving
    orbit far below the cap).
  * SAT random 3-SAT with a unique solution, n = 8..16 at ratio 5, at the code's cap 1e4*M.
Each run records (t, sum x_l, max x_l, #violated) every `every` steps, and a ring buffer of
full states at fixed time spacing for classification (fixed / periodic / moving).
"""
import itertools
import json
import sys
from multiprocessing import Pool

import numba as nb
import numpy as np

A, BE, GA, DE, EP, ZE = 5.0, 20.0, 0.25, 0.05, 1e-3, 0.1
DT_MIN, DT_MAX = 2.0**-7, 2.0**10


@nb.njit(cache=True)
def sim(idx, q, n, v, xs, xl, X, p, max_steps, every, h, nrec):
    m = idx.shape[0]
    L = np.empty(3)
    vd = np.empty(n)
    Cm = np.empty(m)
    nlog = max_steps // every + 1
    log = np.zeros((nlog, 4))
    out = np.zeros((nrec, n + 2 * m))
    t = 0.0
    nxt = h
    s = 0
    li = 0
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
        if k % every == 0:
            log[li, 0] = t
            log[li, 1] = xl.sum()
            log[li, 2] = xl.max()
            log[li, 3] = nviol
            li += 1
        if nviol == 0:
            return k, t, out, s, log[:li]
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
    return -1, t, out, s, log[:li]


def nsol(idx, q, n):
    cnt = 0
    for bits in itertools.product((-1, 1), repeat=n):
        a = np.array(bits)
        if np.all(np.any(q == a[idx], axis=1)):
            cnt += 1
            if cnt > 1:
                return cnt
    return cnt


def rand3(rng, n, m):
    idx = np.array([rng.choice(n, 3, replace=False) for _ in range(m)])
    q = rng.integers(0, 2, (m, 3)) * 2 - 1
    return idx, q.astype(float)


def classify(tr, h):
    sp = np.linalg.norm(np.diff(tr, axis=0), axis=1)
    scale = np.sqrt((tr.std(0) ** 2).sum())
    if np.median(sp[-50:]) < 1e-9 * max(1.0, scale):
        return "fixed", None
    d = np.linalg.norm(tr - tr[-1], axis=1)
    tol = 1e-2 * scale
    lm = [i for i in range(1, len(d) - 2) if d[i] < d[i - 1] and d[i] <= d[i + 1] and d[i] < tol]
    if len(lm) < 3:
        return "moving", None
    g = np.diff(lm) * h
    return ("periodic" if np.std(g) <= h else "moving"), float(np.median(g))


def job(args):
    kind, n, m, seed, X, p, max_steps = args
    rng = np.random.default_rng(seed)
    while True:
        idx, q = rand3(rng, n, m)
        c = nsol(idx, q, n)
        if (kind == "unsat" and c == 0) or (kind == "sat" and c == 1):
            break
    Xv = 1e4 * m if X == "code" else float(X)
    v = rng.uniform(-1, 1, n)
    xs = np.min(0.5 * (1 - q * v[idx]), axis=1)
    xl = np.ones(m)
    k, t, out, s, log = sim(idx, q, n, v, xs, xl, Xv, p, max_steps, 1000, 1.0, 400)
    row = dict(kind=kind, n=n, m=m, seed=seed, X=Xv, p=p, t=float(t),
               steps=int(k if k >= 0 else max_steps))
    if k >= 0:
        row["status"] = "solved"
        return row
    tr = np.roll(out, -(s % len(out)), axis=0) if s >= len(out) else out[:s]
    # memory growth: sum x_l at 1/4, 1/2, 3/4 and the end of the run, and the late slope
    T = log[:, 0]
    S = log[:, 1]
    marks = [int(len(T) * f) - 1 for f in (0.25, 0.5, 0.75, 1.0)]
    row.update(sumxl=[float(S[i]) for i in marks], tmarks=[float(T[i]) for i in marks],
               xl_max=float(log[-1, 2]), at_cap=float(np.mean(xl >= Xv)),
               late_rate=float((S[-1] - S[marks[1]]) / max(T[-1] - T[marks[1]], 1e-12)),
               bound_rate=float(A * (0.5 - m * DE)),
               mean_viol=float(log[len(log) // 2:, 3].mean()))
    row["status"], row["period"] = classify(tr, 1.0) if len(tr) > 10 else ("moving", None)
    return row


def main(out_path="unsolved_orbits.jsonl", max_steps=10_000_000):
    jobs = []
    for n, ms in ((4, (8, 12, 20)), (5, (12, 20, 30)), (6, (20, 30, 45)), (8, (40, 60, 80)),
                  (10, (50, 70, 100)), (12, (60, 90, 120))):
        for m in ms:
            for i in range(4):
                jobs.append(("unsat", n, m, 10_000 * n + 100 * m + i, 1e15, 2, max_steps))
    for n in (8, 10, 12, 14, 16):
        for i in range(8):
            jobs.append(("sat", n, int(round(5.0 * n)), 20_000 * n + i, "code", 2, max_steps))
    with Pool(4) as pool, open(out_path, "w") as f:
        for r in pool.imap_unordered(job, jobs, chunksize=1):
            f.write(json.dumps(r) + "\n")
            f.flush()
            print(json.dumps(r), flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:2])
