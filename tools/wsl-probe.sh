#!/usr/bin/env bash
# Probe: what can this WSL box actually build an arm32 4.14 kernel with?
set -u
export HOME=/root
. /etc/os-release
echo "distro: $PRETTY_NAME"

echo
echo "=== installed cross compilers ==="
for c in arm-linux-gnueabi-gcc arm-linux-gnueabihf-gcc arm-none-eabi-gcc; do
  if command -v "$c" >/dev/null 2>&1; then
    printf '%-26s %s\n' "$c" "$("$c" -dumpversion)"
  fi
done

echo
echo "=== apt candidates for older arm cross gcc ==="
for v in 6 7 8 9 10 11 12 13; do
  for t in arm-linux-gnueabi arm-linux-gnueabihf; do
    cand=$(apt-cache policy "gcc-$v-$t" 2>/dev/null | awk '/Candidate:/{print $2}')
    [ -n "${cand:-}" ] && [ "$cand" != "(none)" ] && printf '%-30s %s\n' "gcc-$v-$t" "$cand"
  done
done

echo
echo "=== arm32 kernel trees staged ==="
ls -d /root/vortexos/kernel/*/ 2>/dev/null

echo
echo "=== free space / cpu ==="
df -h / | tail -1
nproc
