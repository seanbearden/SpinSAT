"""One timed run: launch a solver pinned to a core, stamp every improvement, recount the
cost of the final assignment, append a JSON line.
usage: run.py solver file.wcnf seconds core out.jsonl [extra spinsat args...]"""
import json, os, signal, subprocess, sys, threading, time

HERE = os.path.dirname(os.path.abspath(__file__))
# The test ran with a frozen copy of target/release/spinsat and NuWLS built from its authors' source.
SPINSAT = os.environ.get("SPINSAT", os.path.join(HERE, "../../target/release/spinsat"))
NUWLS = os.environ.get("NUWLS", os.path.join(HERE, "ref/NuWLS/NuWLS-source-code/nuwls"))

def load(path):
    top, clauses = None, []
    for line in open(path):
        if line[0] == "c": continue
        t = line.split()
        if not t: continue
        if t[0] == "p":
            nv = int(t[2]); top = int(t[4]) if len(t) > 4 else None; continue
        w = int(t[0])
        clauses.append((None if (top is not None and w >= top) else w, [int(x) for x in t[1:-1]]))
    return nv, clauses

def cost(clauses, bits):
    hard = soft = 0
    for w, lits in clauses:
        if not any((bits[abs(l) - 1] == "1") == (l > 0) for l in lits):
            if w is None: hard += 1
            else: soft += w
    return hard, soft

def main():
    solver, path, limit, core, out = sys.argv[1], sys.argv[2], float(sys.argv[3]), sys.argv[4], sys.argv[5]
    extra = sys.argv[6:]
    if solver.startswith("spinsat"):
        cmd = [SPINSAT, "--maxsat", "-t", str(limit - 0.3), path] + extra
    elif solver == "nuwls":
        cmd = [NUWLS, path, "1"]
    elif solver == "cpsat":
        cmd = [sys.executable, os.path.join(HERE, "cpsat_run.py"), path, str(limit)]
    elif solver == "rc2":
        cmd = [sys.executable, os.path.join(HERE, "rc2_run.py"), path]
    cmd = ["taskset", "-c", core] + cmd
    t0 = time.time()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    trace, vline, status = [], None, None
    def reader():
        nonlocal vline, status
        for line in p.stdout:
            if line.startswith("o "):
                try: trace.append((round(time.time() - t0, 3), int(line.split()[1])))
                except ValueError: pass
            elif line.startswith("v "): vline = line[2:].strip()
            elif line.startswith("s "): status = line[2:].strip()
    th = threading.Thread(target=reader); th.start()
    try:
        p.wait(timeout=limit)
    except subprocess.TimeoutExpired:
        p.send_signal(signal.SIGTERM)
        try: p.wait(timeout=5)
        except subprocess.TimeoutExpired: p.kill(); p.wait()
    th.join()
    wall = time.time() - t0
    nv, clauses = load(path)
    rec = dict(solver=solver, file=os.path.basename(path), limit=limit, wall=round(wall, 2), extra=extra,
               status=status, trace=trace[-200:], first=trace[0] if trace else None,
               reported=trace[-1][1] if trace else None, cost=None, hard_false=None, checked=False)
    if vline is not None:
        bits = vline.replace(" ", "")
        bits = bits.ljust(nv, "0")
        if set(bits) <= {"0", "1"}:
            h, s = cost(clauses, bits)
            rec.update(hard_false=h, cost=s if h == 0 else None, checked=True,
                       agrees=(rec["reported"] == s) if trace else None)
    rec["full_trace_len"] = len(trace)
    rec["nclauses"] = len(clauses)
    # first time at or under 1.5% false soft clauses (unweighted sets)
    thr = 0.015 * sum(1 for w, _ in clauses if w is not None)
    rec["t_1p5"] = next((t for t, c in trace if c <= thr), None)
    with open(out, "a") as f: f.write(json.dumps(rec) + "\n")
    print(solver, os.path.basename(path), rec["cost"], rec["reported"], rec["hard_false"], rec["t_1p5"], round(wall, 1), " ".join(extra), flush=True)

main()
