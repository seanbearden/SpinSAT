"""Analysis of the MaxSAT test exactly as PLAN.md fixes it.

usage: analyze.py [runs_dir]      (default: runs/ beside this script)

Reads test.jsonl (and follow.jsonl, tune.jsonl when present) and prints every table of docs/maxsat.md:
integrity checks, mean scores, the pass mark with its paired bootstrap interval, the set C and D tables,
the tuning round and the exploratory 200 s follow-up. Needs numpy and pandas.
"""
import json
import os
import re
import sys

import numpy as np
import pandas as pd

HERE = os.path.dirname(os.path.abspath(__file__))
RES = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "runs")
SOLVERS = ["spinsat0", "spinsat1", "nuwls", "cpsat"]
SETS = ["A", "B", "C", "D", "all"]
pd.set_option("display.width", 250)
pd.set_option("display.max_columns", 30)


def load(name):
    with open(os.path.join(RES, name)) as fh:
        return pd.DataFrame([json.loads(line) for line in fh if line.strip()])


def planted_costs(files):
    """Planted optimum of each set D file: runs/planted.json, else the comment line gen.py writes."""
    path = os.path.join(RES, "planted.json")
    if os.path.exists(path):
        return json.load(open(path))
    out = {}
    for f in files:
        with open(os.path.join(HERE, "files", f)) as fh:
            for line in fh:
                if not line.startswith("c"):
                    break
                m = re.search(r"planted_cost=(\d+)", line)
                if m:
                    out[f] = int(m.group(1))
    return out


def cost_table(df):
    d = df[df.solver.isin(SOLVERS)]
    assert d.groupby(["solver", "file"]).size().max() == 1, "a file ran twice"
    files = sorted(d.file.unique())
    return d.pivot_table(index="file", columns="solver", values="cost", aggfunc="first").reindex(index=files, columns=SOLVERS)


def best_known(cost, df, planted, extra=None):
    rc = df[df.solver == "rc2"]
    opt = {r.file: r.cost for r in rc.itertuples() if r.status == "OPTIMUM FOUND" and pd.notna(r.cost)}
    best = {}
    for f in cost.index:
        c = [v for v in cost.loc[f].values if pd.notna(v)]
        if extra is not None and f in extra.index and pd.notna(extra[f]):
            c.append(extra[f])
        if f in opt:
            assert not c or min(c) >= opt[f], ("cost below a proven optimum", f)
            c.append(opt[f])
        if f in planted:
            assert not c or min(c) >= planted[f], ("cost below the planted optimum", f)
            c.append(planted[f])
        best[f] = min(c) if c else np.nan
    return pd.Series(best), opt


def scores(cost, best):
    sc = cost.apply(lambda col: (1 + best) / (1 + col)).fillna(0.0)
    sc[best.isna()] = np.nan  # no solver found a feasible assignment: the file says nothing
    return sc


def boot(diff, rng, n=10000):
    means = diff[rng.integers(0, len(diff), size=(n, len(diff)))].mean(axis=1)
    return np.percentile(means, [2.5, 97.5])


def by_set(frame, s):
    return frame if s == "all" else frame[frame.index.str.startswith(s)]


