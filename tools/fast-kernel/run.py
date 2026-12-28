"""Run a list of jobs, a few at a time, appending one JSON row per job.
usage: run.py jobs.jsonl rows.jsonl workers
A job: {"arm","n","f","file","seed","kernel":"exact"|"fast","cap"}. Jobs already in rows are skipped."""
import json, sys, os, re, subprocess, time, resource
from concurrent.futures import ThreadPoolExecutor
B = os.environ.get("SPINSAT", "target/release/spinsat")
SET = {"AR1000": [], "Y1000": [], "A500": [], "A1000": [], "B1000": ["--preset", "planted"], "Y500": []}
def key(j): return (j["arm"], j["file"], j["seed"], j["kernel"], j["cap"])
def check(path, model):
    val = {abs(l): l > 0 for l in model}
    for line in open(path):
        if line[0] in "cp": continue
        lits = [int(x) for x in line.split()[:-1]]
        if lits and not any(val.get(abs(l), False) == (l > 0) for l in lits): return False
    return True
def run(j):
    cmd = [B, "-s", str(j["seed"]), "-t", "100000", "--max-steps", str(j["cap"]), *SET[j["arm"]]]
    if j["kernel"] == "fast": cmd.append("--fast-kernel")
    t0 = time.time()
    r = subprocess.run(cmd + [j["file"]], capture_output=True, text=True)
    row = dict(j, wall=round(time.time() - t0, 2), rc=r.returncode)
    m = re.search(r"^s (\w+)", r.stdout, re.M); row["status"] = m[1] if m else "NONE"
    m = re.search(r"c steps: (\d+)", r.stderr); row["steps"] = int(m[1]) if m else None
    row["restarts"] = len(re.findall(r"^c Restart", r.stderr, re.M))
    row["fast_line"] = "c Fast kernel: on" in r.stderr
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
