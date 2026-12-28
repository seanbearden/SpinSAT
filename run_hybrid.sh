#!/bin/bash
# Main-track run script for the Kissat + SpinSAT portfolio.
# $1 = DIMACS CNF instance, $2 = proof output directory.
# Formulas that do not look like random k-SAT go to Satsuma (symmetry breaking), then to Kissat.
# Without usable symmetry Kissat runs on the original formula (exec, unchanged).
# UNSAT answers and their proof come from Kissat, after Satsuma's steps when there are any.
# Proof checker to register: "sr" (it accepts Kissat's DRAT steps too).
cd "$(dirname "$0")"
exec bin/spinsat-hybrid --kissat bin/kissat --spinsat bin/spinsat --satsuma bin/satsuma "$1" "$2/proof.out"
