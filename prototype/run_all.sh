#!/bin/bash
# Usage: run_all.sh <folder with inputs> <new empty work folder>. See README.md for the inputs.
W=$1; D=$2; B=./target/release/proto
echo "# Raw results, $(date +%F), $(uname -m) $(uname -s), $(rustc --version)"
one() { echo; echo "## proto $1"; echo '```'; RAW=1 $B "$@" 2>&1 | sed "s#$W#<inputs>#g"; echo '```'; }
one core 2000; one rollout 3000; one git "$D/g"; one scale "$D" 100000; one reopen "$D/scale.redb"
one types "$W/src/cfn-schemas/x" "$W/forcenew.jsonl" "$W/stateful.json"; one helm "$W/helm/out"
echo; echo "## grading of Haiku's extraction"; echo '```'; python3 -I tools/grade_haiku.py "$W/haiku"; echo '```'
