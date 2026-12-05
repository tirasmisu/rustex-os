# Boot the real Vortex OS (vortex-init + vortex-fb) in QEMU.
# The window is the phone panel. The keyboard is the keypad.
# This does not flash the handset.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$ramdisk = Join-Path $root "build\ramdisk-os.cpio"
if (-not (Test-Path $ramdisk)) {
    Write-Error "missing $ramdisk"
}

wsl -e bash -lc @"
exec qemu-system-arm \
  -M virt,highmem=off -cpu cortex-a15 -m 512 \
  -kernel /root/vortexos/emu-kernel/linux-6.6.58/arch/arm/boot/zImage \
  -initrd /mnt/c/Users/edu09/Documents/VortexOS/build/ramdisk-os.cpio \
  -append 'console=ttyAMA0 rdinit=/init' \
  -device virtio-gpu-pci,xres=240,yres=320 \
  -device virtio-keyboard-pci \
  -display sdl,gl=off \
  -serial file:/tmp/vortex-os.log
"@
