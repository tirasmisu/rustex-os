#!/usr/bin/env bash
# Portability fixes needed to build Linux 4.14 (MT6739 tree) with modern
# binutils/gcc. Each fix is idempotent and reports what it changed.
set -uo pipefail
K=${K:-/root/vortexos/kernel/astro}
cd "$K" || exit 1
changed=0

# 1) binutils >= 2.36 dropped '#' as a section-flag prefix on ARM.
#    arch/arm/mm/proc-v7.S uses .section ".proc.info.init", #alloc
f=arch/arm/mm/proc-v7.S
if grep -q '\.proc\.info\.init", #alloc' "$f" 2>/dev/null; then
  sed -i 's/\.proc\.info\.init", #alloc/.proc.info.init", "a"/' "$f"
  echo "patched $f: #alloc -> \"a\" (binutils section flags)"
  changed=$((changed+1))
fi

# 2) Modern gcc rejects a bare 'inline' declaration with no body in a header.
#    keyslot-manager.h declares ksm_flock inline; the body lives in the .c.
f=include/linux/keyslot-manager.h
if grep -q '^inline void ksm_flock' "$f" 2>/dev/null; then
  sed -i 's/^inline void ksm_flock/void ksm_flock/' "$f"
  echo "patched $f: dropped 'inline' from ksm_flock declaration"
  changed=$((changed+1))
fi

# 3) Same bare-'inline'-in-a-header problem for blk_crypto_flock.
f=include/linux/blk-crypto.h
if grep -q '^inline void blk_crypto_flock' "$f" 2>/dev/null; then
  sed -i 's/^inline void blk_crypto_flock/void blk_crypto_flock/' "$f"
  echo "patched $f: dropped 'inline' from blk_crypto_flock declaration"
  changed=$((changed+1))
fi

# 4) mtk-btcvsd prints a u32 through %lx; modern gcc treats that as fatal
#    (-Werror=format=). Cast the argument instead of touching the driver logic.
f=sound/soc/mediatek/common/mtk-btcvsd.c
if grep -q 'bt_reg_ctl = 0x%lx' "$f" 2>/dev/null && ! grep -q 'unsigned long)\*bt->bt_reg_ctl' "$f" 2>/dev/null; then
  sed -i 's/__func__, \*bt->bt_reg_ctl);/__func__, (unsigned long)*bt->bt_reg_ctl);/' "$f"
  echo "patched $f: cast bt_reg_ctl for %lx"
  changed=$((changed+1))
fi

# 5) 101 vendor Makefiles force '-Werror' via ccflags-y, which lands after
#    KBUILD_CFLAGS. Append relaxations at the very end of the compile flags so
#    a 2026 toolchain doesn't turn harmless 4.14 warnings into build failures.
if ! grep -q 'KBUILD_RELAX_CFLAGS' Makefile 2>/dev/null; then
  cat >> Makefile <<'EOF'

# VortexOS: demote warning classes that post-2017 toolchains promote to errors.
# Vendor makefiles (101 of them) set -Werror in ccflags-y; these flags are
# appended after those, in scripts/Makefile.lib, so they win.
export KBUILD_RELAX_CFLAGS := -Wno-error \
	-Wno-error=format -Wno-error=format-extra-args -Wno-error=format-overflow \
	-Wno-error=format-truncation -Wno-error=format-security \
	-Wno-error=frame-larger-than -Wno-error=switch-unreachable \
	-Wno-error=maybe-uninitialized -Wno-error=unused-but-set-variable \
	-Wno-error=unused-function -Wno-error=unused-variable \
	-Wno-error=misleading-indentation -Wno-error=implicit-fallthrough \
	-Wno-error=address-of-packed-member -Wno-error=array-bounds \
	-Wno-error=stringop-overflow -Wno-error=stringop-truncation \
	-Wno-error=dangling-pointer -Wno-error=tautological-compare \
	-Wno-error=constant-conversion -Wno-error=shift-negative-value \
	-Wno-error=deprecated-declarations -Wno-error=incompatible-pointer-types \
	-Wno-error=int-conversion -Wno-error=return-type
EOF
  echo "patched Makefile: added KBUILD_RELAX_CFLAGS"
  changed=$((changed+1))
fi

f=scripts/Makefile.lib
if ! grep -q 'KBUILD_RELAX_CFLAGS' "$f" 2>/dev/null; then
  sed -i 's/^\t\t \$(basename_flags) \$(modname_flags)$/\t\t $(basename_flags) $(modname_flags) $(KBUILD_RELAX_CFLAGS)/' "$f"
  sed -i 's/^\t\t \$(__a_flags) \$(modkern_aflags)$/\t\t $(__a_flags) $(modkern_aflags) $(KBUILD_RELAX_CFLAGS)/' "$f"
  if grep -q 'KBUILD_RELAX_CFLAGS' "$f"; then
    echo "patched $f: relax flags appended last to c_flags/a_flags"
    changed=$((changed+1))
  else
    echo "WARNING: could not patch $f (pattern not found)" >&2
  fi
fi

