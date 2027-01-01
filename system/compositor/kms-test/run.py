#!/usr/bin/env python3
"""Runs the compositor with --kms in a virtual machine, without a distribution around it. See KMS.md.

    run.py                      all tests
    run.py cirrus fbdev-vga16   only these
    run.py --list

It needs qemu-system-x86_64, busybox-static, cpio, zstd, and a kernel with its modules (Debian and Ubuntu: linux-image-generic).
Pictures and logs are in target/kms-test.
"""

import concurrent.futures
import gzip
import json
import os
import pathlib
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import zlib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent.parent
OUT = ROOT / "target/kms-test"
BIN = pathlib.Path(os.environ.get("BYO_BIN", ROOT / "target/debug"))
# What a test needs for screens and input. Those that are missing are built into the kernel.
MODULES = """bochs cirrus virtio-gpu virtio_input vkms radeon vga16fb psmouse hid-generic usbhid
 xhci-pci uhci-hcd hid-multitouch qxl vmwgfx cirrusfb aty128fb radeonfb uvesafb""".split()


def kernel():
    """The newest one with modules"""
    for path in sorted(pathlib.Path("/boot").glob("vmlinuz-*"), reverse=True):
        modules = pathlib.Path("/lib/modules") / path.name.removeprefix("vmlinuz-")
        if modules.is_dir():
            return path, modules
    sys.exit("There is no kernel with modules in /boot.")


def libraries(program):
    found = subprocess.run(["ldd", program], capture_output=True, text=True, check=False).stdout
    return re.findall(r"(/\S+) \(0x", found)


def build():
    """A file system with only what is needed"""
    image = OUT / "image"
    shutil.rmtree(image, ignore_errors=True)
    for folder in ["bin", "lib/modules", "lib64", "usr/share/X11", "etc"]:
        (image / folder).mkdir(parents=True)
    shutil.copy(shutil.which("busybox"), image / "bin/busybox")
    for name in subprocess.run(["busybox", "--list"], capture_output=True, text=True, check=True).stdout.split():
        if not (image / "bin" / name).exists():
            (image / "bin" / name).symlink_to("busybox")
    needed = set()
    if seatd := shutil.which("seatd", path="/usr/sbin:/usr/bin:/sbin"):
        shutil.copy(seatd, image / "bin/seatd")
        needed.update(libraries(seatd))
    # For libinput, which only takes devices that udev knows
    udev = pathlib.Path("/usr/lib/systemd/systemd-udevd")
    if udev.exists():
        for name, path in [("systemd-udevd", udev), ("udevadm", "/usr/bin/udevadm")]:
            shutil.copy(path, image / "bin" / name)
            needed.update(libraries(path))
        rules = image / "usr/lib/udev/rules.d"
        rules.mkdir(parents=True)
        for path in udev.parent.parent.glob("udev/rules.d/*"):
            if re.search("50-udev-default|60-evdev|60-input-id|70-mouse|70-touchpad|libinput", path.name):
                shutil.copy(path, rules)
        for path in udev.parent.parent.glob("udev/libinput*"):
            shutil.copy(path, image / "usr/lib/udev")
        if (quirks := pathlib.Path("/usr/share/libinput")).exists():
            shutil.copytree(quirks, image / "usr/share/libinput")
    for name in ["byo-compositor", "byo-orchestrator"] + os.environ.get("BYO_MORE", "").split():
        target = image / "bin" / name
        subprocess.run(["strip", "-o", target, BIN / name], check=True)
        needed.update(libraries(BIN / name))
    # Those are only loaded if they are there.
    cache = subprocess.run(["ldconfig", "-p"], capture_output=True, text=True, check=True).stdout
    for name in ["libxkbcommon.so.0", "libseat.so.1", "libinput.so.10", "libudev.so.1"]:
        for path in re.findall(rf"{re.escape(name)} .*=> (\S+)", cache)[:1]:
            needed.update([path, *libraries(path)])
    for path in needed:
        shutil.copy(path, image / "lib" / pathlib.Path(path).name)
    for path in image.glob("lib/ld-linux*"):
        (image / "lib64" / path.name).symlink_to(f"/lib/{path.name}")
    shutil.copytree("/usr/share/X11/xkb", image / "usr/share/X11/xkb", symlinks=True)
    (image / "usr/share/X11/locale").mkdir()
    for name in ["C", "en_US.UTF-8", "compose.dir", "locale.alias"]:
        path = pathlib.Path("/usr/share/X11/locale") / name
        if path.exists():
            (shutil.copytree if path.is_dir() else shutil.copy)(path, image / "usr/share/X11/locale" / name)
    shutil.copytree(ROOT / "assets/fonts", image / "assets/fonts")
    _, modules = kernel()
    order = []
    for module in MODULES:
        lines = subprocess.run(
            ["modprobe", "-S", modules.name, "--show-depends", module], capture_output=True, text=True, check=False
        ).stdout.splitlines()
        for line in lines:
            path = line.split()[1] if line.startswith("insmod") else None
            if path and path not in order:
                order.append(path)
    names = []
    for path in map(pathlib.Path, order):
        name = path.name.removesuffix(".zst").removesuffix(".xz").removesuffix(".gz")
        to = image / "lib/modules" / name
        if path.suffix == ".zst":
            subprocess.run(["zstd", "-qdf", path, "-o", to], check=True)
        elif path.suffix == ".xz":
            to.write_bytes(subprocess.run(["xz", "-dc", path], capture_output=True, check=True).stdout)
        elif path.suffix == ".gz":
            to.write_bytes(gzip.decompress(path.read_bytes()))
        else:
            shutil.copy(path, to)
        if name == "vga16fb.ko":
            # Some kernels compare the kind of card with the wrong numbers in two places, so it never takes one.
            fixed = to.read_bytes()
            for wrong, right in [
                (b"\x83\xe8\x21\x3c\x01\x0f\x87", b"\x83\xe8\x01\x3c\x01\x0f\x87"),  # sub $0x21, %eax
                (b"\x41\x80\x7d\x0f\x22", b"\x41\x80\x7d\x0f\x01"),  # cmpb $0x22, 0xf(%r13)
            ]:
                fixed = fixed.replace(wrong, right)
            to.write_bytes(fixed)
            # Its signature is wrong then, and this takes it away.
            subprocess.run(["strip", "-g", to], check=True)
        names.append(name)
    (image / "modules.all").write_text("\n".join(names))
    for name in ["init.sh", "app.sh", "system.toml"]:
        shutil.copy(HERE / name, image / name)
        (image / name).chmod(0o755)
    (image / "init").symlink_to("init.sh")
    return image, names


