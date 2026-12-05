#!/usr/bin/env bash
# Find repo projects whose gitdir is damaged/missing after the disk-full incident.
set -u
R=/root/aosp11

echo "=== projects missing a valid gitdir ==="
bad=0
total=0
while IFS= read -r -d '' g; do
  total=$((total+1))
  if [ ! -f "$g/HEAD" ] || [ ! -d "$g/objects" ]; then
    echo "BAD  ${g#$R/.repo/projects/}"
    bad=$((bad+1))
  fi
done < <(find "$R/.repo/projects" -maxdepth 6 -name '*.git' -type d -print0 2>/dev/null)
echo "total=$total bad=$bad"

echo
echo "=== project-objects missing ==="
bad2=0
while IFS= read -r -d '' g; do
  [ -d "$g/objects" ] || { echo "BAD-OBJ ${g#$R/.repo/project-objects/}"; bad2=$((bad2+1)); }
done < <(find "$R/.repo/project-objects" -maxdepth 6 -name '*.git' -type d -print0 2>/dev/null)
echo "bad_objects=$bad2"

echo
echo "=== last errors from sync ==="
grep -E 'fatal:|error\.' "$R/sync-resilient.log" 2>/dev/null | tail -8
