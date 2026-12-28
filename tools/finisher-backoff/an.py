"""Score the confirming test of PLAN.md. usage: an.py test.rows.jsonl <chosen setting>
Per arm: PR = PAR-2(back-off) / PAR-2(current) and D = solved fraction(back-off) - solved fraction(current),
90% intervals from a bootstrap over formulas (10,000 resamples, seed 20261228)."""
import json, sys, collections, random
rows = [json.loads(l) for l in open(sys.argv[1])]
chosen = sys.argv[2]
arms = collections.defaultdict(lambda: collections.defaultdict(dict))  # arm -> formula -> (seed, setting) -> row
for r in rows: arms[r["arm"]][r["f"]][(r["seed"], r["setting"])] = r
def par2(r): return r["wall"] if r["status"] == "SATISFIABLE" else 2 * r["limit"]
def stats(forms):
    p = {"": 0.0, chosen: 0.0}; s = {"": 0, chosen: 0}; n = 0
    for fm in forms:
        for (seed, setting), r in fm.items():
            p[setting] += par2(r); s[setting] += r["status"] == "SATISFIABLE"
            n += setting == ""
    return p[chosen] / p[""], (s[chosen] - s[""]) / n, s[""], s[chosen], n, p[""] / n, p[chosen] / n
out = {}
bad = sum(r.get("model_ok") is False for r in rows); models = sum(r["status"] == "SATISFIABLE" for r in rows)
print(f"{len(rows)} rows, {models} models, {bad} wrong")
for arm in sorted(arms):
    forms = list(arms[arm].values())
    assert all(len(fm) % 2 == 0 for fm in forms), "unpaired rows"
    pr, d, s0, s1, n, p0, p1 = stats(forms)
    rng = random.Random(20261228); B = []
    for _ in range(10000):
        b = stats([forms[rng.randrange(len(forms))] for _ in forms]); B.append((b[0], b[1]))
    q = lambda k, a: sorted(x[k] for x in B)[int(a * len(B))]
    lo, hi = q(0, .05), q(0, .95)
    verdict = "BETTER" if hi < 1 else "WORSE" if lo > 1 else "UNDECIDED"
    # paired wins among pairs where exactly one solved
    gain = sum(1 for fm in forms for (seed, st), r in fm.items() if st == chosen and r["status"] == "SATISFIABLE" and fm[(seed, "")]["status"] != "SATISFIABLE")
    loss = sum(1 for fm in forms for (seed, st), r in fm.items() if st == "" and r["status"] == "SATISFIABLE" and fm[(seed, chosen)]["status"] != "SATISFIABLE")
    fin = {st: sum(r.get("fin_s", 0) for fm in forms for (seed, s2), r in fm.items() if s2 == st) / sum(r["wall"] for fm in forms for (seed, s2), r in fm.items() if s2 == st) for st in ("", chosen)}
    steps = {st: sum(r["steps"] or 0 for fm in forms for (seed, s2), r in fm.items() if s2 == st) / n for st in ("", chosen)}
    print(f"{arm}: pairs {n}, solved current {s0} back-off {s1} (gained {gain}, lost {loss}); PAR-2 {p0:.2f} -> {p1:.2f} s; "
          f"PR {pr:.3f} [{lo:.3f}, {hi:.3f}]; D {d:+.3f} [{q(1,.05):+.3f}, {q(1,.95):+.3f}]; {verdict}; "
          f"finisher share of wall {fin['']:.0%} -> {fin[chosen]:.0%}; mean steps {steps['']:.0f} -> {steps[chosen]:.0f}")
    out[arm] = dict(pairs=n, solved_current=s0, solved_backoff=s1, gained=gain, lost=loss, par2_current=p0, par2_backoff=p1, PR=pr, PR_ci=[lo, hi],
                    D=d, D_ci=[q(1, .05), q(1, .95)], verdict=verdict, finisher_share=fin, mean_steps=steps)
better = sum(v["verdict"] == "BETTER" for v in out.values()); worse = sum(v["verdict"] == "WORSE" for v in out.values())
out["overall"] = "HELPS" if better >= 2 and worse == 0 else "NOT SHOWN"
print("Overall:", out["overall"])
json.dump(out, open("results.json", "w"), indent=1)
# Secondary outcome (Addendum 1): PR pooled over the arms, bootstrap over the 100 formulas
# (an N=1000 formula's fast-kernel and default-kernel runs are resampled together).
groups = collections.defaultdict(list)
for arm in arms:
    for f, fm in arms[arm].items(): groups[(1000 if arm.startswith("C1000") else 1600, f)].append(fm)
G = list(groups.values())
def pooled(gs):
    p0 = p1 = 0.0
    for g in gs:
        for fm in g:
            for (seed, setting), r in fm.items():
                if setting == "": p0 += par2(r)
                else: p1 += par2(r)
    return p1 / p0
rng = random.Random(20261228); B = sorted(pooled([G[rng.randrange(len(G))] for _ in G]) for _ in range(10000))
out["pooled_PR"] = pooled(G); out["pooled_PR_ci"] = [B[500], B[9500]]
print(f"Pooled over the arms ({len(G)} formulas): PR {out['pooled_PR']:.3f} [{B[500]:.3f}, {B[9500]:.3f}]")
json.dump(out, open("results.json", "w"), indent=1)