def pack(image, modules, to):
    """Loading all modules would take long, and several drivers would want the same card."""
    (image / "modules").write_text("\n".join(modules))
    files = subprocess.run(["find", "."], cwd=image, capture_output=True, check=True).stdout
    with open(to, "wb") as out:
        subprocess.run(["cpio", "-o", "-H", "newc", "--quiet"], cwd=image, input=files, stdout=out, check=True)


def write_png(path, width, height, pixels):
    rows = b"".join(b"\0" + pixels[y * width * 3 : (y + 1) * width * 3] for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    data = chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + data)


class Picture:
    def __init__(self, path):
        data = path.read_bytes()
        head = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", data)
        self.width, self.height = int(head[1]), int(head[2])
        self.pixels = data[head.end() :]

    def at(self, x, y):
        """Where x and y are from 0 to 1"""
        x, y = int(x * (self.width - 1)), int(y * (self.height - 1))
        start = (y * self.width + x) * 3
        return tuple(self.pixels[start : start + 3])

    def mean(self, x, y, around=4):
        """The average of some pixels, as others may be dots of several colors"""
        x, y = int(x * (self.width - 1)), int(y * (self.height - 1))
        found = [0, 0, 0]
        for dy in range(-around, around):
            for dx in range(-around, around):
                start = ((y + dy) * self.width + x + dx) * 3
                for i in range(3):
                    found[i] += self.pixels[start + i]
        return tuple(v / (2 * around) ** 2 for v in found)


