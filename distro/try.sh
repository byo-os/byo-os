#!/bin/sh
# Start a disc of build.sh in a virtual machine, with QEMU.
#
#   distro/try.sh [file.iso] [options]
#
#   --bios        as an old computer, instead of UEFI
#   --disk        start from the disk that was installed on before, without the disc
#   --new-disk    throw that disk away first
#   --headless    without a window. The screen is at 127.0.0.1:5905 for VNC, and the monitor of QEMU in distro/out/try/monitor
#   anything after -- goes to QEMU
#
# Without a file, it is the newest one in distro/out.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
iso= firmware=uefi from=disc display= new=
while [ $# -gt 0 ]; do
  case $1 in
    --bios) firmware=bios ;;
    --disk) from=disk ;;
    --new-disk) new=yes ;;
    --headless) display=none ;;
    --) shift; break ;;
    -*) sed -n '2,/^set -eu/p' "$0" | sed -e '/^set/d' -e 's/^# \{0,1\}//'; exit 2 ;;
    *) iso=$1 ;;
  esac
  shift
done
# What is left is for QEMU.
# shellcheck disable=SC2012
[ -n "$iso" ] || iso=$(ls -t "$here"/out/*.iso 2>/dev/null | head -n 1)
[ -n "$iso" ] || [ "$from" = disk ] || { echo "There is no disc yet. distro/build.sh makes one." >&2; exit 1; }

case ${iso:-$(uname -m)} in
  *arm64* | *aarch64*) processor=aarch64 ;;
  *) processor=x86_64 ;;
esac
mine=$(uname -m | sed 's/^arm64$/aarch64/')
qemu=qemu-system-$processor
command -v "$qemu" >/dev/null || { echo "This needs $qemu. On a Mac: brew install qemu" >&2; exit 1; }

state=$here/out/try
mkdir -p "$state"
[ -z "$new" ] || rm -f "$state/disk.qcow2" "$state/variables.fd"
[ -f "$state/disk.qcow2" ] || qemu-img create -q -f qcow2 "$state/disk.qcow2" 40G

set -- -m 4G -smp 4 -device virtio-net-pci,netdev=net -netdev user,id=net -device qemu-xhci -device usb-kbd -device usb-tablet \
  -drive "if=virtio,file=$state/disk.qcow2,format=qcow2,discard=unmap" -monitor "unix:$state/monitor,server,nowait" \
  -serial "file:$state/serial.log" "$@"
# The fastest way that this computer has. Another processor has to be emulated.
if [ "$processor" = "$mine" ] && [ -w /dev/kvm ]; then
  set -- -accel kvm -cpu host "$@"
elif [ "$processor" = "$mine" ] && [ "$(uname -s)" = Darwin ]; then
  set -- -accel hvf -cpu host "$@"
else
  echo "There is nothing here that makes it fast, so it takes a few minutes to start"
  set -- -accel tcg,thread=multi -cpu max "$@"
fi
if [ "$processor" = aarch64 ]; then
  set -- -machine virt -device virtio-gpu-pci "$@"
  firmware=uefi
else
  # The BIOS of virtio-vga gives GRUB no picture.
  card=virtio-vga
  [ "$firmware" != bios ] || card=VGA
  set -- -machine q35 -device "$card" "$@"
fi
if [ "$firmware" = uefi ]; then
  code= empty=
  for folder in "$(dirname "$(command -v "$qemu")")/../share/qemu" /usr/share/OVMF /usr/share/edk2/x64 /usr/share/AAVMF /opt/homebrew/share/qemu; do
    for pair in "edk2-$processor-code.fd edk2-$([ $processor = x86_64 ] && echo i386 || echo arm)-vars.fd" \
      "$([ $processor = x86_64 ] && echo "OVMF_CODE_4M.fd OVMF_VARS_4M.fd" || echo "AAVMF_CODE.fd AAVMF_VARS.fd")" \
      "OVMF_CODE.4m.fd OVMF_VARS.4m.fd"; do
      if [ -z "$code" ] && [ -f "$folder/${pair% *}" ] && [ -f "$folder/${pair#* }" ]; then
        code=$folder/${pair% *} empty=$folder/${pair#* }
      fi
    done
  done
  [ -n "$code" ] || { echo "There is no UEFI firmware for QEMU here (ovmf or edk2). Say --bios to do without." >&2; exit 1; }
  [ -f "$state/variables.fd" ] || cp "$empty" "$state/variables.fd"
  chmod u+w "$state/variables.fd"
  set -- -drive "if=pflash,format=raw,readonly=on,file=$code" -drive "if=pflash,format=raw,file=$state/variables.fd" "$@"
fi
[ "$from" = disk ] || set -- "$@" -drive "if=none,id=stick,file=$iso,format=raw,readonly=on" -device usb-storage,drive=stick,bootindex=0
[ -z "$display" ] || set -- -display none -vnc 127.0.0.1:5 "$@"
exec "$qemu" "$@"
