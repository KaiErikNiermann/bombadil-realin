#!/usr/bin/env bash
# One x11 run of the bugged demo while the wall clock is stepped, then the same run without steps
# as the control, and a summary of both. Needs sudo; NTP is paused only during the stepped run,
# and every step is undone before it is turned back on.
#
#   MODE flip (default): -STEP s then +STEP s, alternating once a second, ending at net zero.
#   MODE hold: one STEP s step 10 s in, held to the end of the run. A deadline kept on the wall
#   clock then ends a run STEP s early (STEP > 0) or late (STEP < 0).
set -euo pipefail
cd "$(dirname "$0")/../.."
step=${1:-5}; secs=${2:-30}; mode=${3:-flip}
runs="${REALIN_ARTIFACTS:-.artifacts}/runs"
bin=packages/bombadil-realin/binaries/realin-linux-x64
rm -rf "$runs/clock-stepped" "$runs/clock-control"
ntp_was=$(timedatectl show -p NTP --value)
held=0
shift_clock() {
  sudo python3 -c "import time; time.clock_settime(time.CLOCK_REALTIME, time.clock_gettime(time.CLOCK_REALTIME) + ($1))"
  held=$(python3 -c "print($held + ($1))")
}
restore() {
  if [ "$held" != 0 ] && [ "$held" != 0.0 ]; then shift_clock "-($held)"; fi
  if [ "$ntp_was" = yes ]; then sudo timedatectl set-ntp true; fi
}
trap restore EXIT
sudo timedatectl set-ntp false
"$bin" run rows.html examples/specs/rows.ts --serve examples/pages --input x11 --time-limit "${secs}s" \
  --runs-dir "$runs" --name clock-stepped > /dev/null 2>&1 &
run_pid=$!
if [ "$mode" = hold ]; then
  sleep 10
  shift_clock "$step"
else
  sleep 3
  for ((i = 0; i < secs - 6; i += 2)); do
    sleep 1; shift_clock "-($step)"
    sleep 1; shift_clock "$step"
  done
fi
wait "$run_pid" || true
restore; trap - EXIT
"$bin" run rows.html examples/specs/rows.ts --serve examples/pages --input x11 --time-limit "${secs}s" \
  --runs-dir "$runs" --name clock-control > /dev/null 2>&1 || true
"$bin" report "$runs/clock-stepped" "$runs/clock-control"
for name in clock-stepped clock-control; do
  python3 -c "import json, sys; r = json.load(open(sys.argv[1])); print(sys.argv[2], 'exit', r['exitCode'], 'duration_s', r['durationS'])" \
    "$runs/$name/run.json" "$name"
done
