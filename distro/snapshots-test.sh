#!/bin/bash
# Try common/system/usr/lib/byo-os/snapshots with a real btrfs file system in a file, in a container that goes away:
#
#   distro/snapshots-test.sh          needs Docker, and btrfs in the kernel
set -eu
here=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" != inside ]; then
  for layout in one two; do
    docker run --rm --privileged --volume "$here:/distro:ro" "${IMAGE:-byo-distro-ubuntu-amd64}" /distro/snapshots-test.sh inside "$layout"
  done
  exit
fi

layout=$2
command -v mkfs.btrfs >/dev/null || { apt-get -qq update && apt-get -qq install -y btrfs-progs; } >/dev/null 2>&1
fail() { echo "$layout: $*" >&2; exit 1; }
same() { [ "$1" = "$2" ] || fail "“$1” instead of “$2”"; }

loops=
trap 'umount -R /system /disk 2>/dev/null; for loop in $loops; do losetup -d "$loop"; done' EXIT
truncate -s 8G /disk.img
mkfs.btrfs -q /disk.img
disk=$(losetup --find --show /disk.img)
loops=$disk
mkdir /disk /system
mount "$disk" /disk
btrfs -q subvolume create /disk/@
mount -o subvol=@ "$disk" /system
cp -a /usr /etc /var /bin /sbin /lib /lib64 /system/
mkdir -p /system/{proc,sys,dev,run,boot} /system/usr/lib/byo-os /system/usr/lib/modules/1.0
for folder in proc sys dev; do mount --rbind "/$folder" "/system/$folder"; done
mount -t tmpfs tmpfs /system/run
install -m755 /distro/common/system/usr/lib/byo-os/snapshots /system/usr/lib/byo-os/
printf '#!/bin/sh\n' >/system/usr/sbin/grub-mkconfig
chmod 755 /system/usr/sbin/grub-mkconfig
echo 'UUID=1 / btrfs subvol=@,compress=zstd 0 0' >/system/etc/fstab

kernels=/@/boot
if [ "$layout" = two ]; then
  # As with encryption
  kernels=
  truncate -s 900M /boot.img
  mkfs.ext4 -q /boot.img
  boot=$(losetup --find --show /boot.img)
  loops="$disk $boot"
  mount "$boot" /system/boot
fi
mkdir -p /system/boot/grub
echo one >/system/boot/vmlinuz-1.0
echo one >/system/boot/initrd.img-1.0
printf "menuentry 'System' --class x {\n\trecordfail\n\tlinux\t$kernels/vmlinuz-1.0 root=UUID=1 ro rootflags=subvol=@  quiet\n\tinitrd\t$kernels/initrd.img-1.0\n}\n" \
  >/system/boot/grub/grub.cfg
echo "BOOT_IMAGE=(hd0,gpt2)$kernels/vmlinuz-1.0 root=UUID=1" >/cmdline
mount --bind /cmdline /system/proc/cmdline
snapshots() { chroot /system /usr/lib/byo-os/snapshots "$@"; }

echo before >/system/etc/state
snapshots before-update
first=$(snapshots list)
[ -n "$first" ] || fail "there is no snapshot"
menu=$(cat /system/boot/grub/snapshots.cfg)
grep -q "rootflags=subvol=@snapshots/$first  quiet" <<<"$menu" || fail "$menu"
! grep -q recordfail <<<"$menu" || fail "$menu"
for file in $(awk '$1 == "linux" || $1 == "initrd" { print $2 }' <<<"$menu"); do
  [ "$layout" = one ] && file=/disk$file || file=/system/boot$file
  same "$(cat "$file")" one
done

echo after >/system/etc/state
echo two >/system/boot/vmlinuz-2.0
snapshots before-update
same "$(snapshots list)" "$first"
same "$(cat "/disk/@snapshots/$first/etc/state")" before

# Names are minutes.
while [ "$(date +%Y-%m-%d_%H-%M)" = "$first" ]; do sleep 1; done
snapshots restore "$first" 2>/dev/null
same "$(cat /disk/@/etc/state) $(cat /disk/@/etc/fstab)" 'before UUID=1 / btrfs subvol=@,compress=zstd 0 0'
replaced=$(snapshots list | head -1)
[ "$replaced" != "$first" ] || fail "what was replaced is gone"
same "$(cat "/disk/@snapshots/$replaced/etc/state")" after
grep -q "subvol=@snapshots/$replaced," "/disk/@snapshots/$replaced/etc/fstab" || fail "what was replaced doesn’t know where it is"
[ "$layout" = one ] && boot=/disk/@/boot || boot=/system/boot
same "$(cd "$boot" && ls -d vmlinuz-*)" vmlinuz-1.0
same "$(grep -c menuentry "$boot/grub/snapshots.cfg")" 2
echo "$layout: all right"
