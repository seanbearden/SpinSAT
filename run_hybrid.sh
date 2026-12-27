#!/bin/bash
# Main-track run script for the Kissat + SpinSAT portfolio.
# $1 = DIMACS CNF instance, $2 = proof output directory.
# Formulas that do not look like random k-SAT go straight to Kissat (exec, unchanged).
# UNSAT answers and their DRAT proof always come from Kissat.
cd "$(dirname "$0")"
exec bin/spinsat-hybrid --kissat bin/kissat --spinsat bin/spinsat "$1" "$2/proof.out"
