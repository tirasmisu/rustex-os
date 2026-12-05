#!/usr/bin/env bash
# Is the AOSP 11 checkout complete enough to build?
cd /root/aosp11 || exit 1
for f in sync.log sync2.log sync3.log sync4.log sync-resilient.log resilient.out; do
    [ -f "$f" ] || continue
    echo "== $f  $(stat -c %y "$f" | cut -c1-16)"
    tail -3 "$f" | cut -c1-200
done
echo "== manifest"
grep -o 'revision="[^"]*"' .repo/manifests/default.xml | head -1
want=$(grep -c '<project ' .repo/manifests/default.xml)
have=$(find . -maxdepth 4 -name .git -not -path './.repo/*' 2>/dev/null | wc -l)
echo "projects in manifest: $want   checked-out .git dirs (depth<=4): $have"
for d in system/core frameworks/base build/make bionic art prebuilts/clang/host/linux-x86 device/generic/goldfish; do
    [ -d "$d" ] && echo "ok   $d" || echo "MISSING $d"
done
