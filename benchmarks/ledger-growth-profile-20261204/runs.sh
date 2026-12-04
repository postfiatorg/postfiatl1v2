#!/bin/bash
# Timed verify-blocks runs on one core over an imported store at its tip.
#
# usage: runs.sh NODE STORE OUT [CORE] [STEP...]
#   NODE   postfiat-node binary with the replay profile
#   STORE  data directory imported from the public snapshot
#   OUT    folder for the run files (created)
#   CORE   CPU to pin to (default 15)
#   STEP   any of: baseline profiled status (default: all three)
# The profile goes to $PROFILE (default OUT/profile), which must not exist or be empty:
# the profile refuses any other folder. Use a new OUT (or PROFILE) for every run.
set -u
NODE=$1; STORE=$2; OUT=$3; CORE=${4:-15}; shift $(( $# < 4 ? $# : 4 ))
STEPS=${*:-baseline profiled status}
PROFILE=${PROFILE:-$OUT/profile}
mkdir -p "$OUT"

machine() {
  echo "== $1 $(date -u +%FT%TZ)"; echo "nproc $(nproc)"; lscpu | grep 'Model name'
  echo "loadavg $(cat /proc/loadavg)"; free -m | head -2
}

replay() {
  local name=$1; shift
  machine "before $name" >> "$OUT/machine.txt"
  local start end code
  start=$(date +%s.%N)
  env "$@" /usr/bin/time -v -o "$OUT/$name.time" taskset -c "$CORE" "$NODE" verify-blocks \
    --data-dir "$STORE" > "$OUT/$name.out" 2> "$OUT/$name.err"
  code=$?
  end=$(date +%s.%N)
  machine "after $name" >> "$OUT/machine.txt"
  python3 - "$OUT/$name.out" "$start" "$end" "$code" > "$OUT/$name.json" <<'PY'
import json, sys
text = open(sys.argv[1]).read()
report = json.loads(text[text.index('{'):]) if '{' in text else {}
print(json.dumps({"wall_s": float(sys.argv[3]) - float(sys.argv[2]), "exit": int(sys.argv[4]), "report": report}))
PY
}

for step in $STEPS; do
  case $step in
    baseline) replay baseline ;;
    profiled) replay profiled POSTFIAT_REPLAY_PROFILE_DIR="$PROFILE" ;;
    status)
      for i in 1 2 3; do
        /usr/bin/time -v -o "$OUT/status-$i.time" taskset -c "$CORE" "$NODE" status \
          --data-dir "$STORE" > "$OUT/status-$i.out" 2> "$OUT/status-$i.err"
      done ;;
    *) echo "unknown step $step" >&2; exit 2 ;;
  esac
done
machine "end" >> "$OUT/machine.txt"
