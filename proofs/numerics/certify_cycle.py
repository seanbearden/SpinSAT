"""Newton shooting for the limit cycle of formula 279 (n=6, m=37, cap x_l <= 2, rigidity q*C^2).

The formula is rebuilt exactly as periodic_orbits.py builds it (seed 7, the 280th formula).
A Poincare section v_0 = s (upward) is crossed twice per period, so the map shot is P∘P.
Coordinates pinned to a bound for the whole orbit (all x_l at the cap, 11 x_s at 0, 1 at 1)
are held fixed; the script prints the strict margins that keep them pinned.
Projected forward Euler at dt = 4e-4, 2e-4, 1e-4, 5e-5: the period converges at O(dt).

Usage:  python certify_cycle.py   (needs numpy and numba; about one minute)
"""
import importlib.util
import os

import numba as nb
import numpy as np

_here = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("po", os.path.join(_here, "periodic_orbits.py"))
po = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(po)
A, BE, GA, DE, EP, ZE = po.A, po.BE, po.GA, po.DE, po.EP, po.ZE


@nb.njit(cache=True)
def step(idx, q, n, v, xs, xl, X, p, dt, vd, L):
    m = idx.shape[0]
    vd[:] = 0.0
    for j in range(m):
        for a in range(3):
            L[a] = 0.5 * (1.0 - q[j, a] * v[idx[j, a]])
        amin = 0
        for a in range(1, 3):
            if L[a] < L[amin]:
                amin = a
        C = L[amin]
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
    for i in range(n):
        v[i] = min(1.0, max(-1.0, v[i] + dt * vd[i]))


@nb.njit(cache=True)
def evolve(idx, q, n, x, X, p, dt, steps):
    m = idx.shape[0]
    v = x[:n].copy()
    xs = x[n:n + m].copy()
    xl = x[n + m:].copy()
    vd = np.empty(n)
    L = np.empty(3)
    for _ in range(steps):
        step(idx, q, n, v, xs, xl, X, p, dt, vd, L)
    return np.concatenate((v, xs, xl))


@nb.njit(cache=True)
def poincare(idx, q, n, x0, X, p, dt, k0, s, tmin, tmax):
    m = idx.shape[0]
    v = x0[:n].copy()
    xs = x0[n:n + m].copy()
    xl = x0[n + m:].copy()
    vd = np.empty(n)
    L = np.empty(3)
    prev = np.empty(n + 2 * m)
    t = 0.0
    for _ in range(int(tmax / dt)):
        prev[:n] = v
        prev[n:n + m] = xs
        prev[n + m:] = xl
        step(idx, q, n, v, xs, xl, X, p, dt, vd, L)
        t += dt
        if t > tmin and prev[k0] < s <= v[k0]:
            w = (s - prev[k0]) / (v[k0] - prev[k0])
            cur = np.concatenate((v, xs, xl))
            return prev + w * (cur - prev), t - dt + w * dt
    return prev, -1.0


@nb.njit(cache=True)
def margins(idx, q, n, x, X, p, dt, steps):
    m = idx.shape[0]
    v = x[:n].copy()
    xs = x[n:n + m].copy()
    xl = x[n + m:].copy()
    vd = np.empty(n)
    L = np.empty(3)
    cmin = np.full(m, 9.0)
    cmax = np.full(m, -9.0)
    smin = np.full(m, 9.0)
    smax = np.full(m, -9.0)
    for _ in range(steps):
        for j in range(m):
            c = 9.0
            for a in range(3):
                c = min(c, 0.5 * (1 - q[j, a] * v[idx[j, a]]))
            cmin[j] = min(cmin[j], c)
            cmax[j] = max(cmax[j], c)
            smin[j] = min(smin[j], xs[j])
            smax[j] = max(smax[j], xs[j])
        step(idx, q, n, v, xs, xl, X, p, dt, vd, L)
    return cmin, cmax, smin, smax


def main():
    rng = np.random.default_rng(7)
    forms = []
    for _ in range(400):
        n = int(rng.integers(3, 11))
        m = max(2, int(round(rng.uniform(2.5, 7) * n)))
        idx, q = po.planted(rng, n, m)
        forms.append((n, idx, q, rng.uniform(-1, 1, n)))
    n, idx, q, v0 = forms[279]
    m = len(idx)
    X, p = 2.0, 2
    x = np.concatenate([v0, np.min(0.5 * (1 - q * v0[idx]), axis=1), np.ones(m)])
    x = evolve(idx, q, n, x, X, p, 1e-3, 6_000_000)
    x = evolve(idx, q, n, x, X, p, 1e-4, 5_000_000)
    k0, s = 0, 0.39636138203723414  # section: v_0 at the middle of its swing
    y, _ = poincare(idx, q, n, x, X, p, 1e-4, k0, s, 0.0, 100.0)

    def P2(y, dt):
        a, t1 = poincare(idx, q, n, y, X, p, dt, k0, s, 0.05, 100.0)
        b, t2 = poincare(idx, q, n, a, X, p, dt, k0, s, 0.05, 100.0)
        return b, t1 + t2

    cmin, cmax, smin, smax = margins(idx, q, n, y, X, p, 1e-4, 75_828)
    st0, st1 = np.where(smax == 0)[0], np.where(smin == 1)[0]
    print(f"x_l pinned at the cap: min_m min_t C_m - delta = {(cmin - DE).min():.4f} (> 0)")
    print(f"{len(st0)} x_s pinned at 0: max C - gamma = {(cmax[st0] - GA).max():.4f} (< 0)")
    print(f"{len(st1)} x_s pinned at 1: min C - gamma = {(cmin[st1] - GA).min():.4f} (> 0)")
    free = [i for i in range(n) if i != k0] + [n + j for j in range(m) if j not in st0 and j not in st1]
    for dt in (4e-4, 2e-4, 1e-4, 5e-5):
        for _ in range(12):
            Py, T = P2(y, dt)
            G = (Py - y)[free]
            J = np.zeros((len(free), len(free)))
            for c, i in enumerate(free):
                yp = y.copy()
                yp[i] += 1e-7
                J[:, c] = (P2(yp, dt)[0] - Py)[free] / 1e-7
            if np.linalg.norm(G) < 1e-10:
                break
            y = y.copy()
            y[free] += np.linalg.solve(np.eye(len(free)) - J, G)
        mu = np.sort(np.abs(np.linalg.eigvals(J)))[::-1]
        print(f"dt={dt:g}: period {T:.5f}, |P2(y)-y| = {np.linalg.norm(G):.1e}, |multipliers| top 5 {np.round(mu[:5], 4)}")


if __name__ == "__main__":
    main()
