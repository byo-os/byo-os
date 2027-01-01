"""A desktop of its own to take pictures of: nothing of whoever runs it is in them, as it has a home folder with made-up things.

    with Desk(size=(1024, 640), settings={"appearance.color-scheme": "light"}) as desk:
        desk.launch("byo-notes")
        desk.place("byo-notes", 60, 50, 640, 420)
        desk.shot("desktop.png")

It needs Xvfb, xdotool and ImageMagick, and what ./build.sh has built. All sizes are in pixels as layout counts them. There are `scale` of
the display for each.
"""
import os, re, shutil, signal, socket, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROFILE = (ROOT / "target/byo-profile").read_text().strip() if (ROOT / "target/byo-profile").exists() else "release"
BIN = Path(os.environ.get("BYO_BIN", ROOT / "target" / PROFILE))
# What asks for hardware, the network or other devices isn't needed, and would only say that there is none.
WITHOUT = {"dbus", "remote-shell", "remote-host", "together", "reach", "transfer", "folders", "devices", "backup", "network-firewall", "lock",
           "passwords", "inference", "dictation", "speech", "messages", "mail", "wayland", "toolkits", "background", "screensaver"}


def quote(text):
    for a, b in (("\\", "\\\\"), ('"', '\\"'), ("\n", "\\n")):
        text = str(text).replace(a, b)
    return f'"{text}"'


