"""Run a list of jobs, a few at a time, appending one JSON row per job.
usage: run.py jobs.jsonl rows.jsonl workers
A job: {"arm","n","f","file","seed","kernel":"default"|"fast","limit","setting"}; setting "" = current,
else the argument of --finisher-backoff. Jobs already in rows are skipped."""
import json, sys, os, re, subprocess, time
from concurrent.futures import ThreadPoolExecutor
B = "/home/user/scratch/bo/spinsat-bo"
def key(j): return (j["arm"], j["file"], j["seed"], j["kernel"], j["limit"], j["setting"])
def check(path, model):
    val = {abs(l): l > 0 for l in model}
    for line in open(path):
        if line[0] in "cp": continue
        lits = [int(x) for x in line.split()[:-1]]
        if lits and not any(val.get(abs(l), False) == (l > 0) for l in lits): return False
    return True
def run(j):
    cmd = [B, "-s", str(j["seed"]), "-t", str(j["limit"]), "--preset", "planted"]
    if j["kernel"] == "fast": cmd.append("--fast-kernel")
    if j["setting"]: cmd += ["--finisher-backoff", j["setting"]]
    t0 = time.time()
    r = subprocess.run(cmd + [j["file"]], capture_output=True, text=True)
    row = dict(j, wall=round(time.time() - t0, 3), rc=r.returncode)
    m = re.search(r"^s (\w+)", r.stdout, re.M); row["status"] = m[1] if m else "NONE"
    m = re.search(r"c steps: (\d+)", r.stderr); row["steps"] = int(m[1]) if m else None
    m = re.search(r"c finisher: (\d+) handoffs, (\d+) solved, (\d+) iterations, ([\d.]+) s(?:, (\d+) held back)?", r.stderr)
    if m: row.update(handoffs=int(m[1]), fin_solved=int(m[2]), iters=int(m[3]), fin_s=float(m[4]), held=int(m[5]) if m[5] else None)
    row["backoff_line"] = "c Finisher back-off" in r.stderr
    if row["status"] == "SATISFIABLE":
        model = [int(x) for line in r.stdout.splitlines() if line.startswith("v ") for x in line.split()[1:] if x != "0"]
        row["model_ok"] = check(j["file"], model)
    return row
jobs = [json.loads(l) for l in open(sys.argv[1])]
done = set()
if os.path.exists(sys.argv[2]):
    done = {key(json.loads(l)) for l in open(sys.argv[2])}
todo = [j for j in jobs if key(j) not in done]
print(len(todo), "to run,", len(done), "done", flush=True)
out = open(sys.argv[2], "a")
with ThreadPoolExecutor(int(sys.argv[3])) as ex:
    for row in ex.map(run, todo):
        out.write(json.dumps(row) + "\n"); out.flush()
print("FINISHED", flush=True)
