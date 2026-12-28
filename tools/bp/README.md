# bp5: belief propagation + WalkSAT (first stage of spinsat-hybrid)

`bp5.cpp` is copied unchanged from the referee study of the SpinSAT paper
(2026-12-27). In `em` mode it reads only the formula: belief propagation on
clause weights learned by expectation maximisation, marginals rounded to an
assignment, then WalkSAT; up to 6 starts. It accepts 3-literal clauses only
(a 2-literal clause is padded); anything else exits with code 3.

    DUMP=/tmp/sol.txt ./bp5 file:instance.cnf em 0 0 1

On success it appends `<family> lit lit ... lit` to `$DUMP`. `spinsat-hybrid
--bp bin/bp5` runs it on routed 3-SAT formulas for at most `--bp-cap` seconds
(default 10), checks the model against every clause, and otherwise moves on to
Kissat + SpinSAT. It never answers UNSAT.
