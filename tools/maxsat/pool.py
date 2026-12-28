"""Run a jobs file three at a time, one job per core (cores 1-3).
usage: pool.py jobs.txt   each line: solver file seconds out.jsonl [extra args]"""
import subprocess, sys, threading, queue, os
HERE = os.path.dirname(os.path.abspath(__file__))
q = queue.Queue()
for line in open(sys.argv[1]):
    if line.strip(): q.put(line.split())
def worker(core):
    while True:
        try: j = q.get_nowait()
        except queue.Empty: return
        subprocess.run([sys.executable, os.path.join(HERE, "run.py"), j[0], j[1], j[2], str(core), j[3]] + j[4:])
ts = [threading.Thread(target=worker, args=(c,)) for c in (1, 2, 3)]
[t.start() for t in ts]; [t.join() for t in ts]
print("POOL DONE", flush=True)
