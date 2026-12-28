import json, collections
R=[json.loads(l) for l in open("pilot.rows.jsonl")]
nf=len({r["f"] for r in R if r["setting"]=="128,2048,1000"})
R=[r for r in R if r["f"]<nf]
d=collections.defaultdict(list)
for r in R: d[r["setting"]].append(r)
print(nf,"complete formulas")
for s,rs in d.items():
    sol=sum(r["status"]=="SATISFIABLE" for r in rs)
    par=sum(r["wall"] if r["status"]=="SATISFIABLE" else 40 for r in rs)/len(rs)
    un=[r for r in rs if r["status"]!="SATISFIABLE"]
    print(f"{s or 'current':16s} solved={sol:3d} PAR2={par:6.2f} fin share={sum(r.get('fin_s',0) for r in rs)/sum(r['wall'] for r in rs):.0%} unsolved: fin share={sum(r.get('fin_s',0) for r in un)/max(1e-9,sum(r['wall'] for r in un)):.0%} steps={sum(r['steps'] or 0 for r in un)/max(1,len(un)):9.0f} handoffs/run={sum(r.get('handoffs',0) for r in rs)/len(rs):6.0f} held={sum(r.get('held') or 0 for r in rs)/len(rs):6.0f} bad={sum(r.get('model_ok')==False for r in rs)}")
