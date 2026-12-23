#!/usr/bin/env bash
# Runs every test. The .txt files hold the output of Ruby with helper.rb, rusby has to print the same.
cd "$(dirname "$(realpath "$0")")/.." || exit 1
export RUSBY=${RUSBY:-rusby}
# once more with machine code from the first call on
if [ -z "$RUSBY_JIT" ]; then
  RUSBY_JIT=1 tests/all.sh > /tmp/rusby-jit-tests.$$ 2>&1 &
  jit=$!
fi
bad=0
for t in rusby z3 parallel; do
  if out=$($RUSBY tests/$t.rsb 2>&1); then echo "ok    $t"; else echo "FAIL  $t"; echo "$out" | tail -8; bad=1; fi
done
for t in core loops bigint lists search copies calls jit iterators objects texts hot cold numbers cases keys joins nested direct digits slices windows places maps; do
  if diff "tests/$t.txt" <($RUSBY tests/$t.rsb 2>&1) > /dev/null; then echo "ok    $t"; else echo "FAIL  $t"; diff "tests/$t.txt" <($RUSBY tests/$t.rsb 2>&1) | head -8; bad=1; fi
done
if out=$($RUSBY tests/reference.rsb 2>&1); then echo "ok    reference, $out"; else echo "FAIL  reference"; echo "$out"; bad=1; fi
if out=$(tests/errors.sh); then echo "ok    errors"; else echo "FAIL  errors"; echo "$out"; bad=1; fi
if [ -n "$jit" ]; then
  if wait $jit; then echo "ok    all of them with RUSBY_JIT=1"; else echo "FAIL  with RUSBY_JIT=1"; grep -v ^ok /tmp/rusby-jit-tests.$$; bad=1; fi
  rm -f /tmp/rusby-jit-tests.$$
fi
exit $bad
