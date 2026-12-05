#!/usr/bin/env bash
# Resilient AOSP 11 sync: retries until a pass completes with no errors.
# Individual projects sync fine; earlier failures were transient (one was caused
# by the WSL disk filling up). Lower -j keeps I/O pressure sane.
set -u
export HOME=/root
R=${R:-/root/aosp11}
cd "$R" || exit 1
LOG=${LOG:-$R/sync-resilient.log}
: > "$LOG"

for attempt in 1 2 3 4 5 6; do
  echo "=== attempt $attempt $(date -Is) ===" >> "$LOG"
  repo sync -c -j4 --no-tags >> "$LOG" 2>&1
  rc=$?
  errs=$(grep -c -E 'error\.|Cannot initialize work tree|fatal:' "$LOG" || true)
  echo "attempt $attempt rc=$rc cumulative_error_lines=$errs" >> "$LOG"
  if [ "$rc" -eq 0 ] && [ "$(tail -1 "$LOG" | grep -c 'finished successfully')" -gt 0 ]; then
    echo "SYNC OK after $attempt attempt(s)" >> "$LOG"
    break
  fi
  sleep 5
done

echo "=== final state $(date -Is) ===" >> "$LOG"
repo forall -c 'true' >/dev/null 2>&1
du -sh "$R" >> "$LOG" 2>/dev/null
tail -3 "$LOG"
