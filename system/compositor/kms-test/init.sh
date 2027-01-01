#!/bin/sh
# The first program in the virtual machine of run.py
export PATH=/bin LD_LIBRARY_PATH=/lib XDG_RUNTIME_DIR=/run HOME=/root
mkdir -p /proc /sys /dev /run /tmp /root
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
mkdir -p /dev/pts && mount -t devpts pts /dev/pts
for module in $(cat /modules); do
  insmod "/lib/modules/$module" 2>/dev/null
done
for word in $(cat /proc/cmdline); do
  case $word in
    byo.*=*) export "BYO_TEST_$(echo "${word%%=*}" | cut -c5- | tr a-z A-Z)=$(echo "${word#*=}" | tr , ' ')" ;;
  esac
done
for name in $BYO_TEST_ENV; do export "${name?}"; done
# Shells to switch to
for n in 2 3; do
  (while :; do setsid sh -c "echo \"This is console $n\"; exec sh -i" </dev/tty$n >/dev/tty$n 2>&1; done) &
done
echo "byo-test: $(cat /sys/class/graphics/fb0/name 2>/dev/null) $(ls /dev/dri 2>/dev/null)" >/dev/ttyS0
sed -i "s|^args = \[\]|args = [$(for a in $BYO_TEST_ARGS; do printf '"%s",' "$a"; done)]|" /system.toml
export BYO_CONFIG=/system.toml BYO_ASSETS=/assets RUST_LOG=${BYO_TEST_LOG:-info}
if [ -n "$BYO_TEST_UDEV" ]; then
  systemd-udevd --daemon && udevadm trigger && udevadm settle
fi
if [ -n "$BYO_TEST_SEATD" ]; then
  seatd >/dev/ttyS0 2>&1 &
  while [ ! -S /run/seatd.sock ]; do sleep 0.1; done
fi
# Whoever reads from ttyS1 can run commands here.
setsid sh </dev/ttyS1 >/dev/ttyS1 2>&1 &
setsid sh -c 'exec byo-orchestrator' </dev/tty1 >/dev/tty1 2>/dev/ttyS0
echo "byo-test: it has ended with $?" >/dev/ttyS0
while :; do sleep 100; done
