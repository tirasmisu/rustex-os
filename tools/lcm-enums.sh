#!/usr/bin/env bash
set -u
export HOME=/root
cd /root/aosp11 || exit 1
p=prebuilts/python/darwin-x86/2.7.5
git -C "$p" reset --hard HEAD >/dev/null 2>&1
echo "== files: $(find "$p" -maxdepth 1 -type f | wc -l)  status: $(git -C "$p" status --porcelain | wc -l) dirty"
echo
echo "== whole-tree status"
repo sync -c -j4 --no-tags 2>&1 | tail -3
echo
echo "== sanity: key dirs"
for d in build/make/core system/core external/selinux bionic frameworks/base device/mediatek; do
  [ -d "$d" ] && echo "OK   $d" || echo "MISS $d"
done
