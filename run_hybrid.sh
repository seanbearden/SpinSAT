#!/bin/bash
# Main-track run script for the Kissat + SpinSAT portfolio.
# $1 = DIMACS CNF instance, $2 = proof output directory.
# Formulas that do not look like random k-SAT go to Satsuma (symmetry breaking), then to Kissat.
# Without usable symmetry Kissat runs on the original formula (exec, unchanged).
# Random-like 3-SAT first gets up to 10 s of belief propagation + WalkSAT (bin/bp5). Then Kissat
# runs alone for the first 500 s (10% of the 5000 s limit), and after that SpinSAT
# ("--preset planted") gets a quarter of the core. Measured in docs/hybrid.md.
# UNSAT answers and their proof come from Kissat, after Satsuma's steps when there are any.
# Proof checker to register: "sr" (it accepts Kissat's DRAT steps too).
cd "$(dirname "$0")"
exec bin/spinsat-hybrid --kissat bin/kissat --spinsat bin/spinsat --satsuma bin/satsuma --bp bin/bp5 \
  --spinsat-args "--preset planted" --spinsat-delay 500 --spinsat-share 0.25 "$1" "$2/proof.out"
