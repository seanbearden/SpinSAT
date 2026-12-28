"""Old against new default kernel, whole solver runs, alternating. One JSON line per pair."""
import subprocess,resource,re,json,glob,sys,os
# whole_runs.py <rows.jsonl> <repeats> <folder with spinsat_old, spinsat_new and gen.py's formulas in cnf/>
OUT=sys.argv[1]; REPS=int(sys.argv[2]); D=sys.argv[3].rstrip('/')+'/'
subs=sorted(glob.glob('benchmarks/submission/*.cnf'))
uni=[f'{D}cnf/uniform-n{n}-s{s}.cnf' for n in (3000,5000,8000,20000,50000) for s in (21,22)]
def run(b,kern,f,steps):
    env=dict(os.environ,SPINSAT_KERNEL=kern)
    r0=resource.getrusage(resource.RUSAGE_CHILDREN)
    r=subprocess.run([D+'spinsat_'+b,'-s','1','-t','3000','--max-steps',str(steps),f],capture_output=True,text=True,env=env)
    r1=resource.getrusage(resource.RUSAGE_CHILDREN)
    o=r.stdout+r.stderr
    keep=[l for l in o.splitlines() if not re.search(r'(?<!integration_)time|finisher:|Kernel:|Memory|[Ss]peed|/s\b|elapsed',l)]
    return r1.ru_utime-r0.ru_utime,int(re.search(r'c steps: (\d+)',o).group(1)),keep
def steps_for(f):
    m=int([l for l in open(f) if l.startswith('p cnf')][0].split()[3])
    return max(50,int(0.05e9/m)),max(250,int(0.35e9/m))
done=set()
if os.path.exists(OUT):
    done={(r['rep'],r['kernel'],r['file']) for r in map(json.loads,open(OUT))}
with open(OUT,'a') as out:
    for rep in range(REPS):
        for f in subs+uni:
            name=os.path.basename(f); a,b=steps_for(f)
            # a run that ends before b steps was solved: use a tenth of that instead
            _,s,_=run('new','avx512',f,b)
            if s<b: a,b=max(1,s//10),s-1
            for kern in ('avx512','avx2'):
                if (rep,kern,name) in done: continue
                row={'rep':rep,'kernel':kern,'file':name,'a':a,'b':b}
                order=('old','new') if rep%2==0 else ('new','old')
                keeps={}
                for w in order:
                    ca,sa,_=run(w,kern,f,a); cb,sb,k=run(w,kern,f,b); keeps[w]=k
                    row[w]=(sb-sa)/(cb-ca) if cb>ca else None
                row['same_output']=keeps['old']==keeps['new']; row['lines']=len(keeps['old'])
                out.write(json.dumps(row)+'\n'); out.flush()
