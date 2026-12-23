#!/usr/bin/env bash
# Error messages have to look like tests/errors.txt. `tests/errors.sh update` writes that file again.
cd "$(dirname "$0")/errors" || exit 1
rusby=${RUSBY:-rusby}
out=$(for f in syntax_*.rsb; do echo "== $f"; $rusby check "$f"; done; for f in run_*.rsb; do echo "== $f"; $rusby "$f" 2>&1; done)
if [ "$1" = update ]; then echo "$out" > ../errors.txt; else diff ../errors.txt <(echo "$out") && echo "errors ok"; fi
