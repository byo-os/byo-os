"""Take the pictures of the website.

    python3 photos.py <folder>            first, and only once: photos for the demo
    PHOTOS=<folder> python3 take.py       all pictures
    PHOTOS=<folder> python3 take.py modes themes     only these
    PHOTOS=<folder> python3 take.py --language pt-BR desktop phone     with the interface and what is in it in another language

Those of another language are in a folder of its name, and the website shows them in that language. Without any, it shows the English ones.

They go to src/assets/shots. What is in them is made up, see home.py. Maps gets a real map from OpenFreeMap.
"""
import re
import os, signal, subprocess, sys, tempfile, time
from pathlib import Path
from desk import Desk, ROOT
from home import make

OUT = Path(os.environ.get("OUT", ROOT / "website/src/assets/shots"))
LANGUAGE = sys.argv.pop(sys.argv.index("--language") + 1) if "--language" in sys.argv else "en"
if LANGUAGE != "en":
    sys.argv.remove("--language")
    OUT /= LANGUAGE
LIGHT, DARK = ({"appearance.color-scheme": look, **({"region.language": LANGUAGE} if LANGUAGE != "en" else {})} for look in ("light", "dark"))
DEMOS = str(Path(__file__).parent / "demos.py")
THEMES = [p.stem for p in sorted((ROOT / "assets/themes").glob("*.toml"))]


def home():
    return make(Path(tempfile.mkdtemp(prefix="home-", dir=os.environ.get("DESK_TMP"))), Path(os.environ["PHOTOS"]), LANGUAGE)


def save(desk, name, box=None, small=False, quality=None, **more):
    """`box` is what is cut out, in pixels of layout. With `small`, each square of 2 x 2 equal pixels becomes one."""
    target = OUT / f"{name}.png"
    target.parent.mkdir(parents=True, exist_ok=True)
    desk.shot(target, **more)
    change = []
    if box:
        x, y, w, h = (round(n * desk.scale) for n in box)
        change += ["-crop", f"{w}x{h}+{x}+{y}", "+repage"]
    if small:
        change += ["-sample", "50%"]
    if quality:
        target_ = target.with_suffix(".webp")
        subprocess.run(["convert", target, *change, "-quality", str(quality), "-define", "webp:method=6", target_], check=True)
        target.unlink()
    elif change:
        subprocess.run(["convert", target, *change, "-define", "png:compression-level=9", target], check=True)
    print(name, flush=True)


def around(desk, app, margin=40):
    x, y, w, h = desk.measure(desk.windows()[app])
    left, top = max(0, x - margin), max(0, y - margin)
    return left, top, min(desk.size[0], x + w + margin) - left, min(desk.size[1], y + h + margin) - top


def arrange(desk):
    """Three windows for the large desktop"""
    desk.launch("byo-photos", 2.5)
    desk.place("org.byo.Photos", 48, 56, 760, 500)
    desk.launch("byo-notes", 2.5)
    desk.place("org.byo.Notes", 500, 250, 730, 420)
    desk.launch("byo-calculator", 2)
    desk.place("org.byo.Calculator", 96, 330, grip=165)
    desk.type("0.1+0.2\n")


def desktop(only=None):
    with Desk(size=(1280, 800), home=home(), settings=LIGHT) as d:
        arrange(d)
        save(d, "desktop-light", quality=92)
        if only:  # `desktop:light`, for languages in which nothing else of the website is
            return
        d.set("appearance.color-scheme", "dark")
        time.sleep(2.5)
        save(d, "desktop-dark", quality=92)


def small(desk):
    """The same for 1024 x 640, which is as large as screens once were"""
    desk.launch("byo-photos", 2.5)
    desk.place("org.byo.Photos", 30, 44, 654, 400)  # Narrower, and its toolbar has room for other buttons in some modes
    desk.launch("byo-notes", 2.5)
    desk.place("org.byo.Notes", 300, 150, 690, 380)
    desk.launch("byo-calculator", 2)
    desk.place("org.byo.Calculator", 70, 190, grip=165)
    desk.type("0.1+0.2\n")


