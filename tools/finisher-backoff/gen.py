"""Write the planted formulas of PLAN.md. usage: gen.py pilot|test"""
import sys, os
sys.path.insert(0, "/home/user/SpinSAT/scripts")
from gen_benchmarks import gen_planted_3sat, write_cnf
which = sys.argv[1]
if which == "pilot":
    todo = [(1000, f, 810000 + f) for f in range(48)]
else:
    todo = [(n, f, 820000 + 1000 * (n // 100) + f) for n in (1000, 1600) for f in range(50)]
for n, f, seed in todo:
    path = f"cnf/{which}-n{n}-f{f:03d}.cnf"
    if os.path.exists(path): continue
    nv, nc, clauses = gen_planted_3sat(n, 4.3, 0.08, seed)
    write_cnf(path, nv, nc, clauses, comment=f"planted n={n} ratio=4.3 p0=0.08 seed={seed}")
print(len(os.listdir("cnf")), "files")
