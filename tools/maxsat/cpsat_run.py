"""CP-SAT (OR-Tools) as an anytime MaxSAT solver: one worker, default parameters.
usage: cpsat_run.py file.wcnf seconds   (old-format WCNF). Prints o-lines and a final v bitstring."""
import sys, time
T0 = time.time()
from ortools.sat.python import cp_model

path, limit = sys.argv[1], float(sys.argv[2])
model = cp_model.CpModel()
xs, obj_terms, const, top = [], [], 0, None
def lit(l):
    v = xs[abs(l) - 1]
    return v if l > 0 else v.Not()
for line in open(path):
    if line[0] == "c": continue
    t = line.split()
    if not t: continue
    if t[0] == "p":
        xs = [model.NewBoolVar("") for _ in range(int(t[2]))]
        top = int(t[4]) if len(t) > 4 else None
        continue
    w = int(t[0]); lits = [int(x) for x in t[1:-1]]
    if top is not None and w >= top:
        model.AddBoolOr([lit(l) for l in lits])
    elif not lits:
        const += w
    elif len(lits) == 1:
        obj_terms.append((w, lit(lits[0]).Not()))
    else:
        r = model.NewBoolVar("")
        model.AddBoolOr([lit(l) for l in lits] + [r])
        obj_terms.append((w, r))
model.Minimize(sum(w * t for w, t in obj_terms) + const)

class CB(cp_model.CpSolverSolutionCallback):
    def __init__(self):
        super().__init__(); self.best = None
    def on_solution_callback(self):
        self.best = [self.Value(x) for x in xs]
        print("o", int(round(self.ObjectiveValue())), flush=True)
solver = cp_model.CpSolver()
solver.parameters.num_workers = 1
solver.parameters.max_time_in_seconds = max(0.1, limit - (time.time() - T0) - 0.3)
cb = CB()
status = solver.Solve(model, cb)
print("c status", solver.StatusName(status), flush=True)
if status == cp_model.OPTIMAL: print("s OPTIMUM FOUND")
if cb.best is not None:
    print("v " + "".join(map(str, cb.best)), flush=True)
