"""Classify the never-solving runs that sat_trap_search.py found on small satisfiable formulas.

For each unsolved run in sat_trap_search.jsonl: rerun it 300k steps with the same step rule and
look at the next 4 states (fixed v, fixed v = 0, period 2 between box corners, moving); rerun it
with fixed steps 2^-10 and 2^-13 (2M steps) to see whether the ODE itself solves; and, for the
formulas whose run starts exactly at v = 0, let memory grow on that invariant set, then perturb v
by 1e-6, 1e-9, 1e-12 and see whether the run escapes and solves.
Usage: python sat_trap_classify.py sat_trap_search.jsonl sat_trap_classify.json
"""
import collections
import json
import sys
import zlib

import numpy as np

import sat_trap_search as sts


def start_state(tag, sub, start):
    _, n, idx, q, _ = ALL[(tag, tuple(sub))]
    idx = idx.astype(np.int64)
    rng = np.random.default_rng(zlib.crc32(repr((tag, tuple(sub))).encode()))
    v, xs, xl = [a.copy() for a in sts.starts(rng, n, len(idx), q, idx)[start]]
    return n, idx, q, v, xs, xl


def classify(idx, q, n, v, xs, xl, fdt):
    vs = [v.copy()]
    for _ in range(4):
        sts.run(idx, q, n, v, xs, xl, 1e4 * len(idx), 1, fdt)
        vs.append(v.copy())
    if all(np.allclose(vs[0], x) for x in vs):
        return "fixed v=0" if np.allclose(vs[0], 0) else "fixed v"
    if np.allclose(vs[0], vs[2]) and np.allclose(vs[1], vs[3]):
        return "period-2 corners" if np.all(np.abs(vs[0]) == 1) else "period-2"
    return "moving"


ALL = {(f[0], tuple(f[4])): f for f in sts.formulas()}

if __name__ == "__main__":
    rows = [json.loads(line) for line in open(sys.argv[1])]
    fs = [r for r in rows if r.get("kind") != "lp"]
    lp = [r["val"] for r in rows if r.get("kind") == "lp"]
    out = dict(formulas=len(fs), runs=sum(r["runs"] for r in fs),
               formulas_with_unsolved=sum(1 for r in fs if r["unsolved"]),
               lp_count=len(lp), lp_min=min(lp), lp_max=max(lp),
               lp_above_delta=sum(v > sts.DE for v in lp),
               classes={}, small_dt={}, cases=[])
    cls = collections.Counter()
    small = collections.Counter()
    sym = set()
    for r in fs:
        for u in r["unsolved"]:
            n, idx, q, v, xs, xl = start_state(r["tag"], r["sub"], u["start"])
            k, _, _ = sts.run(idx, q, n, v, xs, xl, 1e4 * len(idx), 300_000, u["fixed_dt"])
            c = classify(idx, q, n, v, xs, xl, u["fixed_dt"]) if k < 0 else "solved"
            cls[f"start {u['start']}, dt {'adaptive' if u['fixed_dt'] == 0 else '2^-7'}: {c}"] += 1
            solved_small = {}
            for d in (2.0 ** -10, 2.0 ** -13):
                n, idx, q, v, xs, xl = start_state(r["tag"], r["sub"], u["start"])
                k2, t2, _ = sts.run(idx, q, n, v, xs, xl, 1e4 * len(idx), 2_000_000, d)
                solved_small[str(d)] = bool(k2 >= 0)
                small[f"{c} | dt {d}: {'solved' if k2 >= 0 else 'unsolved'}"] += 1
            out["cases"].append(dict(tag=r["tag"], sub=r["sub"], start=u["start"],
                                     fixed_dt=u["fixed_dt"], end=c, small_dt_solved=solved_small))
            if u["start"] == 26:  # v = 0 exactly
                sym.add((r["tag"], tuple(r["sub"])))
    out["classes"] = dict(cls)
    out["small_dt"] = dict(small)
    rng = np.random.default_rng(11)
    pert = collections.Counter()
    tmax = 0.0
    for tag, sub in sorted(sym):
        _, n, idx, q, _ = ALL[(tag, sub)]
        idx = idx.astype(np.int64)
        m = len(idx)
        v = np.zeros(n)
        xs = np.ones(m)
        xl = np.ones(m)
        sts.run(idx, q, n, v, xs, xl, 1e12, 400_000, 2.0 ** -10)
        for eps in (1e-6, 1e-9, 1e-12):
            for _ in range(5):
                vv = v + rng.uniform(-eps, eps, n)
                if (np.min(0.5 * (1 - q * vv[idx]), axis=1) < 0.5).all():
                    pert["perturbed point already a solution"] += 1
                    continue
                k, t, _ = sts.run(idx, q, n, vv, xs.copy(), xl.copy(), 1e12, 4_000_000, 2.0 ** -10)
                pert[f"eps {eps}: {'solved' if k >= 0 else 'unsolved'}"] += 1
                if k >= 0:
                    tmax = max(tmax, t)
    out["symmetric_v0_formulas"] = len(sym)
    out["perturbation"] = dict(pert)
    out["perturbation_max_time_to_solve"] = tmax
    out["max_xl_on_invariant_set_before_perturbing"] = float(xl.max()) if sym else None
    json.dump(out, open(sys.argv[2], "w"), indent=1)
    print(json.dumps({k: v for k, v in out.items() if k != "cases"}, indent=1))
