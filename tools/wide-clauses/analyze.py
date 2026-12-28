import json, sys, numpy as np
from collections import defaultdict

R = [json.loads(l) for l in open(sys.argv[1])]
print(
    "bad",
    [
        r
        for r in R
        if r["valid"] is False
        or r["status"] not in ("s SATISFIABLE", "s UNKNOWN", None)
    ][:5],
)
print("rc", {(r["solver"], r["rc"]) for r in R})
D = defaultdict(list)
for r in R:
    D[r["puzzle"], r["solver"]].append(
        r["time"] if r["valid"] and r["time"] <= 30.5 else 60
    )
P = sorted({p for p, _ in D})
S = ["default", "default+fin", "equations", "wide", "kissat", "probsat"]
for p in P:
    print(
        f"{p:18}",
        *[f"{sum(t < 60 for t in D[p, s])}/3 {np.mean(D[p, s]):6.1f}" for s in S],
        sep=" | ",
    )
for f in ["vdw", "rand_5", "rand_7", "rand", "nae", ""]:
    Q = [p for p in P if p.startswith(f)]
    n = 3 * len(Q)
    print(
        f or "ALL",
        n,
        {
            s: (
                sum(t < 60 for p in Q for t in D[p, s]),
                round(float(np.mean([D[p, s] for p in Q])), 1),
            )
            for s in S
        },
    )
    rng = np.random.default_rng(1)
    for a, b in [("wide", x) for x in S if x != "wide"]:
        d = np.array([np.mean(D[p, a]) - np.mean(D[p, b]) for p in Q])
        B = d[rng.integers(0, len(d), (10000, len(d)))].mean(1)
        print(
            "  ", a, "-", b, round(d.mean(), 1), np.percentile(B, [2.5, 97.5]).round(1)
        )