def modes():
    with Desk(home=home(), settings=LIGHT) as d:
        small(d)
        save(d, "modes/modern", wait=1.5)
        d.set("display.pixel-size", 2)
        for name, colors, renderer in (("565", "565", None), ("256", "256", None), ("16", "vga", None), ("gray", "gray4", None), ("mono", "mono", None), ("eink", "inks:black,white,orange", "simple")):
            d.set("display.renderer", renderer or "software")
            d.set("display.colors", colors)
            time.sleep(2.5)
            save(d, f"modes/{name}", small=True, wait=1.5)


def themes(only=None):
    with Desk(home=home(), settings=LIGHT) as d:
        small(d)
        if not only:
            save(d, "themes/default", quality=90)
        for name in only or THEMES:
            d.set("appearance.theme", name)
            time.sleep(2.5)
            for app, where in (("Photos", (30, 44)), ("Notes", (300, 150)), ("Calculator", (70, 190))):
                d.place(f"org.byo.{app}", *where, grip=50 if name == "menlo-classic" else 165 if app == "Calculator" else None)  # Its title is only a tab
            save(d, f"themes/{name}", quality=90, wait=1.8, pointer=(600, 36))  # Away from the dock, which has tooltips


# What an app shows needs something first: text to type, or a size that suits it.
SIZES = {"byo-calculator": None, "byo-solitaire": (900, 610), "byo-minefield": None, "byo-color-meter": None, "byo-screenshot": None, "byo-trackpad": None, "byo-about": None}
# What is open in them, in the home folder
OPENED = {"editor": "Documents/counter/counter.py", "paint": "Pictures/Toucan.jpg", "viewer": "Pictures/Lençóis Maranhenses.jpg", "explorer": "Pictures"}
# They only show something with accounts, devices, downloads, a camera and so on, which this desktop doesn't have.
EMPTY = set("agents audio-recorder backup browser camera chat clipboard-history config-editor contacts containers devices keyring machines mail podcasts reader remote-apps remote-desktop stocks torrents trackpad translate forecast feedback device-info disk-usage disk-utility installer lexicon mixer rules task-manager player screenshot translations video-editor".split())
TYPED = {"byo-terminal": "ls Documents Pictures", "byo-calculator": "0.1+0.2\n"}


def apps(only=None):
    """A picture of each app in both looks, for its page in the manual: `take.py apps:notes,maps`"""
    import tomllib
    found = {p.parent.name: tomllib.loads(p.read_text()) for p in sorted((ROOT / "apps").glob("*/app.toml")) if (p.parent / "HELP.md").exists() and (only or p.parent.name not in EMPTY)}
    with Desk(size=(1080, 720), home=home(), settings=LIGHT) as d:
        for name in only or found:
            app = found[name]
            file = {"paths": d.work / "home/ana" / OPENED[name]} if name in OPENED else {}
            d.launch(app["program"], 12 if name == "maps" else 4, **file)
            window = d.windows().get(app["id"])
            if not window:
                print("no window:", name, d.windows())
                continue
            size = SIZES.get(app["program"], (980, 610))
            _, _, wide, high = d.measure(window)
            wide, high = size or (wide, high)
            d.place(app["id"], round((1080 - wide) / 2), max(40, round((690 - high) / 2)), *(size or ()), grip=None if size else 165)
            if app["program"] in TYPED:
                d.type(TYPED[app["program"]])
                if name == "terminal":
                    d.key("Return", wait=1)
                time.sleep(1.5)
            save(d, f"apps/{name}", quality=86)
            d.set("appearance.color-scheme", "dark")
            time.sleep(1.5)
            save(d, f"apps/{name}-dark", quality=86)
            d.set("appearance.color-scheme", "light")
            d.key("super+q")
            time.sleep(1)


