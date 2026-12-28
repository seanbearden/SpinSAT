import sys,subprocess,glob,re,resource,statistics as st
fs=sorted(glob.glob('benchmarks/submission/spinsat-*.cnf'))[:20:4]
bs=sys.argv[1:3]  # old and new binary
def run(b,f,m):
    a=resource.getrusage(resource.RUSAGE_CHILDREN); p=subprocess.run([b,f,'-s','1','-t','600','--max-steps','20000','--no-restart','-m',m],capture_output=True,text=True); e=resource.getrusage(resource.RUSAGE_CHILDREN)
    return e.ru_utime-a.ru_utime,p.stdout,re.findall(r'c (?:steps|peak_xl_max|final_dt|integration_time): .*',p.stderr)
for m in('euler','strang','rk4','bs3','trapezoid'):
  out=[];same=0;n=0
  for f in fs:
    T=[[],[]]
    for t in range(5):
        r=[run(b,f,m) for b in (bs if t%2 else bs[::-1])]
        if t%2==0: r=r[::-1]
        for i in(0,1): T[i].append(r[i][0])
        same+=r[0][1:]==r[1][1:]; n+=1
    out.append(min(T[0])/min(T[1]))
  print(m,'same',same,'of',n,'main/new cpu (best of 5 each), by file 500..2000:',['%.2f'%x for x in out],r[1][2],flush=True)