class Machine:
    def __init__(self, name, device, args, modules, more=(), command=""):
        self.name = name
        self.folder = OUT / name
        shutil.rmtree(self.folder, ignore_errors=True)
        self.folder.mkdir(parents=True)
        initrd = self.folder / "initrd"
        image = self.folder / "image"
        subprocess.run(["cp", "-al", OUT / "image", image], check=True)
        pack(image, modules, initrd)
        shutil.rmtree(image)
        self.log = self.folder / "log"
        self.shell_log = self.folder / "shell"
        append = f"console=ttyS0 {"" if "loglevel" in command else "quiet"} panic=1 mitigations=off byo.args={','.join(args)} {command}"
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", "-m", "1024", "-smp", "2", "-accel", "kvm", "-accel", "tcg,thread=multi",
             "-cpu", "max", "-nodefaults", "-no-reboot", "-display", "none",
             "-kernel", kernel()[0], "-initrd", initrd, "-append", append,
             "-serial", f"file:{self.log}", "-serial", "unix:shell,server=on,wait=off",
             "-qmp", "unix:qmp,server=on,wait=off", *device, *more],
            cwd=self.folder, stdout=open(self.folder / "qemu", "w"), stderr=subprocess.STDOUT,
        )  # fmt: skip
        self.qmp = self.connect("qmp")
        self.replies = self.qmp.makefile("r")
        self.replies.readline()
        self.ask("qmp_capabilities")
        self.shell = self.connect("shell")
        self.count = 0

    def connect(self, name):
        for _ in range(100):
            new = socket.socket(socket.AF_UNIX)
            # Paths of sockets can't be long.
            fd = os.open(self.folder, os.O_PATH)
            try:
                new.connect(f"/proc/self/fd/{fd}/{name}")
                return new
            except OSError:
                time.sleep(0.05)
            finally:
                os.close(fd)
        raise AssertionError("QEMU didn't start: " + (self.folder / "qemu").read_text())

    def ask(self, command, **arguments):
        self.qmp.sendall(json.dumps({"execute": command, "arguments": arguments}).encode())
        while True:
            reply = json.loads(self.replies.readline())
            if "error" in reply:
                raise AssertionError(f"{command}: {reply['error']['desc']}")
            if "return" in reply:
                return reply["return"]

    def wait_for(self, pattern, seconds=40, since=0):
        end = time.time() + seconds
        while time.time() < end:
            text = self.log.read_text(errors="replace")[since:] if self.log.exists() else ""
            if found := re.search(pattern, text):
                return found
            if self.qemu.poll() is not None:
                raise AssertionError("the machine has ended")
            time.sleep(0.05)
        raise AssertionError(f"{pattern!r} didn't come, see {self.log}")

    def length(self):
        return len(self.log.read_text(errors="replace"))

    def run(self, command):
        """In a shell in the machine"""
        self.shell.sendall(command.encode() + b"\n")

    def keys(self, *keys):
        """All at once, such as ctrl, alt, f2"""
        self.ask("send-key", keys=[{"type": "qcode", "data": key} for key in keys])
        time.sleep(0.15)

    def point(self, *events):
        self.ask("input-send-event", events=list(events))
        time.sleep(0.1)

    def move(self, x, y):
        rel = lambda axis, value: {"type": "rel", "data": {"axis": axis, "value": value}}  # noqa: E731
        self.point(rel("x", x), rel("y", y))

    def button(self, name="left"):
        for down in [True, False]:
            self.point({"type": "btn", "data": {"button": name, "down": down}})

    def picture(self, name, **screen):
        """`screen` can have `device` and `head`, if it isn't the first one."""
        self.count += 1
        path = self.folder / f"{self.count}-{name}.ppm"
        self.ask("screendump", filename=str(path), **screen)
        found = Picture(path)
        write_png(path.with_suffix(".png"), found.width, found.height, found.pixels)
        path.unlink()
        return found

    def until(self, name, is_right, seconds=30, **screen):
        """A picture that is right, which may take a moment"""
        end = time.time() + seconds
        while True:
            found = self.picture(name, **screen)
            if is_right(found):
                return found
            if time.time() > end:
                raise AssertionError(f"{self.folder}/{self.count}-{name}.png isn't right")
            (self.folder / f"{self.count}-{name}.png").unlink()
            self.count -= 1
            time.sleep(0.3)

    def end(self):
        self.qemu.kill()
        self.qemu.wait()
        (self.folder / "initrd").unlink(missing_ok=True)


def close(found, wanted, by=12):
    return all(abs(a - b) <= by for a, b in zip(found, wanted))


def shows_app(picture, by=12):
    """The colors at the top, which are as in the classes of Tailwind"""
    y = 110 / picture.height
    return (
        close(picture.mean(0.1, y), (239, 68, 68), by)
        and close(picture.mean(0.35, y), (34, 197, 94), by)
        and close(picture.mean(0.6, y), (59, 130, 246), by)
    )


def basics(machine, by=12):
    """It comes up, and hears keys and the mouse. The console is there when someone asks for it, and after a crash."""
    machine.wait_for("byo-test:")
    machine.until("app", lambda p: shows_app(p, by), 40)
    at = machine.length()
    for key in "hello":
        machine.keys(key)
    machine.wait_for("key o", 20, at)
    machine.keys("shift", "a")
    machine.wait_for("key A", 20, at)
    at = machine.length()
    machine.move(20, 40)
    machine.wait_for("pointermove", 20, at)
    machine.button()
    machine.wait_for("click", 20, at)
    machine.keys("ret")
    amber = lambda p: close(p.mean(0.5, 0.9), (253, 230, 138), by)  # noqa: E731
    machine.until("amber", amber)


