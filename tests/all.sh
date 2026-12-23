#!/usr/bin/env bash
# Runs every test. The .txt files hold the output of Ruby with helper.rb, rusby has to print the same.
cd "$(dirname "$0")/.." || exit 1
export RUSBY=${RUSBY:-rusby}
bad=0
for t in rusby z3 parallel; do
  if out=$($RUSBY tests/$t.rsb 2>&1); then echo "ok    $t"; else echo "FAIL  $t"; echo "$out" | tail -8; bad=1; fi
done
for t in core loops bigint lists search copies calls; do
  if diff "tests/$t.txt" <($RUSBY tests/$t.rsb 2>&1) > /dev/null; then echo "ok    $t"; else echo "FAIL  $t"; diff "tests/$t.txt" <($RUSBY tests/$t.rsb 2>&1) | head -8; bad=1; fi
done
if out=$($RUSBY tests/reference.rsb 2>&1); then echo "ok    reference, $out"; else echo "FAIL  reference"; echo "$out"; bad=1; fi
if out=$(tests/errors.sh); then echo "ok    errors"; else echo "FAIL  errors"; echo "$out"; bad=1; fi
exit $bad
