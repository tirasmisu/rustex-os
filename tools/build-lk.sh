#!/usr/bin/env bash
#
# build-lk.sh -- build Little Kernel for k39tv1_bsp_1g with the Orange State
#                warning removed.
#
# Run this INSIDE WSL Ubuntu, after `wsl --install -d Ubuntu` and a reboot:
#
#   wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/build-lk.sh
#
# Why the tree must live on ext4 and not on /mnt/c
# ------------------------------------------------
#   * The tree ships its own toolchain in gcc/bin/. Those binaries need the
#     executable bit. DrvFs (/mnt/c) reports every file as 0777 and drops the
#     bit, so the toolchain is not runnable from a Windows drive.
#   * git on NTFS cannot check out case-colliding filenames, and silently
#     overwrites one of the pair.
#   * A checkout with CRLF breaks Makefile recipes and shell scripts.
#   * A file named `aux.c` cannot exist on NTFS at all.
# So the clone goes to $LK_DIR on ext4, and the Windows copy stays a read-only
# reference.
#
# What it produces
# ----------------
#   $LK_DIR/build-k39tv1_bsp_1g/lk.img
#
# That is the flashable bootloader image: the raw LK binary with the MediaTek
# header applied from img_hdr_lk.cfg. The `-sign.img` variant that `make all`
# also builds is deliberately skipped; the handset is unlocked (orange state),
# so LK is not verified and a signed image buys nothing.

set -euo pipefail

LK_REPO="https://github.com/svoboda18/lk.git"
LK_COMMIT="${LK_COMMIT:-37ec8bcbc4361c0e267617f517d154656804c17a}"
PROJECT="k39tv1_bsp_1g"
LK_DIR="${LK_DIR:-$HOME/vortexos/lk}"

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PATCH_TOOL="$REPO_DIR/tools/patch-lk.py"
VBOOT="$LK_DIR/platform/common/boot/vboot_state.c"

STOCK=0
for arg in "$@"; do
    case "$arg" in
        --stock) STOCK=1 ;;
        -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
        *) echo "unknown argument: $arg"; exit 1 ;;
    esac
done

say() { printf '\n== %s ==\n' "$*"; }
die() { printf '\nerror: %s\n' "$*" >&2; exit 1; }

# ----------------------------------------------------------------- 1. platform
say "platform"
[ "$(uname -s)" = "Linux" ] || die "this must run inside WSL or Linux, not Windows"

ABS_DIR="$(readlink -f "$LK_DIR" 2>/dev/null || echo "$LK_DIR")"
case "$ABS_DIR" in
    /mnt/*)
        die "$ABS_DIR is on a Windows drive.
     The bundled toolchain needs the executable bit and LF endings, and NTFS
     cannot represent case-colliding kernel filenames. Set LK_DIR to a path on
     ext4, for example:
         LK_DIR=~/vortexos/lk bash tools/build-lk.sh"
        ;;
esac
command -v make >/dev/null || die "make is missing: sudo apt-get install -y build-essential"
command -v python3 >/dev/null || die "python3 is missing"
command -v git >/dev/null || die "git is missing"

# --------------------------------------------------------------- 2. get source
say "source"
if [ -d "$LK_DIR/.git" ]; then
    echo "reusing existing tree: $LK_DIR"
else
    mkdir -p "$(dirname "$LK_DIR")"
    echo "cloning $LK_REPO"
    git clone --filter=blob:none "$LK_REPO" "$LK_DIR"
    git -C "$LK_DIR" checkout --detach "$LK_COMMIT"
fi

[ -f "$LK_DIR/project/$PROJECT.mk" ] || die "project/$PROJECT.mk not present; wrong tree?"
[ -f "$VBOOT" ] || die "vboot_state.c not found at $VBOOT"

# ------------------------------------------------------------ 3. bundled tools
say "bundled toolchain"
CC_BIN="$LK_DIR/gcc/bin/arm-linux-androideabi-gcc"
if [ -x "$CC_BIN" ]; then
    if "$CC_BIN" --version >/dev/null 2>&1; then
        "$CC_BIN" --version | head -1
    else
        echo "the bundled gcc exists but will not run -- almost certainly missing 32-bit libs."
        echo "fix with:"
        echo "    sudo dpkg --add-architecture i386"
        echo "    sudo apt-get update"
        echo "    sudo apt-get install -y libc6:i386 libstdc++6:i386 zlib1g:i386"
        die "32-bit runtime missing"
    fi
else
    die "no executable at $CC_BIN
     If this tree came from a Windows checkout, the execute bit was lost.
     Clone it again inside WSL instead of copying it from /mnt/c."
fi

# ------------------------------------------------------------------ 4. patch it
say "orange state"
if [ "$STOCK" -eq 1 ]; then
    echo "--stock given: leaving the warning in place (for comparison only)"
else
    python3 "$PATCH_TOOL" "$VBOOT"

    # Assert the outcome rather than trusting the tool's exit code. A build that
    # silently kept the warning would look like a success and then still show
    # the scare screen on the phone.
    if grep -q 'video_printf("Orange State' "$VBOOT"; then
        die "the warning is still drawn in $VBOOT"
    fi
    grep -q 'VortexOS: an unlocked device' "$VBOOT" \
        || die "patch marker missing; the edit did not take"

    # The whole point is to keep the state truthful, so confirm the cmdline
    # path still reports orange.
    grep -q 'androidboot.verifiedbootstate=orange' "$VBOOT" \
        || die "set_boot_state_to_cmdline() no longer reports orange -- revert"
    echo "verified: warning removed, verifiedbootstate=orange still reported"
fi

# ------------------------------------------------------------------- 5. build
say "build"
cd "$LK_DIR"
JOBS="$(nproc 2>/dev/null || echo 4)"
echo "make $PROJECT  (jobs=$JOBS)"
make "$PROJECT" "build-$PROJECT/lk.img" -j"$JOBS"

OUT="$LK_DIR/build-$PROJECT/lk.img"
[ -f "$OUT" ] || die "build reported success but $OUT is missing"

say "result"
ls -l "$OUT"
sha256sum "$OUT"
echo
echo "flashable image: $OUT"
echo "compare against the live partition before flashing; see docs/LK-BUILD.md"
