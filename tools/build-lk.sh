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
if [ ! -x "$CC_BIN" ]; then
    die "no executable at $CC_BIN
     If this tree came from a Windows checkout the execute bit was lost.
     Clone it again inside WSL instead of copying it from /mnt/c."
fi

# The toolchain is not what it looks like. `arm-linux-androideabi-gcc` is a
# small Python script (an AOSP-style wrapper) whose shebang is
#     #!/usr/bin/python
# and which execs a real prebuilt compiler named after a UUID. Two things follow:
#
#   * Ubuntu ships no /usr/bin/python at all, so the wrapper dies with
#     "bad interpreter: No such file or directory". That message points at the
#     script, not at a missing compiler, and reads like a broken tree.
#   * The prebuilt compilers are ELF 64-bit x86-64, so the usual advice about
#     installing libc6:i386 / libstdc++:i386 is simply wrong here. (Earlier
#     documentation in this repo claimed otherwise; verified and corrected.)
#
# `python-is-python3` provides the missing interpreter name.
if ! "$CC_BIN" --version >/dev/null 2>&1; then
    if head -1 "$CC_BIN" 2>/dev/null | grep -q '/usr/bin/python$' \
       && [ ! -e /usr/bin/python ]; then
        echo "the wrapper needs /usr/bin/python, which Ubuntu does not ship."
        echo "installing python-is-python3 ..."
        apt-get install -y python-is-python3 >/dev/null 2>&1 \
            || die "could not install python-is-python3 (try: sudo apt-get install -y python-is-python3)"
    fi
fi

if "$CC_BIN" --version >/dev/null 2>&1; then
    "$CC_BIN" --version | head -1
else
    die "the bundled compiler still will not run:
         $CC_BIN
     Run it by hand to see the real error; it is usually a wrapper shebang or a
     missing ELF interpreter."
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

# The generator that turns the .dws board file into GPIO/EINT/PMIC/keypad
# headers is Python 2 vendor code. Ubuntu ships no Python 2, so it must be
# adapted before make runs. See tools/patch-lk-py3.py for why this is a shim
# rather than 142 rewritten call sites.
if [ -f "$REPO_DIR/tools/patch-lk-py3.py" ]; then
    python3 "$REPO_DIR/tools/patch-lk-py3.py" "$LK_DIR"
else
    die "missing tools/patch-lk-py3.py; DrvGen cannot run on python3 without it"
fi

# No LCM driver exists in this tree for a 240x320 DBI panel, and disp_lcm.c
# supports a zero-driver build. Make that state explicit instead of leaving the
# board config naming a panel that is not compiled in.
if [ -f "$REPO_DIR/tools/patch-lk-lcm.py" ]; then
    python3 "$REPO_DIR/tools/patch-lk-lcm.py" "$LK_DIR"
else
    die "missing tools/patch-lk-lcm.py; LK will not link without it"
fi

# A failed DrvGen leaves a zero-length header behind. make then sees the target
# as newer than its dependencies and never regenerates it, so the build proceeds
# with empty GPIO/EINT/PMIC tables and fails much later with confusing errors
# like "'MT65XX_FACTORY_KEY' undeclared". Delete only the empty ones, so a
# healthy incremental build is still incremental.
if [ -d "$LK_DIR/build-$PROJECT/inc" ]; then
    empty=$(find "$LK_DIR/build-$PROJECT/inc" -maxdepth 1 -type f -size 0 | wc -l)
    if [ "$empty" -gt 0 ]; then
        echo "removing $empty zero-length generated header(s) from an earlier failed run"
        find "$LK_DIR/build-$PROJECT/inc" -maxdepth 1 -type f -size 0 -delete
    fi
fi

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
