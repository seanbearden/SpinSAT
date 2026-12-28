"""Per run under --preset planted: every handoff's step and violated count, and whether the finisher solved.
usage: hand.py out.jsonl workers"""
import subprocess, os, json, sys, re, time
from concurrent.futures import ThreadPoolExecutor
B="/home/user/scratch/fk/spinsat-log"
def run(job):
    f,s=job
    t=time.time()
    r=subprocess.run([B,"-s",str(s),"-t","100000","--max-steps","250000","--preset","planted","--fast-kernel",f"cnf/test-n1000-f{f:03d}.cnf"],capture_output=True,text=True,env=dict(os.environ,SPINSAT_HANDOFF_LOG="1"))
    H=[l.split() for l in r.stderr.splitlines() if l.startswith("HANDOFF")]
    ham=[sum(a!=b for a,b in zip(H[i][4],H[i-1][4])) for i in range(1,len(H))]
    fin=re.search(r"c finisher: (\d+) handoffs, (\d+) solved, (\d+) iterations, ([\d.]+) s",r.stderr)
    return dict(f=f,seed=s,status=re.search(r"^s (\w+)",r.stdout,re.M)[1],steps=int(re.search(r"c steps: (\d+)",r.stderr)[1]),wall=round(time.time()-t,2),
                handoffs=int(fin[1]),fin_solved=int(fin[2]),iters=int(fin[3]),fin_s=float(fin[4]),
                hstep=[int(h[1]) for h in H],hu=[int(h[2]) for h in H],ham=ham)
jobs=[(f,s) for f in range(50) for s in (1,2,3)]
with ThreadPoolExecutor(int(sys.argv[2])) as ex, open(sys.argv[1],"w") as o:
    for row in ex.map(run,jobs): o.write(json.dumps(row)+"\n"); o.flush()
print("FINISHED")
