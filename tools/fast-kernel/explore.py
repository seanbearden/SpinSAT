"""NOT part of the registered verdict. A steadier summary than a ratio of medians:
geometric mean ratio of step counts, each capped at the arm's cap, fast / exact, paired, formulas as clusters."""
import json, sys, math, collections
import numpy as np
def load(paths):
    """Rows from .jsonl files (as run.py writes them) or from rows.csv (the copy kept in the repository)."""
    out = []
    for p in paths:
        if p.endswith(".csv"):
            import csv
            for r in csv.DictReader(open(p)):
                if r["arm"].startswith("PILOT"): continue
                out.append(dict(arm=r["arm"], f=int(r["f"]), seed=int(r["seed"]), kernel=r["kernel"], cap=int(r["cap"]),
                                status=r["status"], steps=int(r["steps"]), rc=int(r["rc"]), fast_line=r["fast_line"] == "1",
                                model_ok=r["model_ok"] == "1"))
        else:
            out += [json.loads(l) for l in open(p)]
    return out
rows = load(sys.argv[1:])
def st(r): return r["steps"] if r["status"] == "SATISFIABLE" else r["cap"]
def go(name, a, b):
    fs = sorted(a); d = np.array([[math.log10(b[f][s]) - math.log10(a[f][s]) for s in sorted(a[f])] for f in fs])
    rng = np.random.default_rng(20261228); idx = rng.integers(0, len(fs), (10000, len(fs)))
    boot = d[idx].mean((1, 2)); lo, hi = np.percentile(boot, [5, 95])
    less = int((d < 0).sum()); more = int((d > 0).sum())
    print(f"{name}: capped geometric mean ratio {10**d.mean():.3f} [{10**lo:.3f}, {10**hi:.3f}] (90%); second side fewer steps in {less} pairs, more in {more}, equal {d.size-less-more}")
for arm in ("A500", "A1000", "B1000", "AR1000"):
    a, b = collections.defaultdict(dict), collections.defaultdict(dict)
    for r in rows:
        if r["arm"] == arm: (a if r["kernel"] == "exact" else b)[r["f"]][r["seed"]] = st(r)
    if b and sorted(a) == sorted(b): go(arm + " fast/exact", a, b)
a, b = collections.defaultdict(dict), collections.defaultdict(dict)
for r in rows:
    if r["kernel"] == "exact" and r["arm"] == "A500": a[r["f"]][r["seed"]] = st(r)
    if r["arm"] == "Y500": b[r["f"]][r["seed"] - 10] = st(r)
if b: go("A500 yardstick seed+10/seed", a, b)
a, b = collections.defaultdict(dict), collections.defaultdict(dict)
for r in rows:
    if r["kernel"] == "exact" and r["arm"] == "A1000": a[r["f"]][r["seed"]] = st(r)
    if r["arm"] == "Y1000": b[r["f"]][r["seed"] - 10] = st(r)
if b: go("A1000 yardstick seed+10/seed", a, b)
