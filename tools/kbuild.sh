#!/usr/bin/env bash
# Build an arm32 kernel in the WSL staging tree.
#
# Usage:
#   tools/kbuild.sh config <defconfig-name-or-.config-path>   # configure only
#   tools/kbuild.sh zImage  [jobs]                            # build with existing config
#   tools/kbuild.sh clean
#
# The tree is Linux 4.14.186 for MT6739 (k39tv1_bsp_1g). The host only ships
# GCC 15 for arm, which cannot compile 4.14, so we pin gcc-11 (closest period
# fit available on Ubuntu 26.04) and relax -Werror, since 4.14 predates the
# warning set newer compilers emit.
set -uo pipefail

export HOME=/root
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export LC_ALL=C

K=${K:-/root/vortexos/kernel/astro}
OUT=${OUT:-/root/vortexos/kernel/out}
CROSS=${CROSS:-arm-linux-gnueabi-}
CC11=${CC11:-arm-linux-gnueabi-gcc-11}
JOBS=${JOBS:-24}

# Warnings that 4.14 trips over with gcc-11; none are real bugs for our targets.
EXTRA_CFLAGS="-Wno-error -Wno-array-bounds -Wno-stringop-overflow -Wno-maybe-uninitialized"

common_make() {
  make -C "$K" O="$OUT" ARCH=arm \
    CROSS_COMPILE="$CROSS" CC="$CC11" \
    KCFLAGS="$EXTRA_CFLAGS" \
    "$@"
}

cmd=${1:-zImage}

case "$cmd" in
  config)
    spec=${2:?need a defconfig name or a path to a full .config}
    mkdir -p "$OUT"
    if [ -f "$spec" ]; then
      echo "== using full config: $spec"
      cp "$spec" "$OUT/.config"
      if [ -n "${FRAGMENT:-}" ] && [ -f "$FRAGMENT" ]; then
        echo "== merging fragment: $FRAGMENT"
        KCONFIG_CONFIG="$OUT/.config" "$K/scripts/kconfig/merge_config.sh" -m -O "$OUT" \
          "$OUT/.config" "$FRAGMENT" >/dev/null || exit 1
      fi
      common_make olddefconfig || exit 1
    else
      echo "== using in-tree defconfig: $spec"
      common_make "$spec" || exit 1
      common_make olddefconfig || exit 1
    fi
    echo "== configured: $OUT/.config ($(grep -c '^CONFIG_' "$OUT/.config") options)"
    ;;

  zImage)
    jobs=${2:-$JOBS}
    mkdir -p "$OUT"
    [ -f "$OUT/.config" ] || { echo "no config in $OUT; run 'config' first" >&2; exit 1; }
    log="$OUT/build.log"
    echo "== building zImage with $jobs jobs -> $log"
    common_make -j"$jobs" zImage >"$log" 2>&1
    rc=$?
    echo "== exit code: $rc"
    if [ $rc -ne 0 ]; then
      echo "== first errors:"
      grep -n -m 20 -E 'error:|Error [0-9]|\*\*\*' "$log" || tail -30 "$log"
    else
      ls -l "$OUT/arch/arm/boot/zImage" 2>/dev/null
      grep -m1 -E 'Kernel: arch/arm/boot/zImage is ready' "$log"
    fi
    exit $rc
    ;;

  clean)
    common_make mrproper >/dev/null 2>&1
    rm -rf "$OUT"
    echo "cleaned"
    ;;

  *)
    echo "unknown command: $cmd" >&2
    exit 2
    ;;
esac
