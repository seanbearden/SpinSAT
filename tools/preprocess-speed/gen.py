#!/usr/bin/env python3
"""Writes the 13 extra formulas of docs/preprocessing.md into the folder given as the first argument."""
import random
import sys

D = sys.argv[1]


def write(name, n, cls):
    with open(f"{D}/{name}.cnf", "w") as f:
        f.write(f"p cnf {n} {len(cls)}\n")
        for c in cls:
            f.write(" ".join(map(str, c)) + " 0\n")


def rnd(n, m, k, rng):
    out = []
    for _ in range(m):
        vs = rng.sample(range(1, n + 1), k)
        out.append([v if rng.random() < 0.5 else -v for v in vs])
    return out


def planted(n, ratio, rng, k=3):
    sol = [rng.random() < 0.5 for _ in range(n + 1)]
    out = []
    while len(out) < int(n * ratio):
        vs = rng.sample(range(1, n + 1), k)
        c = [v if rng.random() < 0.5 else -v for v in vs]
        if any((l > 0) == sol[abs(l)] for l in c):
            out.append(c)
    return out


rng = random.Random(20261228)
for n in (3000, 5000, 8000):
    write(f"planted-n{n}-r4.3", n, planted(n, 4.3, rng))
for r in (1.5, 2.5, 3.5, 5.5):
    write(f"uniform-n2000-r{r}", 2000, rnd(2000, int(2000 * r), 3, rng))
# Two- and three-literal clauses with ten units: long propagation.
for share in (0.3, 0.6):
    n = 1500
    cls = []
    for _ in range(int(n * 2.2)):
        k = 2 if rng.random() < share else 3
        vs = rng.sample(range(1, n + 1), k)
        cls.append([v if rng.random() < 0.5 else -v for v in vs])
    for _ in range(10):
        cls.append([rng.choice([1, -1]) * rng.randint(1, n)])
    write(f"mixed-n{n}-pairs{share}", n, cls)
write("k5-n400-r18", 400, rnd(400, 7200, 5, rng))
write("k7-n150-r70", 150, rnd(150, 10500, 7, rng))
# Exactly one of each group of six, random implications, and clauses that others subsume.
n = 1200
cls = []
for g in range(n // 6):
    vs = [g * 6 + i for i in range(1, 7)]
    cls.append(vs[:])
    for a in range(6):
        for b in range(a + 1, 6):
            cls.append([-vs[a], -vs[b]])
for _ in range(2500):
    a, b, c = rng.sample(range(1, n + 1), 3)
    cls.append([-a, b] if rng.random() < 0.5 else [-a, b, c])
for _ in range(300):
    c = list(rng.choice(cls))
    c.append(rng.randint(1, n))
    cls.append(c)
rng.shuffle(cls)
write("groups-n1200", n, cls)
# Three colors on a random graph of 500 vertices and 1,050 edges.
V = 500
E = [tuple(rng.sample(range(V), 2)) for _ in range(1050)]
cls = []
for v in range(V):
    cls.append([3 * v + 1, 3 * v + 2, 3 * v + 3])
    for a in range(3):
        for b in range(a + 1, 3):
            cls.append([-(3 * v + a + 1), -(3 * v + b + 1)])
for u, v in E:
    for c in range(3):
        cls.append([-(3 * u + c + 1), -(3 * v + c + 1)])
write("coloring-v500", 3 * V, cls)
