"""Generators for the two published memcomputing MaxSAT families, old-format WCNF out.

delta   : delta-Max-E3SAT (Traversa et al. 2018; Sheldon et al. 2019)
loops   : frustrated-loop weighted MAX-2-SAT on a bipartite graph (Pei, Manukian,
          Di Ventra 2020, Algorithm 1), frustration index 0.2
"""
import random
import sys


def write_wcnf(path, nvars, clauses, comment):
    """clauses: list of (weight, [lits]); every clause soft. Old format, top unused."""
    top = sum(w for w, _ in clauses) + 1
    with open(path, "w") as f:
        f.write(f"c {comment}\n")
        f.write(f"p wcnf {nvars} {len(clauses)} {top}\n")
        for w, lits in clauses:
            f.write(f"{w} {' '.join(map(str, lits))} 0\n")


def delta_max_e3sat(n, seed):
    assert n % 4 == 0
    rng = random.Random(seed)
    # 1.25 n equations, 3.75 n slots: 3/4 of the variables 4 times, 1/4 of them 3 times.
    order = list(range(1, n + 1))
    rng.shuffle(order)
    stubs = []
    for idx, var in enumerate(order):
        stubs += [var] * (4 if idx < 3 * n // 4 else 3)
    while True:
        rng.shuffle(stubs)
        bad = [i for i in range(0, len(stubs), 3) if len(set(stubs[i:i + 3])) < 3]
        tries = 0
        while bad and tries < 100000:
            i = bad.pop()
            j = rng.randrange(len(stubs))
            a = i + rng.randrange(3)
            stubs[a], stubs[j] = stubs[j], stubs[a]
            for base in {i, j - j % 3}:
                if len(set(stubs[base:base + 3])) < 3 and base not in bad:
                    bad.append(base)
            tries += 1
        if not bad:
            break
    clauses = []
    for i in range(0, len(stubs), 3):
        x, y, z = stubs[i:i + 3]
        b = rng.randrange(2)
        # x^y^z = b: forbid the four assignments of the wrong parity.
        for sx in (1, -1):
            for sy in (1, -1):
                for sz in (1, -1):
                    negs = (sx < 0) + (sy < 0) + (sz < 0)
                    if negs % 2 == (0 if b == 1 else 1):
                        clauses.append((1, [sx * x, sy * y, sz * z]))
    return n, clauses


def frustrated_loops(n, density, seed):
    """n visible, n hidden; N = density*n loops; weights +4,+4,+4,-3 per loop."""
    rng = random.Random(seed)
    m = n
    loops = round(density * n)
    w = {}
    get = lambda i, j: w.get((i, j), 0)
    made = 0
    while made < loops:
        j1, j2 = rng.sample(range(m), 2)
        i1, i2 = rng.sample(range(n), 2)
        if get(i1, j1) >= 0 and get(i2, j1) <= 0 and get(i1, j2) >= 0 and get(i2, j2) >= 0:
            w[(i1, j1)] = get(i1, j1) + 4
            w[(i2, j1)] = get(i2, j1) - 3
            w[(i1, j2)] = get(i1, j2) + 4
            w[(i2, j2)] = get(i2, j2) + 4
            made += 1
    s = [rng.choice((1, -1)) for _ in range(n)]
    t = [rng.choice((1, -1)) for _ in range(m)]
    clauses = []
    for (i, j), val in sorted(w.items()):
        g = val * s[i] * t[j]
        v, h = i + 1, n + j + 1
        if g > 0:
            clauses += [(g, [v, -h]), (g, [-v, h])]
        elif g < 0:
            clauses += [(-g, [v, h]), (-g, [-v, -h])]
    return n + m, clauses, 3 * loops


if __name__ == "__main__":
    kind, out = sys.argv[1], sys.argv[2]
    if kind == "delta":
        n, seed = int(sys.argv[3]), int(sys.argv[4])
        nv, cl = delta_max_e3sat(n, seed)
        write_wcnf(out, nv, cl, f"delta-Max-E3SAT n={n} seed={seed}")
    else:
        n, density, seed = int(sys.argv[3]), float(sys.argv[4]), int(sys.argv[5])
        nv, cl, opt = frustrated_loops(n, density, seed)
        write_wcnf(out, nv, cl, f"frustrated loops n=m={n} density={density} seed={seed} planted_cost={opt}")