def consoles(machine, by=12):
    machine.keys("ctrl", "alt", "f2")
    is_text = lambda p: close(p.mean(0.5, 0.9), (0, 0, 0))  # noqa: E731
    machine.until("console", is_text)
    at = machine.length()
    for key in ["e", "x", "i", "t", "ret"]:
        machine.keys(key)
    time.sleep(1)
    assert "key e" not in machine.log.read_text()[at:], "keys for another console"
    machine.keys("alt", "f1")
    machine.until("back", lambda p: shows_app(p, by))
    at = machine.length()
    machine.keys("z")
    machine.wait_for("key z", 20, at)


def crash(machine):
    """Nothing of it stays, and one can use the console again, which also hears keys."""
    # killall of busybox would also find the process that puts the console back.
    machine.run("for p in /proc/[0-9]*; do case $(cat $p/comm) in byo-orch* | byo-comp*) kill -9 ${p#/proc/} ;; esac; done")
    machine.wait_for("it has ended")
    machine.until("after-crash", lambda p: close(p.mean(0.5, 0.9), (0, 0, 0)))
    machine.keys("alt", "f3")
    lit = lambda p: sum(v > 100 for v in p.pixels)  # noqa: E731
    machine.until("shell", lambda p: lit(p) > 500)
    # The console is drawn bit by bit.
    time.sleep(1)
    before = lit(machine.picture("all-of-it"))
    for key in "echo":
        machine.keys(key)
    machine.until("typed", lambda p: lit(p) > before + 200)


USB = ["-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-mouse"]


def everything(machine, by=12):
    basics(machine, by)
    consoles(machine, by)
    crash(machine)


def modes(machine):
    """Other sizes while it runs, and back. What isn't possible changes nothing."""
    machine.wait_for("byo-test:")
    first = machine.until("app", shows_app)
    at = machine.length()
    machine.keys("f5")
    machine.until("small", lambda p: p.width == 640 and shows_app(p))
    machine.wait_for(r"screen .* width=640 height=480 .*mode=640x480", 20, at)
    machine.keys("a")
    machine.wait_for("key a", 20, at)
    at = machine.length()
    machine.keys("f8")
    machine.wait_for("stays as it is", 20, at)
    machine.until("the-same", lambda p: p.width == 640 and shows_app(p))
    machine.keys("f9")
    machine.until("large-again", lambda p: p.width == first.width and shows_app(p))
    machine.keys("f10")
    machine.until("turned", lambda p: close(p.mean(1 - 110 / p.width, 0.1), (239, 68, 68)) or close(p.mean(110 / p.width, 0.9), (239, 68, 68)))


BACKGROUND = (9, 9, 11)


def two_cards(machine):
    """A screen on each card, and the mouse goes from one to the other."""
    machine.wait_for("byo-test:")
    machine.until("first", shows_app)
    dark = lambda p: close(p.mean(0.5, 0.5), BACKGROUND)  # noqa: E731
    machine.until("second", dark, device="b")
    at = machine.length()
    machine.move(10, 10)
    machine.wait_for("pointermove", 20, at)
    for _ in range(5):
        machine.move(200, 0)
    # White, as the pointer has an edge of that color
    machine.until("pointer", lambda p: max(p.pixels) > 200, device="b")


def two_depths(machine):
    """16 bits on one screen, and 32 on the other"""
    machine.wait_for("byo-test:")
    machine.until("first", lambda p: shows_app(p, 40))
    machine.until("second", lambda p: close(p.mean(0.5, 0.5), BACKGROUND), device="b")
    at = machine.length()
    machine.keys("f11")
    machine.wait_for(r"screen compositor:vga-1 .* depth=32 ", 20, at)
    machine.until("both-32", shows_app)