def main():
    df = load("test.jsonl")
    print(f"{len(df)} runs, {df.file.nunique()} files, by solver {df.solver.value_counts().to_dict()}")
    print("longest wall clock by solver:", df.groupby("solver").wall.max().round(2).to_dict())
    cost = cost_table(df)
    planted = planted_costs([f for f in cost.index if f.startswith("D")])
    best, opt = best_known(cost, df, planted)
    sc = scores(cost, best)
    scored = sc.dropna()

    d = df[df.solver.isin(SOLVERS)]
    chk = d[d.checked == True]  # noqa: E712
    bad = chk[chk.agrees == False]  # noqa: E712
    print(f"\nintegrity: {len(chk)} runs printed an assignment; recount differs from the last reported cost on {len(bad)}:")
    print(bad[["solver", "file", "reported", "cost"]].to_string(index=False))
    print("runs with no feasible assignment:", d[d.cost.isna()].groupby("solver").size().to_dict())
    print("files where no solver was feasible:", list(best.index[best.isna()]))
    print("RC2 proven optima:", opt)

    print("\nmean score")
    rows = []
    for s in SETS:
        sub = by_set(scored, s)
        rows.append(dict(set=s, files=len(sub), **sub[SOLVERS].mean().round(4).to_dict()))
    print(pd.DataFrame(rows).to_string(index=False))

    print("\npass mark M1: SpinSAT minus the best reference solver of the set, paired bootstrap 95% interval")
    rng = np.random.default_rng(20261228)
    rows = []
    for s in SETS:
        sub = by_set(scored, s)
        ref = "nuwls" if sub.nuwls.mean() >= sub.cpsat.mean() else "cpsat"
        for sp in ["spinsat1", "spinsat0"]:
            diff = (sub[sp] - sub[ref]).values
            lo, hi = boot(diff, rng)
            rows.append(dict(set=s, n=len(diff), solver=sp, ref=ref, diff=round(diff.mean(), 4), lo=round(lo, 4), hi=round(hi, 4),
                             competes=bool(hi >= -0.01), better=int((diff > 0).sum()), equal=int((diff == 0).sum()),
                             worse=int((diff < 0).sum())))
    print(pd.DataFrame(rows).to_string(index=False))
    print("files at the best known cost:", {s: int((cost[s] == best).sum()) for s in SOLVERS}, "of", len(scored))

    print("\nS1 minus CP-SAT (descriptive, not the mark)")
    rng = np.random.default_rng(7)
    for s in SETS:
        sub = by_set(scored, s)
        diff = (sub.spinsat1 - sub.cpsat).values
        lo, hi = boot(diff, rng)
        print(s, len(diff), round(diff.mean(), 4), round(lo, 4), round(hi, 4),
              "better/equal/worse", int((diff > 0).sum()), int((diff == 0).sum()), int((diff < 0).sum()))

    ratio = cost.div(best, axis=0)
    print("\nmedian cost / best known over feasible runs (feasible runs of files)")
    for s in "ABCD":
        sub = by_set(ratio, s)
        print(s, {k: (round(float(sub[k].median()), 3), int(sub[k].notna().sum()), len(sub)) for k in SOLVERS})
    a = by_set(scored, "A").copy()
    a["family"] = a.index.str.extract(r"A-(\w+)-")[0].values
    print("\nset A mean score by family")
    print(a.groupby("family")[SOLVERS].mean().round(4).assign(files=a.groupby("family").size()))

    c = d[d.file.str.startswith("C")].copy()
    c["N"] = c.file.str.extract(r"n(\d+)-")[0].astype(int)
    c["pct_false"] = 100 * c.cost / c.nclauses
    print("\nset C: % false clauses after 20 s and runs at or under 1.5% (mark M2)")
    print(c.groupby(["N", "solver"]).agg(mean_pct=("pct_false", "mean"), min_pct=("pct_false", "min"), max_pct=("pct_false", "max"),
                                         reached=("t_1p5", lambda x: int(x.notna().sum())), first_t=("t_1p5", "min"),
                                         last_t=("t_1p5", "max")).round(3).to_string())

    dd = d[d.file.str.startswith("D")].copy()
    dd["ratio"] = dd.cost / dd.file.map(planted)
    dd["group"] = dd.file.str.extract(r"(n\d+-d[\d.]+)")[0]
    print("\nset D: cost over the planted optimum")
    print(dd.groupby(["group", "solver"]).agg(mean_ratio=("ratio", "mean"), at_optimum=("ratio", lambda x: int((x == 1).sum())),
                                              files=("file", "size")).round(4).to_string())

    b = d[d.file.str.startswith("B") & d.solver.isin(["spinsat0", "spinsat1"]) & d.cost.notna()]
    print("\nset B: SpinSAT's feasible runs, number of costs printed:", b.full_trace_len.tolist())

    if os.path.exists(os.path.join(RES, "tune.jsonl")):
        tu = load("tune.jsonl")
        tu["setting"] = tu.extra.map(" ".join)
        pv = tu.pivot_table(index="file", columns="setting", values="cost", aggfunc="first").reindex(sorted(tu.file.unique()))
        bt = pv.min(axis=1)
        print(f"\ntuning round: {len(tu)} runs on {len(pv)} practice files, mean score (a file nobody solved counts 0)")
        print(pv.apply(lambda col: (1 + bt) / (1 + col)).fillna(0.0).mean().sort_values(ascending=False).round(3).to_string())

    if os.path.exists(os.path.join(RES, "follow.jsonl")):
        fo = load("follow.jsonl")
        assert fo.groupby("file").size().max() == 1
        f200 = fo.set_index("file").cost
        best2, _ = best_known(cost, df, planted, extra=f200)
        sc2 = scores(cost, best2)
        s200 = ((1 + best2) / (1 + f200.reindex(cost.index))).where(f200.reindex(cost.index).notna(), 0.0)
        ran = cost.index.isin(f200.index)
        s200[~ran] = sc2.spinsat1[~ran]  # files S1 did not lose keep their 20 s run
        s200[best2.isna()] = np.nan
        print(f"\nfollow-up (exploratory): S1 with 200 s on {len(fo)} files it lost; references keep their 20 s runs")
        print("longest wall clock:", fo.wall.max(), "; runs with no feasible assignment:", int(fo.cost.isna().sum()))
        print("best known lowered by the 200 s runs on", int((best2 < best).sum()), "files")
        rng = np.random.default_rng(20261229)
        rows = []
        for s in SETS:
            idx = by_set(sc2.dropna(), s).index
            diff = (s200[idx] - sc2.nuwls[idx]).values
            lo, hi = boot(diff, rng)
            rows.append(dict(set=s, files=len(idx), s1_20s=round(sc2.spinsat1[idx].mean(), 4), s1_200s=round(s200[idx].mean(), 4),
                             nuwls_20s=round(sc2.nuwls[idx].mean(), 4), diff=round(diff.mean(), 4), lo=round(lo, 4), hi=round(hi, 4),
                             better=int((diff > 0).sum()), equal=int((diff == 0).sum()), worse=int((diff < 0).sum())))
        print(pd.DataFrame(rows).to_string(index=False))
        fc = fo[fo.file.str.startswith("C")].copy()
        fc["N"] = fc.file.str.extract(r"n(\d+)-")[0].astype(int)
        fc["pct_false"] = 100 * fc.cost / fc.nclauses
        print("set C at 200 s:")
        print(fc.groupby("N").agg(mean_pct=("pct_false", "mean"), reached=("t_1p5", lambda x: int(x.notna().sum())),
                                  first_t=("t_1p5", "min")).round(3).to_string())
        fb = fo[fo.file.str.startswith("B")]
        print("set B at 200 s: feasible on", int(fb.cost.notna().sum()), "of", len(fb), "files run")
        fd = fo[fo.file.str.startswith("D")].copy()
        fd["ratio"] = fd.cost / fd.file.map(planted)
        fd["group"] = fd.file.str.extract(r"(n\d+-d[\d.]+)")[0]
        print("set D at 200 s, cost over the planted optimum:")
        print(fd.groupby("group").ratio.mean().round(4).to_string())
        gain = (f200 / cost.spinsat1.reindex(f200.index)).dropna()
        print("cost at 200 s over cost at 20 s, files feasible at both: median", round(float(gain.median()), 3),
              "min", round(float(gain.min()), 3), "max", round(float(gain.max()), 3), "n", len(gain))


if __name__ == "__main__":
    main()
