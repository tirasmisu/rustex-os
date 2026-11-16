# Install the build toolchain inside WSL.
#
# Run this INSIDE WSL Ubuntu, after `wsl --install -d Ubuntu` and a reboot:
#
#   wsl -d Ubuntu -e bash /mnt/c/Users/edu09/Documents/VortexOS/tools/setup-toolchain.sh
#
# Two toolchains are needed and they are different things:
#   * gcc-arm-linux-gnueabi  -> ARM32 Linux kernel (MT6739 is 32-bit only)
#   * gcc-arm-none-eabi      -> bare-metal LK bootloader
# Do not use aarch64 or arm64 cross compilers: the phone has no 64-bit userspace.

set -euo pipefail

echo "== arch =="
uname -m

if [ "$(uname -m)" = "aarch64" ]; then
    echo "WARNING: WSL is running arm64. The build containers here assume x86_64."
    echo "         Native arm64 builds work but are not what the docs assume."
fi

echo "== apt update =="
sudo apt-get update -y

# gcc-multilib is deliberately absent.
#
# It cannot coexist with gcc-arm-linux-gnueabi: the cross package depends on
# gcc-N-arm-linux-gnueabi, which declares "Conflicts: gcc-multilib". Asking for
# both makes apt fail with
#
#   E: Unable to satisfy dependencies. Reached two conflicting assignments
#
# and because apt refuses the whole transaction, every other package fails too,
# which reads like a dozen unrelated dependency errors. Nothing here needs
# multilib: the kernel cross compiler already emits 32-bit ARM from a 64-bit
# host, and the LK toolchain problem is solved separately below.

echo "== base build deps =="
sudo apt-get install -y \
    build-essential git curl wget unzip \
    bc bison flex libssl-dev libelf-dev \
    python3 python3-pip \
    cpio rsync kmod \
    device-tree-compiler \
    gcc-arm-linux-gnueabi \
    gcc-arm-none-eabi \
    binutils-arm-none-eabi

echo "== versions =="
arm-linux-gnueabi-gcc --version | head -1
arm-none-eabi-gcc --version | head -1
dtc --version

# LK ships its own toolchain in gcc/bin/arm-linux-androideabi-*, built for a
# 32-bit x86 host. On a 64-bit-only Ubuntu it fails to execute with a bare
# "No such file or directory", which looks like a missing file rather than a
# missing runtime. Enable i386 and install the loaders.
echo
echo "== 32-bit runtime for the LK toolchain =="
sudo dpkg --add-architecture i386
sudo apt-get update -y
sudo apt-get install -y --no-install-recommends \
    libc6:i386 libstdc++6:i386 zlib1g:i386 || \
    echo "  (i386 runtime install failed; the LK build will report it)"

# The stock kernel was built with clang, not GCC:
#   Android (6443078 based on r383902) clang version 11.0.1, LLD 11.0.1
# To reproduce the shipped code layout, use the same compiler family. AOSP ships
# it as clang-r383902 (android11-release). ~600 MB download, so it is opt-in:
#   fetch-clang11
echo
echo "== clang 11 (opt-in) =="
cat >/usr/local/bin/fetch-clang11 <<'SCRIPT'
#!/bin/bash
set -euo pipefail
DEST=${1:-/opt/clang-r383902}
URL=https://android.googlesource.com/platform/prebuilts/clang/host/linux-x86/+archive/refs/heads/android11-release/clang-r383902.tar.gz
if [ -d "$DEST" ]; then echo "already at $DEST"; exit 0; fi
sudo mkdir -p "$DEST"
echo "downloading clang-r383902 (~600 MB) ..."
curl -L "$URL" | sudo tar -xz -C "$DEST"
echo "installed. add to PATH:"
echo "  export PATH=$DEST/bin:\$PATH"
echo "then build with:  make LLVM=1 CC=clang LD=ld.lld ..."
SCRIPT
sudo chmod +x /usr/local/bin/fetch-clang11
echo "  run 'fetch-clang11' inside WSL to match the vendor compiler (clang 11 / LLD)"

echo
echo "== python bits for the repo tools =="
python3 -m pip install --quiet pyusb pycryptodome capstone || \
    echo "  (pip install failed; the repo tools still run from Windows python)"

cat <<'EOF'

Done.

Verify from Windows:
  wsl -d Ubuntu -e arm-linux-gnueabi-gcc --version
  wsl -d Ubuntu -e arm-none-eabi-gcc --version

Notes
  * The kernel is 32-bit: always use ARCH=arm and CROSS_COMPILE=arm-linux-gnueabi-.
  * LK generally wants an older GCC (4.9-6 era) than Ubuntu ships. Newer GCC
    often still links it but may warn or miscompile; if the LK build fails on
    warnings, add -Wno-error or fetch an older toolchain into /opt.
  * Windows line endings break the kernel build. Keep sources inside WSL
    (~/vortexos) rather than under /mnt/c, or set core.autocrlf=false.
EOF
