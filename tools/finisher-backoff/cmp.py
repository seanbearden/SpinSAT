"""Old and new local search on the same runs: same handoffs, iterations, steps and answer; time of the finisher.
usage: cmp.py out.jsonl"""
import json, subprocess, re, sys
H=[json.loads(l) for l in open("/home/user/scratch/fk/hand.jsonl")]
H.sort(key=lambda r:-r["handoffs"])
pick=H[:5]+[r for r in H if r["status"]=="SATISFIABLE" and r["handoffs"]>20][:5]
out=open(sys.argv[1],"w")
for r in pick:
    row=dict(f=r["f"],seed=r["seed"])
    for name in ("before","after","before","after"):
        p=subprocess.run([f"./spinsat-{name}","-s",str(r["seed"]),"-t","100000","--max-steps","30000","--preset","planted","--fast-kernel",f"/home/user/scratch/fk/cnf/test-n1000-f{r['f']:03d}.cnf"],capture_output=True,text=True)
        m=re.search(r"c finisher: (\d+) handoffs, (\d+) solved, (\d+) iterations, ([\d.]+) s",p.stderr)
        key=(int(m[1]),int(m[2]),int(m[3]),int(re.search(r"c steps: (\d+)",p.stderr)[1]),hash(p.stdout))
        row.setdefault(name,[]).append(float(m[4])); row.setdefault("key_"+name,key)
        assert row["key_"+name]==key
    row["same"]=row["key_before"]==row["key_after"]; row["handoffs"]=row["key_after"][0]; row["iters"]=row["key_after"][2]; row["solved"]=row["key_after"][1]
    del row["key_before"], row["key_after"]
    out.write(json.dumps(row)+"\n"); out.flush(); print(row,flush=True)
