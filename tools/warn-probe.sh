#!/usr/bin/env bash
# Which of our relax flags does this gcc actually understand?
set -u
CC=arm-linux-gnueabi-gcc-11
flags="format format-extra-args format-overflow format-truncation format-security
frame-larger-than switch-unreachable maybe-uninitialized unused-but-set-variable
unused-function unused-variable misleading-indentation implicit-fallthrough
address-of-packed-member array-bounds stringop-overflow stringop-truncation
dangling-pointer tautological-compare constant-conversion shift-negative-value
deprecated-declarations incompatible-pointer-types int-conversion return-type"

for f in $flags; do
  if $CC -c -x c /dev/null -o /dev/null "-Wno-error=$f" 2>/dev/null; then
    echo "OK    $f"
  else
    echo "BAD   $f"
  fi
done
