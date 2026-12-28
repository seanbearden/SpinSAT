"""Write the planted formulas of the plan into ./cnf. usage: gen.py pilot|test|rep"""
import sys, os
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "scripts"))
from gen_benchmarks import gen_planted_3sat, write_cnf
base = {"pilot": 800000, "test": 900000, "rep": 950000}[sys.argv[1]]   # rep: 950000 + 1000*10 + f = 960000 + f
count = {"pilot": {500: 20, 1000: 20}, "test": {500: 100, 1000: 100}, "rep": {1000: 100}}[sys.argv[1]]
os.makedirs("cnf", exist_ok=True)
for n, k in count.items():
    for f in range(k):
        seed = base + 1000 * (n // 100) + f
        path = f"cnf/{sys.argv[1]}-n{n}-f{f:03d}.cnf"
        if os.path.exists(path): continue
        nv, nc, clauses = gen_planted_3sat(n, 4.3, 0.08, seed)
        write_cnf(path, nv, nc, clauses, comment=f"planted n={n} ratio=4.3 p0=0.08 seed={seed}")
print(len(os.listdir("cnf")), "files")
