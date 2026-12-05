#!/usr/bin/env bash
# Rebuild the three repo projects whose gitdirs were lost to the disk-full event.
set -u
export HOME=/root
R=/root/aosp11
cd "$R" || exit 1

PROJECTS=(
  packages/providers/MediaProvider
  prebuilts/python/linux-x86/2.7.5
  prebuilts/qemu-kernel
)

for p in "${PROJECTS[@]}"; do
  echo "== repairing $p"
  rm -rf ".repo/projects/$p.git" ".repo/project-objects/$p.git" "$p"
done

for p in "${PROJECTS[@]}"; do
  echo "== syncing $p"
  repo sync -c -j2 --no-tags "$p" 2>&1 | tail -2
done

echo
echo "== remaining full-tree sync check =="
repo sync -c -j4 --no-tags 2>&1 | tail -5
