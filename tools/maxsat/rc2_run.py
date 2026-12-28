"""RC2 (python-sat) for proven optima. usage: rc2_run.py file.wcnf   (old-format WCNF)."""
import sys
from pysat.formula import WCNF
from pysat.examples.rc2 import RC2Stratified
w = WCNF()
top = None
for line in open(sys.argv[1]):
    if line[0] == "c": continue
    t = line.split()
    if not t: continue
    if t[0] == "p":
        top = int(t[4]) if len(t) > 4 else None; continue
    wt = int(t[0]); lits = [int(x) for x in t[1:-1]]
    if top is not None and wt >= top: w.append(lits)
    else: w.append(lits, weight=wt)
with RC2Stratified(w, solver="g4") as rc2:
    m = rc2.compute()
    if m is None:
        print("s UNSATISFIABLE", flush=True)
    else:
        pos = set(l for l in m if l > 0)
        print("o", rc2.cost, flush=True)
        print("s OPTIMUM FOUND")
        print("v " + "".join("1" if i in pos else "0" for i in range(1, w.nv + 1)), flush=True)
