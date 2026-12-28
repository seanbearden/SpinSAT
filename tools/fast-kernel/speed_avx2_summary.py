"""Summarize sp3-style timing rows. usage: sp_sum.py rows.jsonl [rows2.jsonl ...]"""
import json, re, sys, statistics as st, collections
files=collections.defaultdict(lambda: collections.defaultdict(list))
for path in sys.argv[1:]:
    for l in open(path):
        r=json.loads(l)
        for k,v in r.items():
            if isinstance(v,list) and not k.endswith("_caps") and v: files[r["file"]][k]+=v
arms=[a for a in ["exact","exact-avx2","fast","fast-avx2","fast-portable"] if any(a in f for f in files.values())]
size=lambda f:int(re.search(r"-n(\d+)-",f)[1])
out={}
print("| size | "+" | ".join(arms)+" |")
for n in sorted({size(f) for f in files}):
    fs=[f for f in files if size(f)==n]; cells=[]
    for a in arms:
        v=[x for f in fs for x in files[f][a]]; cells.append("%s (%s to %s)"%(format(round(st.median(v)),","),format(min(v),","),format(max(v),",")))
    print(f"| {n:,} | "+" | ".join(cells)+" |")
def ratio(a,b,fs=None):
    g=[st.median(files[f][a])/st.median(files[f][b]) for f in (fs or files) if files[f][a] and files[f][b]]
    return st.median(g),min(g),max(g)
for a,b in [("fast-avx2","exact-avx2"),("fast-avx2","fast"),("fast","exact"),("fast-avx2","exact"),("exact-avx2","exact"),("fast-portable","exact-avx2")]:
    if a in arms and b in arms:
        print(f"{a} / {b}: median %.2f (%.2f to %.2f)"%ratio(a,b), " by size:", {n:"%.2f (%.2f-%.2f)"%ratio(a,b,[f for f in files if size(f)==n]) for n in sorted({size(f) for f in files})})
sp=sorted(abs(x/st.median(v)-1) for f in files.values() for a,v in f.items() for x in v)
print("single run vs its file-arm median: median %.3f, 90th pct %.3f, max %.2f; n=%d"%(st.median(sp),sp[int(.9*len(sp))],sp[-1],len(sp)))
