"""Score the solve-rate test by the rules of PLAN.md and its Addendum 1.
usage: an.py rows.jsonl [more rows...]  -> prints a table and writes results.json"""
import json, sys, math, collections, os
import numpy as np
CAPS = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "caps.json")))            # arm -> step cap, from the pilot
B, SEED = 10000, 20261228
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
def quant(x, q):
    """q-th quantile of the Kaplan-Meier curve; every run is censored at the same cap, so the
    curve is the plain share solved by each step count. x: (..., n). inf = not reached."""
    x = np.sort(x, axis=-1)
    return x[..., math.ceil(q * x.shape[-1]) - 1]
def score(name, a, b):
    F, S = a.shape
    sa, sb = np.isfinite(a).mean(), np.isfinite(b).mean()
    q = 0.5 if min(sa, sb) >= 0.60 else 0.25 if min(sa, sb) >= 0.35 else None
    rng = np.random.default_rng(SEED)
    idx = rng.integers(0, F, (B, F))
    ra, rb = a[idx].reshape(B, -1), b[idx].reshape(B, -1)
    d = np.isfinite(rb).mean(1) - np.isfinite(ra).mean(1)
    out = dict(arm=name, formulas=F, pairs=F * S, solved_a=round(float(sa), 4), solved_b=round(float(sb), 4),
               D=round(float(sb - sa), 4), D90=[round(float(v), 4) for v in np.percentile(d, [5, 95])],
               both=int((np.isfinite(a) & np.isfinite(b)).sum()), only_a=int((np.isfinite(a) & ~np.isfinite(b)).sum()),
               only_b=int((~np.isfinite(a) & np.isfinite(b)).sum()), quantile=q)
    if q:
        qa, qb = quant(ra, q), quant(rb, q)
        with np.errstate(invalid="ignore"):
            r = np.where(np.isfinite(qa) & np.isfinite(qb), qb / qa, np.where(np.isfinite(qa), np.inf, np.where(np.isfinite(qb), 0.0, np.nan)))
        r = r[~np.isnan(r)]
        out.update(q_a=float(quant(a.reshape(-1), q)), q_b=float(quant(b.reshape(-1), q)),
                   R=round(float(quant(b.reshape(-1), q) / quant(a.reshape(-1), q)), 4),
                   R90=[round(float(v), 4) for v in np.percentile(r, [5, 95], method="closest_observation")])
    dl, dh = out["D90"]
    hold = -0.10 <= dl and dh <= 0.10
    broken = dh < -0.10 or dl > 0.10
    if q:
        rl, rh = out["R90"]
        hold = hold and 0.67 <= rl and rh <= 1.50
        broken = broken or rh < 0.67 or rl > 1.50
    else:
        hold = False
    out["verdict"] = "HOLD" if hold else "BROKEN" if broken else "UNDECIDED"
    return out
def sides(arm_a, pick_a, arm_b, pick_b, cap, off=0):
    """steps[formula][seed] for two sides; pick returns the pairing seed or None."""
    a, b = collections.defaultdict(dict), collections.defaultdict(dict)
    for r in rows:
        if r["cap"] != cap: continue
        steps = r["steps"] if r["status"] == "SATISFIABLE" else math.inf
        if r["arm"] == arm_a and pick_a(r) is not None: a[r["f"] + off][pick_a(r)] = steps
        if r["arm"] == arm_b and pick_b(r) is not None: b[r["f"] + off][pick_b(r)] = steps
    return a, b
def arr(a, b):
    fs = sorted(a); seeds = sorted(a[fs[0]])
    assert sorted(b) == fs and all(sorted(a[f]) == seeds and sorted(b[f]) == seeds for f in fs), "unpaired rows"
    return np.array([[a[f][s] for s in seeds] for f in fs]), np.array([[b[f][s] for s in seeds] for f in fs])
kern = lambda k: (lambda r: r["seed"] if r["kernel"] == k else None)
have = lambda arm: any(r["arm"] == arm for r in rows)
res = []
for arm in ("A500", "A1000", "B1000", "AR1000"):
    if have(arm):
        res.append(score(arm + " exact vs fast", *arr(*sides(arm, kern("exact"), arm, kern("fast"), CAPS[arm]))))
if have("A1000") and have("AR1000"):
    a1, b1 = sides("A1000", kern("exact"), "A1000", kern("fast"), CAPS["A1000"])
    a2, b2 = sides("AR1000", kern("exact"), "AR1000", kern("fast"), CAPS["AR1000"], off=1000)
    res.append(score("A1000 + AR1000 pooled, exact vs fast", *arr({**a1, **a2}, {**b1, **b2})))
for y, base in (("Y500", "A500"), ("Y1000", "A1000")):
    if have(y):
        res.append(score(f"{base} yardstick: exact seed s vs exact seed s+10", *arr(*sides(
            base, kern("exact"), y, lambda r: r["seed"] - 10, CAPS[base]))))
wrong = [r for r in rows if r["status"] == "SATISFIABLE" and not r.get("model_ok")]
odd = [r for r in rows if r["status"] not in ("SATISFIABLE", "UNKNOWN") or r["rc"] not in (0, 10, 20)]
nofast = [r for r in rows if r["kernel"] == "fast" and not r["fast_line"]]
for o in res: print(json.dumps(o))
print("rows", len(rows), "wrong models", len(wrong), "odd exits", len(odd), "fast runs without the fast kernel", len(nofast))
json.dump(dict(results=res, rows=len(rows), wrong_models=len(wrong), odd=len(odd), fast_without_kernel=len(nofast)), open("results.json", "w"), indent=1)
