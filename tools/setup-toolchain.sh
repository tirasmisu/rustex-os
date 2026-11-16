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

echo "== base build deps =="
sudo apt-get install -y \
    build-essential git curl wget unzip \
    bc bison flex libssl-dev libelf-dev \
    python3 python3-pip \
    cpio rsync kmod \
    device-tree-compiler \
    gcc-arm-linux-gnueabi \
    gcc-arm-none-eabi \
    binutils-arm-none-eabi \
    gcc-multilib

echo "== versions =="
gcc-arm-linux-gnueabi 2>/dev/null || true
arm-linux-gnueabi-gcc --version | head -1
arm-none-eabi-gcc --version | head -1
dtc --version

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
