#!/usr/bin/env bash
#
# fetch-kernel.sh -- stage a MT6739 / 4.14.186 kernel tree on ext4 for Stage 3.
#
# Run inside WSL Ubuntu:
#
#   wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/fetch-kernel.sh
#
# Why clone here and not on Windows
# ---------------------------------
# A kernel tree cannot be built from an NTFS checkout, and cannot even be
# checked out faithfully:
#   * `aux.c` is a reserved DOS name, so git cannot create it (nouveau).
#   * Files differing only by case silently overwrite each other. Twelve such
#     pairs exist in this very tree; one of each pair ends up with the wrong
#     contents while `git status` shows the winner as "modified".
# `tools/clonekernel.ps1` works around the first and audits the second, but the
# result is still read-only reference material. Cloning on ext4 sidesteps both.
#
# Why this exact repo
# -------------------
# Verified by HEAD requests, not assumption:
#   Makefile                            -> VERSION 4 PATCHLEVEL 14 SUBLEVEL 186
#   arch/arm/configs/k39tv1_bsp_1g_defconfig -> 200  (our exact board config)
#   arch/arm/boot/dts/k39tv1_bsp_1g.dts      -> 200
#   arch/arm/boot/dts/mt6739.dtsi            -> 404  (must be grafted)
#
# So it is the right *version* and the right *board*, but it is a sibling SoC
# (MT6771/6763). The MT6739 SoC layer has to be grafted in. This script stages
# the base and then says precisely what is missing, so the graft has a checklist
# instead of a vague goal.

set -euo pipefail

KERNEL_REPO="${KERNEL_REPO:-https://github.com/planet-com/astro-kernel.git}"
KERNEL_BRANCH="${KERNEL_BRANCH:-main}"
KERNEL_DIR="${KERNEL_DIR:-$HOME/vortexos/kernel/astro}"

EXPECT_VER="4.14.186"

say() { printf '\n== %s ==\n' "$*"; }
die() { printf '\nerror: %s\n' "$*" >&2; exit 1; }

say "platform"
[ "$(uname -s)" = "Linux" ] || die "run inside WSL or Linux"
ABS="$(readlink -f "$KERNEL_DIR" 2>/dev/null || echo "$KERNEL_DIR")"
case "$ABS" in
    /mnt/*) die "$ABS is on a Windows drive; kernel trees must live on ext4" ;;
esac
command -v git >/dev/null || die "git missing"

say "source"
if [ -d "$KERNEL_DIR/.git" ]; then
    echo "reusing existing tree: $KERNEL_DIR"
else
    mkdir -p "$(dirname "$KERNEL_DIR")"
    echo "cloning $KERNEL_REPO ($KERNEL_BRANCH)"
    # A real checkout this time: ext4 supports every filename in the tree.
    git clone --depth 1 --branch "$KERNEL_BRANCH" "$KERNEL_REPO" "$KERNEL_DIR"
fi

say "version check"
[ -f "$KERNEL_DIR/Makefile" ] || die "no Makefile; not a kernel tree"
get() { awk -F' = ' -v k="$1" '$1==k {print $2; exit}' "$KERNEL_DIR/Makefile"; }
VER="$(get VERSION).$(get PATCHLEVEL).$(get SUBLEVEL)"
echo "found:    $VER"
echo "expected: $EXPECT_VER"
[ "$VER" = "$EXPECT_VER" ] || die "wrong kernel version; do not graft onto this"

say "what this tree already gives us"
check() {
    if [ -e "$KERNEL_DIR/$1" ]; then
        printf '  present  %s\n' "$1"
        return 0
    fi
    printf '  MISSING  %s\n' "$1"
    return 1
}

HAVE=0
MISS=0
for p in \
    arch/arm/configs/k39tv1_bsp_1g_defconfig \
    arch/arm/boot/dts/k39tv1_bsp_1g.dts \
    arch/arm/boot/dts/mt6739.dtsi \
    drivers/misc/mediatek/base/power/mt6739 \
    drivers/misc/mediatek/video/mt6739 \
    drivers/input/keyboard/mtk_kpd.c
do
    if check "$p"; then HAVE=$((HAVE + 1)); else MISS=$((MISS + 1)); fi
done

say "graft checklist"
cat <<EOF
Base staged at: $KERNEL_DIR
$HAVE present, $MISS missing.

The missing items are the honest scope of Stage 3. They are NOT resolved by
picking a different repo: every public 4.14.186 tree with k39tv1 board files
lacks the MT6739 SoC layer, and every tree with MT6739 SoC support is 4.4.x.

What has to be grafted, in dependency order:

  1. arch/arm/boot/dts/mt6739.dtsi
     SoC DT: GIC, timers, PMIC (MT6357) wiring, DSI/DBI display, keypad IRQ 176.
     Sources: the 4.4 MT6739 trees (drivers match poorly but the DT nodes are
     the real hardware description), plus the live device's own
     /proc/device-tree which is authoritative for this unit.

  2. drivers/misc/mediatek/base/power/mt6739
     Regulator and DVFS tables. Wrong values here brown out the PMIC.

  3. drivers/misc/mediatek/video/mt6739
     The display path. We already have the exact DCS init sequences extracted
     from the shipped vmlinux into firmware/lcm/ (st7789p3_init.h,
     gc9305_init.h), so this piece can be validated against known-good bytes
     rather than guessed.

  4. drivers/input/keyboard/mtk_kpd.c
     Only two input devices exist on the handset: mtk-kpd and the HALL lid
     sensor. Losing kpd means no keys at all.

Do not flash anything until docs/KERNEL-SOURCES.md's four gates pass (config,
DT match, slot B only, modem enumerates).

Useful next command:
  cd $KERNEL_DIR && make ARCH=arm k39tv1_bsp_1g_defconfig
EOF