def plugged(machine):
    """A second screen is plugged in and out while it runs."""
    machine.wait_for("byo-test:")
    machine.until("app", shows_app)
    screen = {"device": "a", "head": 1}
    status = "/sys/class/drm/card0-Virtual-2/status"
    for state in ["on", "off", "on"]:
        at = machine.length()
        machine.run(f"echo {state} > {status}; echo change > /sys/class/drm/card0/uevent")
        if state == "on":
            machine.wait_for("screen compositor:virtual-2 ", 20, at)
            machine.until("second", lambda p: close(p.mean(0.5, 0.5), BACKGROUND), **screen)
        else:
            machine.wait_for("Virtual-2 is gone", 20, at)
        machine.keys("a")
        machine.wait_for("key a", 20, at)
    machine.until("still-there", shows_app)


def unplugged(machine):
    """The only screen is gone for a while. The desktop goes on, and is there again with it."""
    machine.wait_for("byo-test:")
    machine.until("app", shows_app)
    status = "/sys/class/drm/card0-Virtual-1/status"
    change = "echo change > /sys/class/drm/card0/uevent"
    machine.run(f"echo off > {status}; {change}")
    time.sleep(1)
    at = machine.length()
    machine.keys("a")
    machine.wait_for("key a", 20, at)
    machine.run(f"echo detect > {status}; {change}")
    time.sleep(1)
    machine.keys("ret")
    machine.until("amber", lambda p: close(p.mean(0.5, 0.9), (253, 230, 138)))


def another_driver(machine):
    """It starts with the picture of the firmware, and the real driver comes later."""
    machine.wait_for("byo-test:")
    machine.until("firmware", lambda p: shows_app(p, 40))
    at = machine.length()
    machine.run("for m in ttm drm_ttm_helper drm_vram_helper bochs; do insmod /lib/modules/$m.ko; done")
    machine.wait_for(r"screen compositor:virtual-1 ", 30, at)
    machine.until("driver", lambda p: p.width == 1280 and shows_app(p))
    machine.keys("a")
    machine.wait_for("key a", 20, at)
    consoles(machine)


def tablet(machine):
    """A tablet that knows where it is"""
    machine.wait_for("byo-test:")
    machine.until("app", shows_app)
    place = lambda kind, axis, value, **more: {"type": kind, "data": {"axis": axis, "value": value, **more}}  # noqa: E731
    at = machine.length()
    machine.point(place("abs", "x", 16384), place("abs", "y", 24576))
    machine.wait_for(r"pointermove .*client-x=6[34]\d.* client-y=(599|600|60[0-9])", 20, at)
    at = machine.length()
    machine.button()
    machine.wait_for("click", 20, at)


def touch(machine):
    """A finger on a screen"""
    machine.wait_for("byo-test:")
    machine.until("app", shows_app)
    at = machine.length()
    step = lambda kind, **more: {"type": "mtt", "data": {"type": kind, "slot": 0, "tracking-id": 5, "axis": "x", "value": 0, **more}}  # noqa: E731
    places = [step("data", axis="x", value=16384), step("data", axis="y", value=24576)]
    machine.point(step("begin"), *places)
    machine.point(step("end", **{"tracking-id": -1}))
    machine.wait_for(r"click .*client-x=6[34]\d.* client-y=(599|600|60[0-9])", 20, at)


def colors(depths, by=40):
    """Everything, and then other depths while it runs"""

    def how(machine):
        machine.wait_for("byo-test:")
        # Patterns of dots make up for what is missing.
        machine.until("app", lambda p: shows_app(p, by), 60)
        for key, bits in depths:
            at = machine.length()
            machine.keys(key)
            machine.wait_for(rf"screen compositor.* depth={bits} ", 20, at)
            machine.until(f"{bits}-bits", lambda p: shows_app(p, by))
        machine.keys("f9")
        everything(machine, by)

    return how


def seatd(machine):
    machine.wait_for("seatd started")
    everything(machine)
    assert "no libseat" not in machine.log.read_text()


def libinput(machine):
    """The same with libinput, also with a mouse that comes later"""
    basics(machine)
    log = machine.log.read_text()
    assert "input: " in log and "kms::input::libinput" in log, "it wasn't used"
    consoles(machine)
    machine.ask("device_add", driver="usb-mouse", id="later")
    machine.wait_for("input: QEMU QEMU USB Mouse", 20)
    machine.ask("device_del", id="later")
    at = machine.length()
    machine.keys("a")
    machine.wait_for("key a", 20, at)