def icons_of_apps():
    """Those next to the name of each app in the manual, out of our theme"""
    import tomllib
    target = ROOT / "website/src/assets/icons"
    target.mkdir(exist_ok=True)
    for path in sorted((ROOT / "apps").glob("*/app.toml")):
        if not (path.parent / "HELP.md").exists():
            continue
        name = tomllib.loads(path.read_text())["icon"]
        # As on the desktop: some have a more general one, until they get one of their own
        general = re.search(rf'"{re.escape(name)}",\s*"([^"]+)"', (ROOT / "libs/kit/src/icons.rs").read_text())
        icon = next((p for n in (name, general and general[1], "application-x-executable") if n for p in (ROOT / "assets/nudge/icons").rglob(f"256x256/*/{n}.png")), None)
        if icon:
            subprocess.run(["convert", icon, "-resize", "192x192", "-quality", "90", target / f"{path.parent.name}.webp"], check=True)
        else:
            print("no icon:", path.parent.name, name)


def one(name, size, settings, flags="--software", box=None, wait=3.5, **more):
    with Desk(size=size, settings=settings, flags=flags, without=more.pop("without", ("launcher", "panel")), **more) as d:
        app = d.run("byo-attach", "python3", DEMOS, name)
        time.sleep(wait)
        for window in d.windows():
            _, _, wide, high = d.measure(d.windows()[window])
            if wide < size[0]:
                d.place(window, round((size[0] - wide) / 2), round((size[1] - high) / 2))
        save(d, name, box=box, quality=90, wait=1)
        app.terminate()


def counter(): one("counter", (900, 640), LIGHT, box=(170, 110, 560, 420))
def card(): one("card", (900, 640), LIGHT, box=(170, 110, 560, 420))
def scripts(): one("scripts", (1216, 680), LIGHT)
def icons(): one("icons", (1216, 760), DARK, without=("launcher", "panel", "desktop"))
def layers(): one("layers", (1216, 620), DARK, flags="--gpu", wait=9, without=("launcher", "panel", "desktop"))


def x11():
    """GIMP, an app for X11, next to one of ours"""
    with Desk(size=(1216, 760), home=home(), settings=LIGHT, also=("wayland",), wait=9) as d:
        photo = next((d.work / "home/ana/Pictures").rglob("Iguaçu.jpg"))
        d.launch("gimp", 25, paths=str(photo))
        for app in d.windows():
            d.place(app, 128, 52, 960, 600)
        time.sleep(1)
        d.key("ctrl+shift+j", wait=2)  # Fit Image in Window
        save(d, "x11", quality=90)


def native():
    """The Control Gallery with the controls of GTK, and with ours. Each has to be built first, which takes a while: `byo-native build gtk gallery --look <native|byo>`"""
    for look, name in (("native", "gtk"), ("byo", "byo")):
        subprocess.run([str(ROOT / "target/debug/byo-native"), "build", "gtk", "gallery", "--look", look], cwd=ROOT, check=True)
        target = OUT / f"native/gallery-{name}.png"
        target.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory() as home:
            env = {**os.environ, "HOME": home, "XDG_CONFIG_HOME": home, "XDG_RUNTIME_DIR": home, "GDK_SCALE": "2", "BYO_HOST_SHOT": str(target), "BYO_HOST_SHOT_EXIT": "1"}
            subprocess.run(["xvfb-run", "-a", "-s", "-screen 0 2400x1700x24", str(ROOT / "target/native/gtk/gallery/gallery")], env=env, timeout=60, stderr=subprocess.DEVNULL)
        subprocess.run(["convert", str(target), "-quality", "90", str(target.with_suffix(".webp"))], check=True)
        target.unlink()


def phone():
    with Desk(size=(390, 844), scale=3, home=home(), settings=LIGHT) as d:
        save(d, "phone/home", quality=88)
        d.launch("byo-photos", 4)
        save(d, "phone/app", quality=88)
        d.launch("byo-notes", 4)
        d.press(195, 210, wait=2)
        d.press(195, 420, wait=2.5)
        save(d, "phone/keyboard", quality=88)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))  # so that the desktop is ended, too
    for name in sys.argv[1:] or ["desktop", "modes", "themes", "apps", "counter", "card", "scripts", "icons", "layers", "phone", "x11", "native"]:
        name, _, only = name.replace("-", "_").partition(":") if ":" not in name else name.partition(":")
        globals()[name](*([only.split(",")] if only else []))
