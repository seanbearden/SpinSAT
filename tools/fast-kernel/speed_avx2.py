"""Steps per CPU second of the step loop alone: the difference between a run
of S2 steps and a run of S1 steps, so start-up and preprocessing cancel.
usage: speed_avx2.py S1 S2 reps file...   (BIN=path of the solver, ARMS=comma list)"""
import subprocess, sys, resource, re, os, statistics as st, json
B = os.environ.get("BIN", "target/release/spinsat")
ARMS = (("exact", [], None), ("exact-avx2", [], {"SPINSAT_KERNEL": "avx2"}), ("exact-scalar", [], {"SPINSAT_KERNEL": "scalar"}),
        ("fast", ["--fast-kernel"], None), ("fast-avx2", ["--fast-kernel"], {"SPINSAT_KERNEL": "avx2"}), ("fast-portable", ["--fast-kernel"], {"SPINSAT_KERNEL": "scalar"}))
def cpu(f, extra, env, cap):
    e = dict(os.environ); e.update(env or {})
    r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
    r = subprocess.run([B, "-s", "1", "-t", "100000", "--max-steps", str(cap), *extra, f], capture_output=True, text=True, env=e)
    r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
    steps = int(re.search(r"c steps: (\d+)", r.stderr)[1])
    return steps, (r1.ru_utime + r1.ru_stime) - (r0.ru_utime + r0.ru_stime)
reps = int(sys.argv[3])
PAIRS = [(int(sys.argv[1]), int(sys.argv[2])), (2000, 12000)]
arms = [a for a in ARMS if os.environ.get("ARMS", "exact,fast").split(",").count(a[0])]
for f in sys.argv[4:]:
    row = {"file": os.path.basename(f)}
    for name, extra, env in arms:
        for s1, s2 in PAIRS:
            rates = []
            for _ in range(reps if s1 >= 20000 else 3 * reps):
                a, ta = cpu(f, extra, env, s1); b, tb = cpu(f, extra, env, s2)
                if b - a < (s2 - s1): rates = None; break   # solved before the cap
                rates.append(round((b - a) / (tb - ta)))
            if rates: break
        row[name] = rates; row[name + "_caps"] = [s1, s2] if rates else None
    print(json.dumps(row), flush=True)