TESTS = {
    # name: device, arguments, modules, how
    "bochs": (["-device", "VGA"], ["--kms"], "bochs psmouse", everything),
    # 16 bits for each pixel
    "cirrus": (["-device", "cirrus-vga"], ["--kms"], "cirrus psmouse", colors([("f11", 32)])),
    # The picture of the firmware, which has no driver of its own
    "simpledrm": (["-device", "VGA"], ["--kms"], "psmouse", colors([]), "vga=0x317"),
    # Drivers from before KMS: 256 colors with a palette, and more
    "fbdev-cirrus": (["-device", "cirrus-vga"], ["--kms"], "cirrusfb psmouse", colors([("f6", 16)])),
    "fbdev-aty128": (["-device", "ati-vga,model=rage128p"], ["--kms"], "aty128fb psmouse", colors([("f6", 16)])),
    # 16 colors, with each bit in a plane of its own
    "fbdev-vga16": (["-device", "VGA"], ["--kms"], "vga16fb psmouse", colors([], 90), "vga=0x112"),
    "virtio": (["-device", "virtio-vga", *USB], ["--kms"], "virtio-gpu hid-generic usbhid xhci-pci", everything),
    "fbdev-vesa": (["-device", "VGA"], ["--kms=/dev/fb0"], "bochs psmouse", everything),
    "modes": (["-device", "VGA"], ["--kms"], "bochs psmouse", modes),
    "modes-virtio": (["-device", "virtio-vga"], ["--kms"], "virtio-gpu psmouse", modes),
    "modes-flips": (["-device", "VGA"], ["--kms"], "bochs psmouse", modes, "byo.env=BYO_KMS_COPIES=0"),
    "two-cards": (
        ["-device", "VGA,id=a", "-device", "secondary-vga,id=b"], ["--kms"], "bochs psmouse", two_cards,
    ),
    "two-depths": (
        ["-device", "cirrus-vga,id=a", "-device", "secondary-vga,id=b"], ["--kms"], "cirrus bochs psmouse", two_depths,
    ),
    "plugged": (["-device", "virtio-vga,id=a,max_outputs=2"], ["--kms"], "virtio-gpu psmouse", plugged),
    "unplugged": (["-device", "virtio-vga"], ["--kms"], "virtio-gpu psmouse", unplugged),
    "tablet": (["-device", "VGA", "-device", "virtio-tablet-pci"], ["--kms"], "bochs virtio_input", tablet),
    "touch": (["-device", "VGA", "-device", "virtio-multitouch-pci"], ["--kms"], "bochs virtio_input", touch),
    "another-driver": (["-device", "VGA"], ["--kms"], "psmouse", another_driver, "vga=0x317"),
    "flips": (["-device", "VGA"], ["--kms"], "bochs psmouse", everything, "byo.env=BYO_KMS_COPIES=0"),
    "libinput": (
        ["-device", "VGA", "-device", "qemu-xhci"], ["--kms"], "bochs psmouse hid-generic usbhid xhci-pci", libinput, "byo.udev=1",
    ),
    "seatd": (["-device", "VGA"], ["--kms"], "bochs psmouse", seatd, "byo.seatd=1"),
}


def run(name, modules, is_again=False):
    device, args, wanted, how = TESTS[name][:4]
    more = TESTS[name][4] if len(TESTS[name]) > 4 else ""
    wanted = [w.replace("-", "_") for w in wanted.split()]
    needed = []
    for module in wanted:
        lines = subprocess.run(
            ["modprobe", "-S", kernel()[1].name, "--show-depends", module], capture_output=True, text=True, check=False
        ).stdout.splitlines()
        files = [pathlib.Path(line.split()[1]).name.split(".ko")[0] + ".ko" for line in lines if line.startswith("insmod")]
        needed += [f for f in files if f not in needed]
    started = time.time()
    machine = Machine(name, device, args, [n for n in needed if n in modules], command=more)
    try:
        how(machine)
        return f"ok      {name} ({time.time() - started:.0f} s)"
    except (AssertionError, OSError) as e:
        if (machine.qemu.poll() or 0) < 0 and not is_again:
            print(f"        {name}: QEMU itself has crashed, so once more", flush=True)
            return run(name, modules, True)
        if machine.qemu.poll() is not None:
            return f"FAILED  {name}: the machine has ended, see {machine.log}"
        machine.picture("failed")
        return f"FAILED  {name}: {e}"
    finally:
        machine.end()


def main():
    names = sys.argv[1:]
    if "--list" in names:
        print("\n".join(TESTS))
        return
    _, modules = build()
    names = names or list(TESTS)
    with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("JOBS", "3"))) as pool:
        results = []
        for result in pool.map(lambda name: run(name, modules), names):
            print(result, flush=True)
            results.append(result)
    sys.exit(any(r.startswith("FAILED") for r in results))


if __name__ == "__main__":
    main()
