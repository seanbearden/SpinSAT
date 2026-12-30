#!/usr/bin/env bash
# Build every proof, elaborate each file synchronously, and audit the axioms.
# Fails on any error or sorry, and unless every audited theorem uses only Lean's three
# standard axioms. Synchronous elaboration matters on Lean 4.37+: with Elab.async a proof that
# failed at a heartbeat limit can still print as axiom-free.
set -euo pipefail
cd "$(dirname "$0")"
lake build
status=0
for f in SpinSATProofs/*.lean; do
  [ "$f" = SpinSATProofs/Audit.lean ] && continue
  out=$(lake env lean -D Elab.async=false "$f" 2>&1) || { echo "FAIL (exit) $f"; echo "$out"; status=1; continue; }
  if echo "$out" | grep -E "error|declaration uses .sorry" >/dev/null; then
    echo "FAIL $f"; echo "$out" | grep -E "error|sorry"; status=1
  else
    echo "ok   $f"
  fi
done
audit=$(lake env lean -D Elab.async=false SpinSATProofs/Audit.lean 2>&1 | grep "depends on axioms\|does not depend on any axioms")
want=$(grep -c "^#print axioms" SpinSATProofs/Audit.lean)
# A line is good when it names only axioms among Lean's standard three.
bad=$(echo "$audit" | sed -n "s/.*depends on axioms: \[\(.*\)\]/\1/p" | tr -d ' ' | tr ',' '\n' \
  | grep -v -x -e propext -e Classical.choice -e Quot.sound || true)
got=$(echo "$audit" | grep -c . || true)
echo "audit: $got of $want theorems audited, extra axioms: ${bad:-none}"
if [ "$got" != "$want" ] || [ -n "$bad" ]; then status=1; fi
exit $status