class Desk:
    def __init__(self, size=(1024, 640), scale=2, settings=None, flags="--software", without=(), also=(), home=None, env=None, wait=6):
        self.size, self.scale, self.flags, self.wait = size, scale, flags, wait
        self.mirrored = (settings or {}).get("region.language", "")[:2] in ("ar", "he", "fa")
        self.settings = {"appearance.reduced-motion": True, "desktop.icons": False, **(settings or {})}
        self.without = (WITHOUT | set(without)) - set(also)
        self.home_from, self.more_env = home, env or {}
        self.events, self.data, self.number = [], "", 0

    def __enter__(self):
        self.work = Path(tempfile.mkdtemp(prefix="desk-", dir=os.environ.get("DESK_TMP")))
        home = self.work / "home" / "ana"
        for folder in ("Documents", "Downloads", "Pictures", "Music", "Videos", "Desktop", ".local/share/byo-os", ".config", ".cache"):
            (home / folder).mkdir(parents=True)
        if self.home_from:
            shutil.copytree(self.home_from, home, dirs_exist_ok=True)
        data = home / ".local/share"
        (data / "byo-os/themes").symlink_to(ROOT / "assets/themes") if not (data / "byo-os/themes").exists() else None
        if (ROOT / "assets/nudge/themes").exists():
            (data / "byo-os/theme-images").symlink_to(ROOT / "assets/nudge/themes")
        (self.work / "run").mkdir(mode=0o700)
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy", "no_proxy", "CURL_CA_BUNDLE", "SSL_CERT_FILE")}
        env |= {
            "HOME": str(home), "USER": "ana", "LOGNAME": "ana", "XDG_DATA_HOME": str(data), "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_CACHE_HOME": str(home / ".cache"), "XDG_STATE_HOME": str(home / ".local/state"), "XDG_RUNTIME_DIR": str(self.work / "run"),
            "XDG_DATA_DIRS": f"{ROOT}/target/share:/usr/local/share:/usr/share", "XDG_CURRENT_DESKTOP": "BYO", "LANG": "C.UTF-8", "TZ": "Europe/Lisbon",
            "DBUS_SESSION_BUS_ADDRESS": f"unix:path={self.work}/none", "NO_COLOR": "1", "RUST_LOG": os.environ.get("RUST_LOG", "warn"),
            "BYO_ASSETS": str(ROOT / "assets"), "BYO_CONFIG": str(self.work / "system.toml"), "WINIT_X11_SCALE_FACTOR": str(self.scale),
            "PATH": f"{BIN}:{env['PATH']}", **self.more_env,
        }
        self.env = env
        self.config()
        for key, value in self.settings.items():
            self.set(key, value)
        read, write = os.pipe()
        w, h = (round(n * self.scale) for n in self.size)
        self.screen = subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", f"{w}x{h}x24", "-nolisten", "tcp", "+extension", "RANDR"],
                                       pass_fds=[write], stderr=subprocess.DEVNULL)
        os.close(write)
        env["DISPLAY"] = ":" + os.read(read, 20).decode().strip()
        self.log = open(self.work / "log", "w")
        self.desk = subprocess.Popen([str(BIN / "byo-orchestrator")], env=env, stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log, start_new_session=True)
        self.join()
        time.sleep(self.wait)
        subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "BYO/OS", "windowfocus"], env=env, capture_output=True)
        return self

    def config(self):
        text = (ROOT / "system/orchestrator/config/system.toml").read_text()
        text = re.sub(r'"cargo run -p (byo-[a-z-]+)', r'"\1', text)
        text = re.sub(r'"byo-[a-z-]+ --bin (byo-[a-z-]+)', r'"\1', text)
        text = re.sub(r'(?m)^(command = "byo-[a-z-]+) --( |")', r"\1\2", text)
        parts = re.split(r"(?m)^(?=\[)", text)
        kept = []
        for part in parts:
            name = re.search(r'(?m)^name = "([^"]+)"', part)
            if part.startswith("[[process]]") and name and name[1] in self.without:
                continue
            kept.append(part)
        text = "".join(kept)
        w, h = self.size
        text = text.replace('"byo-compositor"', f'"byo-compositor {self.flags} --size {w}x{h}"')
        # We open apps, and see where windows are.
        text += '\n[profile.demo]\nrules = ["allow observe *", "allow ask *?*", "allow event *!*"]\n\n[[match]]\nprocess = "attached-*"\nprofile = "demo"\n'
        (self.work / "system.toml").write_text(text)

    def set(self, key, value):
        domain, name = key.split(".", 1)
        if value is None:
            args = ["delete", domain, name]
        elif isinstance(value, bool):
            args = ["write", domain, name, "-bool", str(value).lower()]
        elif isinstance(value, int):
            args = ["write", domain, name, str(value)]
        else:
            args = ["write", domain, name, "-string", value]
        done = subprocess.run([str(BIN / "byo-settings"), *args], env=self.env, capture_output=True, text=True)
        if done.returncode and value is not None:
            print("byo-settings", *args, done.stderr.strip(), file=sys.stderr)

    # What it says and hears, over the socket that is there for byo-attach
    def join(self):
        for _ in range(120):
            found = [p for p in (self.work / "run/byo-os").glob("[0-9]*") if p.is_socket()]
            for path in found:
                try:
                    self.link = socket.socket(socket.AF_UNIX)
                    self.link.connect(str(path))
                    self.link.setblocking(False)
                    self.env["BYO_SOCKET"] = str(path)
                    return
                except OSError:
                    pass
            if self.desk.poll() is not None:
                break
            time.sleep(0.25)
        raise SystemExit("The desktop doesn't start:\n" + (self.work / "log").read_text()[-3000:])

    def send(self, text):
        self.link.setblocking(True)
        self.link.sendall(f"\x1b_B{text}\x1b\\".encode())
        self.link.setblocking(False)

    def hear(self, seconds=0.5):
        """All messages that come in this time"""
        end, got = time.time() + seconds, []
        while time.time() < end:
            try:
                new = self.link.recv(1 << 16).decode(errors="replace")
                self.data += new
            except BlockingIOError:
                time.sleep(0.02)
            while "\x1b\\" in self.data:
                one, self.data = self.data.split("\x1b\\", 1)
                one = one.partition("\x1b_B")[2]
                got.append(one)
                for kind, seq in re.findall(r"(?m)^\s*!([\w-]+) (\d+) ", one):
                    if kind != "ack":
                        self.send(f"!ack {kind} {seq} handled=false")
        self.events += got
        return got

    def launch(self, app, seconds=3.0, **props):
        self.number += 1
        extra = " ".join(f"{k}={quote(v)}" for k, v in props.items())
        self.send(f"?launch {self.number} apps:{app} {extra}")
        return self.hear(seconds)

    def windows(self):
        """The view of each window, by the ID of its app"""
        self.ids = {}
        self.send("#unobserve window-info")
        self.send("#observe window-info")
        found = {}
        for one in self.hear(0.5):
            for props in re.findall(r"\+window-info (.*?)(?=\n\s*[-+@}]|$)", one, re.S):
                app, view, window = (re.search(rf'(?<![\w-]){name}="?([^"\s]+)', props) for name in ("app-id", "view", "window"))
                app = app or window
                if app and view:
                    self.ids[app[1]] = window and window[1]
                    found[app[1]] = view[1] if ":" in view[1] else f"windows:{view[1]}"
        return found

    def measure(self, view):
        for _ in range(8):
            self.number += 1
            self.send(f"?measure {self.number} {view}")
            one = next((one for one in self.hear(0.5) if f".measure {self.number} " in one and "width=" in one), None)
            if one:
                got = {k: float(v) for k, v in re.findall(r'(\w+)="?(-?[\d.]+)', one.split(f".measure {self.number} ")[1])}
                return got["x"], got["y"], got["width"], got["height"]

    def place(self, app, x, y, width=None, height=None, grip=None):
        """Move the window of an app, and resize it at its corner, as hands would do that. From right to left, it is as far from the other side."""
        for _ in range(12):
            view = self.windows().get(app)
            if view:
                break
            time.sleep(1)
        # It may be below others
        if self.ids.get(app):
            self.send(f".activate {self.ids[app]}")
            time.sleep(0.6)
        # It comes out of its icon.
        last = None
        while view and last != (last := self.measure(view)):
            time.sleep(0.3)
        if not view:
            print("no window of", app, self.windows(), file=sys.stderr)
            return
        given = x
        for _ in range(6):
            # The size first, as its corner could be outside of the screen otherwise
            left, top, wide, high = self.measure(view)
            out = left + wide - self.size[0] + 12
            if width and not self.mirrored and out > 0:
                # Its corner is outside, where nobody can hold it
                hold = left + (grip or wide * 0.42), top + 6
                self.drag(*hold, hold[0] - out, hold[1] + 10)
                left, top, wide, high = self.measure(view)
            if self.mirrored:
                x = self.size[0] - given - (width or wide)
            if width and (abs(wide - width) > 7 or abs(high - height) > 7):
                corner = left + (1.5 if self.mirrored else wide - 1.5), top + high - 1.5
                self.drag(*corner, corner[0] + (wide - width if self.mirrored else width - wide), corner[1] + height - high)
                left, top, wide, high = self.measure(view)
            if abs(left - x) > 0.6 or abs(top - y) > 0.6:
                # Above the buttons of its toolbar
                hold = grip or wide * 0.42
                # Not at the middle of the top edge of the screen, where windows are dropped to tile them
                hold = left + (wide - hold if self.mirrored else hold), top + 6
                self.drag(*hold, hold[0] + x - left, hold[1] + y - top)
                left, top, wide, high = self.measure(view)
            if abs(left - x) < 0.7 and abs(top - y) < 0.7 and (not width or abs(wide - width) <= 7 and abs(high - height) <= 7):
                break
        else:
            print(app, "is at", left, top, wide, high, "instead of", x, y, width, height, file=sys.stderr)
        return left, top, wide, high

    def open(self, *what, seconds=3.0):
        done = subprocess.run([str(BIN / "byo-open"), *what], env=self.env, capture_output=True, text=True, timeout=30)
        if done.returncode:
            print("byo-open", *what, done.stderr, file=sys.stderr)
        time.sleep(seconds)

    def run(self, *command, **more):
        return subprocess.Popen(command, env={**self.env, **more}, stdout=subprocess.DEVNULL, stderr=self.log, start_new_session=True)

    # What hands do, in our pixels
    def x(self, *args):
        subprocess.run(["xdotool", *map(str, args)], env=self.env, check=True, capture_output=True)

    def at(self, x, y):
        # xdotool takes a minus for an option.
        self.x("mousemove", max(0, round(x * self.scale)), max(0, round(y * self.scale)))
        time.sleep(0.12)

    def press(self, x, y, button=1, times=1, wait=0.6):
        self.at(x, y)
        self.x("click", "--repeat", times, "--delay", 90, button)
        time.sleep(wait)

    def drag(self, x, y, to_x, to_y, steps=8):
        self.at(x, y)
        time.sleep(0.5)
        self.x("mousedown", 1)
        time.sleep(0.3)
        for i in range(1, steps + 1):
            self.at(x + (to_x - x) * i / steps, y + (to_y - y) * i / steps)
        time.sleep(0.6)
        self.x("mouseup", 1)
        time.sleep(0.9)

    def key(self, *keys, wait=0.4):
        self.x("key", *keys)
        time.sleep(wait)

    def type(self, text, wait=0.5):
        self.x("type", "--delay", 25, text)
        time.sleep(wait)

    def shot(self, path, pointer=None, wait=0.8):
        """The whole screen, in all pixels that there are"""
        x, y = pointer or (self.size[0] - 2, self.size[1] * 0.42)
        self.at(x, y)
        time.sleep(wait)
        subprocess.run(["import", "-window", "root", "-strip", f"PNG24:{path}"], env=self.env, check=True)
        return path

    def __exit__(self, *_):
        for one in (self.desk, self.screen):
            one.terminate()
            try:
                one.wait(15)
            except subprocess.TimeoutExpired:
                one.kill()
        if os.environ.get("DESK_KEEP"):
            print("kept", self.work, file=sys.stderr)
        else:
            shutil.rmtree(self.work, ignore_errors=True)
