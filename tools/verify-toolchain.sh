#!/usr/bin/env bash
#
# verify-toolchain.sh -- prove the build environment is actually usable.
#
# "the package installed" is not the same as "the compiler runs". This checks
# the things that have already gone wrong here:
#
#   * a tool present in PATH but broken (missing 32-bit runtime -> "No such
#     file or directory" when the file plainly exists)
#   * CRLF in a shell script, which breaks the shebang and every recipe
#   * case-sensitive storage, without which a kernel tree corrupts silently
#   * i386 support, needed by the LK toolchain that ships in the tree
#
# Run inside WSL:
#   bash tools/verify-toolchain.sh

set -uo pipefail

pass=0
fail=0

ok()   { printf '  %-34s %s\n' "$1" "$2"; pass=$((pass + 1)); }
bad()  { printf '  %-34s %s\n' "$1" "$2"; fail=$((fail + 1)); }

echo "== host =="
printf '  %-34s %s\n' "kernel"      "$(uname -sr)"
printf '  %-34s %s\n' "arch"        "$(uname -m)"

# A 64-bit host is expected. Warn but do not fail: cross compilers emitting
# 32-bit ARM work either way.
[ "$(uname -m)" = "x86_64" ] || echo "  note: not x86_64; the LK bundled toolchain is 32-bit x86"

echo
echo "== compilers =="
check_tool() {
    local name="$1" pattern="$2"
    if ! command -v "$name" >/dev/null 2>&1; then
        bad "$name" "MISSING"
        return
    fi
    # Actually execute it. A tool can be listed and still fail to load.
    local out
    if out="$("$name" --version 2>&1 | head -1)"; then
        if [ -n "$pattern" ] && ! printf '%s' "$out" | grep -qE "$pattern"; then
            bad "$name" "runs but unexpected: $out"
        else
            ok "$name" "$out"
        fi
    else
        bad "$name" "present but will not run"
    fi
}

check_tool arm-linux-gnueabi-gcc 'arm|GCC'
check_tool arm-none-eabi-gcc 'arm|GCC'
check_tool make ''
check_tool bison ''
check_tool flex ''
check_tool dtc ''
check_tool python3 'Python'
check_tool git 'git'
check_tool bc ''

echo
echo "== 32-bit runtime (for LK's bundled arm-linux-androideabi) =="
if [ -e /lib/ld-linux.so.2 ] || [ -e /lib32/ld-linux.so.2 ] || [ -e /usr/lib32/ld-linux.so.2 ]; then
    ok "ld-linux.so.2" "present"
else
    bad "ld-linux.so.2" "missing -- LK toolchain cannot execute"
    echo "        fix: sudo dpkg --add-architecture i386"
    echo "             sudo apt-get update"
    echo "             sudo apt-get install -y libc6:i386 libstdc++6:i386 zlib1g:i386"
fi

echo
echo "== case-sensitive storage =="
tmp="$(mktemp -d)"
( cd "$tmp" && touch xt_MARK.h xt_mark.h 2>/dev/null )
n="$(ls -1 "$tmp" 2>/dev/null | wc -l)"
rm -rf "$tmp"
if [ "$n" -eq 2 ]; then
    ok "two files differing by case" "coexist (safe for kernel trees)"
else
    bad "two files differing by case" "collapsed to $n (do not build here)"
fi

echo
echo "== line endings =="
# A CRLF script fails with a shebang of "#!/usr/bin/env bash\r".
crlf=0
for f in tools/*.sh; do
    [ -f "$f" ] || continue
    if grep -qU $'\r' "$f" 2>/dev/null; then
        crlf=$((crlf + 1))
        echo "        CRLF: $f"
    fi
done
if [ "$crlf" -eq 0 ]; then
    ok "shell scripts" "LF"
else
    bad "shell scripts" "$crlf file(s) have CRLF"
fi

echo
echo "== python modules used by repo tools =="
for m in capstone construct; do
    if python3 -c "import $m" 2>/dev/null; then
        ok "python3 -c 'import $m'" "ok"
    else
        bad "python3 -c 'import $m'" "not installed (Windows python still has it)"
    fi
done

echo
if [ "$fail" -eq 0 ]; then
    echo "TOOLCHAIN OK ($pass checks)"
    exit 0
fi
echo "TOOLCHAIN INCOMPLETE ($pass ok, $fail failed)"
exit 1
