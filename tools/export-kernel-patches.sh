#!/usr/bin/env bash
# Export the uncommitted kernel tree changes into kernel-patches/ as two patches:
#   0001-build-fixes.patch  toolchain/build fixes and stubs
#   0002-display-dbi.patch  DBI display path, rotation-free OVL, GPIO backlight
# The panel driver itself lives in kernel-patches/lcm/ (installed by install-lcm.sh).
set -e
K=/root/vortexos/kernel/astro
OUT=/mnt/c/Users/edu09/Documents/VortexOS/kernel-patches
cd $K

DISPLAY_PATHS=(
    drivers/misc/mediatek/video
    drivers/misc/mediatek/leds/mt6739/mtk_leds.c
    drivers/misc/mediatek/lcm/mt65xx_lcm_list.c
    drivers/misc/mediatek/lcm/mt65xx_lcm_list.h
)
DISPLAY_NEW=(
    drivers/misc/mediatek/video/mt6739/dispsys/ddp_dbi.c
    drivers/misc/mediatek/video/mt6739/dispsys/ddp_dbi.h
    drivers/misc/mediatek/video/mt6739/dispsys/ddp_reg_dbi.h
)
BUILD_NEW=(drivers/misc/vortexos_stubs.c drivers/misc/vortex_sub_lcm.c)

new_file_diff() {
    for f in "$@"; do
        git diff --no-index -- /dev/null "$f" || true
    done
}

excl=()
for p in "${DISPLAY_PATHS[@]}"; do excl+=(":(exclude)$p"); done

{ git diff -- . "${excl[@]}"; new_file_diff "${BUILD_NEW[@]}"; } \
    > $OUT/0001-build-fixes.patch
{ git diff -- "${DISPLAY_PATHS[@]}"; new_file_diff "${DISPLAY_NEW[@]}"; } \
    > $OUT/0002-display-dbi.patch

cd $OUT
for p in 0001-build-fixes.patch 0002-display-dbi.patch; do
    printf '%-26s %6d lines  %3d files\n' $p $(wc -l < $p) $(grep -c '^diff --git' $p)
done

# Prove they reproduce the tree: apply both to a clean checkout of HEAD.
T=$(mktemp -d)
git -C $K worktree add -q --detach $T HEAD
git -C $T apply --check $OUT/0001-build-fixes.patch $OUT/0002-display-dbi.patch \
    && echo "apply --check on clean HEAD: OK"
git -C $K worktree remove --force $T
