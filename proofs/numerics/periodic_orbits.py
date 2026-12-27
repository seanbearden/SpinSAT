"""Search for periodic orbits of the full DMM (voltages + x_s + x_l) on small planted 3-SAT.

Projected (clamped) forward Euler of the paper's equations with the code's defaults:
alpha=5, beta=20, gamma=1/4, delta=1/20, eps=1e-3, zeta=0.1, linear x_s update,
rigidity q*C^p (p=2 code default, p=1 paper Eq. 6), x_l in [1, X].

Usage:  python periodic_orbits.py            (needs numpy and numba)
Prints, for each formula that cycles at X=2, whether the cycle survives larger caps.
"""
import numpy as np
import numba as nb

A, BE, GA, DE, EP, ZE = 5.0, 20.0, 0.25, 0.05, 1e-3, 0.1


@nb.njit(cache=True)
def run(idx, q, n, v, xs, xl, X, p, dt, steps, rec_every, nrec):
    m = idx.shape[0]
    L = np.empty(3)
    vd = np.empty(n)
    out = np.zeros((nrec, n + 2 * m))
    r0 = steps - rec_every * nrec
    for k in range(steps):
        vd[:] = 0.0
        allsat = True
        for j in range(m):
            for a in range(3):
                L[a] = 0.5 * (1.0 - q[j, a] * v[idx[j, a]])
            amin = 0
            for a in range(1, 3):
                if L[a] < L[amin]:
                    amin = a
            C = L[amin]
            if C >= 0.5:
                allsat = False
            for a in range(3):
                o = 1e9
                for b in range(3):
                    if b != a and L[b] < o:
                        o = L[b]
                g = 0.5 * q[j, a] * o
                r = q[j, a] * C**p if a == amin else 0.0
                vd[idx[j, a]] += xl[j] * xs[j] * g + (1.0 + ZE * xl[j]) * (1.0 - xs[j]) * r
            xs[j] = min(1.0, max(0.0, xs[j] + dt * BE * (xs[j] + EP) * (C - GA)))
            xl[j] = min(X, max(1.0, xl[j] + dt * A * (C - DE)))
        if allsat:
            return k, out
        for i in range(n):
            v[i] = min(1.0, max(-1.0, v[i] + dt * vd[i]))
        if k >= r0 and (k - r0) % rec_every == 0:
            s = (k - r0) // rec_every
            out[s, :n] = v
            out[s, n:n + m] = xs
            out[s, n + m:] = xl
    return -1, out


def planted(rng, n, m):
    a = rng.integers(0, 2, n) * 2 - 1
    idx = np.zeros((m, 3), np.int64)
    q = np.zeros((m, 3))
    j = 0
    while j < m:
        vs = rng.choice(n, 3, replace=False)
        qq = rng.integers(0, 2, 3) * 2 - 1
        if np.any(qq == a[vs]):
            idx[j], q[j] = vs, qq
            j += 1
    return idx, q


def classify(tr, h):
    """'fixed', 'periodic' (regular full-state returns), or 'moving'."""
    sp = np.linalg.norm(np.diff(tr, axis=0), axis=1) / h
    if np.median(sp[-2000:]) < 1e-6:
        return "fixed", None
    d = np.linalg.norm(tr - tr[-1], axis=1)
    tol = 1e-2 * np.sqrt((tr.std(0) ** 2).sum())
    lm = [i for i in range(1, len(d) - int(1 / h)) if d[i] < d[i - 1] and d[i] <= d[i + 1] and d[i] < tol]
    if len(lm) < 3:
        return "moving", None
    g = np.diff(lm) * h
    return ("periodic" if np.std(g) < 0.1 else "moving"), float(np.median(g))


def simulate(F, X, p, dt=0.005, T=6000.0, h=0.05):
    n, idx, q, v0 = F
    m = len(idx)
    v = v0.copy()
    C0 = np.min(0.5 * (1 - q * v[idx]), axis=1)
    k, tr = run(idx, q, n, v, C0.copy(), np.ones(m), X, p, dt, int(T / dt), int(h / dt), int(1000 / h))
    return ("solved", k * dt) if k >= 0 else classify(tr, h)


def main():
    rng = np.random.default_rng(7)
    forms = []
    for _ in range(400):
        n = int(rng.integers(3, 11))
        m = max(2, int(round(rng.uniform(2.5, 7) * n)))
        idx, q = planted(rng, n, m)
        forms.append((n, idx, q, rng.uniform(-1, 1, n)))
    for p in (2, 1):
        for t, F in enumerate(forms):
            r = simulate(F, 2.0 if p == 2 else 5.0, p)
            if r[0] in ("periodic", "moving"):
                scan = [(X, simulate(F, X, p)) for X in (2, 3, 5, 10, 30, 100, 1000)]
                print(f"p={p} formula {t} (n={F[0]}, m={len(F[1])}):", scan, flush=True)


if __name__ == "__main__":
    main()
