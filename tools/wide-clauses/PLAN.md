# Do the Ramsey settings help on other puzzles with long clauses?
Fixed 2026-12-27 23:10 PT, before any run on these puzzles.
- Setting under test: `--preset wide` = `--no-preprocess --rigidity paper -z 1 --finisher --finisher-k 10`, tuned on Ramsey only.
- Puzzles (24, none used for tuning): 10 van der Waerden (split 1..n so that one part has no s-term and the other no t-term progression), 8 uniform random (5-SAT n=200 ratio 18 and 20, 7-SAT n=100 ratio 72 and 80, 2 each), 6 random two-colorings (every k-set mixed; k=5 n=150 ratio 9, k=6 n=120 ratio 18, k=7 n=100 ratio 38, 2 each).
- Runs: shipped default, preset, Kissat; 3 seeds; 30 s; 3 at a time. Every solution rechecked against the file.
- Puzzles that no solver solves stay in the tables but say nothing about the difference.
- Mark: pooled PAR-2 of preset minus default has a 95% interval (bootstrap over puzzles) below 0, and no family gets worse by more than 3 solved runs. If met, describe it as for long clauses. If not, describe it as for Ramsey only.
## Addendum (after the result: 70 vs 48 vs Kissat 59; exploratory)
Same puzzles, seeds and limits with three more arms, to see where the gain comes from: the preset without the finisher ("equations"), the shipped default plus the finisher from 10 violated clauses and no preprocessing ("default+fin"), and probSAT as the local-search yardstick (Kissat is a weak yardstick on random formulas).
