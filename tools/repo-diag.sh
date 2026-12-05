#!/usr/bin/env bash
# Diagnose repeated "Cannot initialize work tree" failures during repo sync.
set -u
R=/root/aosp11

echo "=== failing projects in last sync ==="
grep -o 'Cannot initialize work tree for [^:]*' "$R/sync4.log" 2>/dev/null | sed 's/.*for //' | sort -u | tee /tmp/failing.txt
echo "count: $(wc -l < /tmp/failing.txt)"

echo
echo "=== state of those worktrees ==="
while IFS= read -r p; do
  d="$R/$p"
  printf '%-45s ' "$p"
  if [ -d "$d" ]; then
    n=$(ls -A "$d" 2>/dev/null | wc -l)
    if [ -f "$d/.git" ]; then mark="dotgit-file"; else mark="no-dotgit"; fi
    echo "exists entries=$n $mark"
  else
    echo "missing"
  fi
done < /tmp/failing.txt

echo
echo "=== reproduce git failure on first project ==="
p=$(head -1 /tmp/failing.txt)
d="$R/$p"
g="$R/.repo/projects/$p.git"
echo "project=$p"
if [ -d "$d" ] && [ -d "$g" ]; then
  git --git-dir="$g" --work-tree="$d" read-tree --reset -u -v HEAD 2>&1 | tail -8
  echo "read-tree rc=$?"
else
  echo "missing worktree or gitdir: d=$([ -d "$d" ] && echo yes || echo no) g=$([ -d "$g" ] && echo yes || echo no)"
fi