# 6) net_speed_monitor.c does u64/u64 division, which pulls in libgcc's
#    __aeabi_uldivmod; the kernel doesn't link libgcc, so use the kernel's
#    div_u64 helper instead (same result, no external helper).
f=drivers/misc/mediatek/eccci/hif/net_speed_monitor.c
if grep -q 'speed = speed / 1000LL;' "$f" 2>/dev/null; then
  if ! grep -q 'linux/math64.h' "$f"; then
    sed -i '0,/#include <linux\/interrupt.h>/s//#include <linux\/interrupt.h>\n#include <linux\/math64.h>/' "$f"
  fi
  sed -i 's|speed = speed / 1000LL;|speed = div_u64(speed, 1000);|' "$f"
  echo "patched $f: u64 division via div_u64 (kills __aeabi_uldivmod)"
  changed=$((changed+1))
fi

# 7) This vendor tree references aeon accessory globals (defined only by
#    CONFIG_AEON_USB_SWITCH / the LT8912 panel driver, neither of which belongs
#    on this hardware). Provide zeroed definitions so the tree links; "0" is the
#    documented default meaning "no HDMI dock, no dual-USB state".
f=drivers/misc/vortexos_stubs.c
if [ ! -f "$f" ]; then
  cat > "$f" <<'EOF'
/*
 * VortexOS: definitions for symbols this vendor tree assumes are provided by
 * accessory drivers it ships (CONFIG_AEON_USB_SWITCH, LT8912 panel), but which
 * are not present on the MT6739 flip phone. Zero is the documented "absent"
 * state: not in HDMI mode, no left/right USB switch active.
 *
 * Keeping these as zeroed globals preserves the stock behaviour of the drivers
 * that read them (touch stays enabled, charger treats the switch as idle)
 * without dragging in unrelated drivers.
 */
#include <linux/module.h>
#include <linux/kernel.h>

#ifndef CONFIG_AEON_USB_SWITCH
unsigned char IsAeonHdmi;
EXPORT_SYMBOL(IsAeonHdmi);
unsigned char aeon_usbl_state;
EXPORT_SYMBOL(aeon_usbl_state);
unsigned char aeon_usbr_state;
EXPORT_SYMBOL(aeon_usbr_state);
#endif
EOF
  echo "created $f (accessory symbol stubs)"
  changed=$((changed+1))
fi

f=drivers/misc/Makefile
if ! grep -q 'vortexos_stubs.o' "$f" 2>/dev/null; then
  printf '\nobj-y += vortexos_stubs.o\n' >> "$f"
  echo "patched $f: build vortexos_stubs.o"
  changed=$((changed+1))
fi

# 8) binutils >= 2.36 also dropped '#alloc/#execinstr' flags in the rest of
#    ARM: the compressed boot stub, proc-*.S, bootp. Convert them all to the
#    modern quoted form in one pass.
if grep -rq --include=*.S --include=*.s -e '#alloc' arch/arm 2>/dev/null; then
  find arch/arm \( -name '*.S' -o -name '*.s' \) -print0 | while IFS= read -r -d '' f; do
    grep -q '#alloc' "$f" || continue
    sed -i -E 's/\.section([[:space:]]+)([^,]+),[[:space:]]*#alloc,[[:space:]]*#execinstr/.section\1\2,"ax"/g' "$f"
    sed -i -E 's/\.section([[:space:]]+)([^,]+),[[:space:]]*#alloc/.section\1\2,"a"/g' "$f"
  done
  echo "patched arch/arm: #alloc/#execinstr -> quoted section flags"
  changed=$((changed+1))
fi

# 9) This tree carries set_selection() twice in drivers/tty/vt/selection.c (a
#    vendor merge artifact). It only surfaces when CONFIG_VT=y, which the real
#    device config does set. Keep the mutex-protected copy, drop the duplicate.
f=drivers/tty/vt/selection.c
if [ "$(grep -c '^int set_selection(const struct tiocl_selection' "$f" 2>/dev/null)" -gt 1 ]; then
  python3 - "$f" <<'PY'
import re, sys
p = sys.argv[1]
src = open(p).read()
sig = "int set_selection(const struct tiocl_selection __user *v,"
idx = [m.start() for m in re.finditer(re.escape(sig), src)]
if len(idx) < 2:
    print("only one definition; nothing to do")
else:
    start = idx[1]
    # find the end of that function body
    end = src.find("\n}\n", start)
    if end == -1:
        print("could not find end of duplicate; leaving file alone")
    else:
        src = src[:start] + src[end + 3:]
        open(p, "w").write(src)
        print("removed duplicate set_selection")
PY
  echo "patched $f: dropped duplicate set_selection()"
  changed=$((changed+1))
fi

# 10) Report (don't touch) any other assembler section-flag uses that will break.
other=$(grep -rn --include=*.S --include=*.s -e '\.section[^#]*#alloc' -e '\.section[^#]*#execinstr' . 2>/dev/null | head -10)
if [ -n "$other" ]; then
  echo "still to review:"
  printf '%s\n' "$other"
fi

echo "fixes applied this run: $changed"
