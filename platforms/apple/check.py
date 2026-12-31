#!/usr/bin/env python3
"""Run checks inside the real bundles, each with a folder of its own for its data.

    python3 platforms/apple/check.py macosx                 all checks for the Mac
    python3 platforms/apple/check.py macosx window editor   only these
    python3 platforms/apple/check.py UDID                   on a booted simulator
    python3 platforms/apple/check.py UDID startup --app chat --captures pictures

There is no app for tests. A check starts a bundle just like people do, with
BYO_CHECK in its environment, and Checks.swift runs it in there.
"""
import argparse
import concurrent.futures
import http.server
import os
from pathlib import Path
import plistlib
import re
import shutil
import socketserver
import subprocess
import tempfile
import threading
import time
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
OUT = HERE.parents[1] / "target/apple"
MAC, PHONE = "mac", "ios"
BOTH = MAC + PHONE

# The check, the app that it runs in, where, and what BYO_CHECK_PHASE is in each
# start. Those with several starts keep their folder in between.
CHECKS = {
    "alerts": ("editor", BOTH), "audio": ("mixer", BOTH), "browser": ("browser", BOTH),
    "calculations": ("calculator", BOTH, "write", "read"), "calculator": ("calculator", PHONE),
    "calendar": ("agenda", BOTH), "canvas": ("paint", PHONE),
    "character-search": ("character-map", PHONE),
    "characters": ("character-map", BOTH, "write", "read"), "clipboard": ("clipboard-history", BOTH),
    "colors": ("color-meter", BOTH), "contacts": ("contacts", BOTH), "crop": ("viewer", BOTH),
    "devices": ("device-info", BOTH), "document": ("editor", MAC), "downloads": ("browser", BOTH),
    "draft": ("mail", BOTH), "editor": ("editor", PHONE), "fields": ("editor", BOTH),
    "files": ("explorer", BOTH), "fonts": ("font-book", BOTH), "grid": ("photos", BOTH),
    "html": ("mail", PHONE), "letters": ("contacts", BOTH), "local-page": ("browser", PHONE),
    "mail": ("mail", BOTH), "menus": ("notes", BOTH), "notices": ("device-info", BOTH),
    "numbers": ("video-editor", BOTH), "paint": ("paint", BOTH), "pdf": ("viewer", BOTH),
    "pixels": ("color-meter", BOTH), "playback": ("player", PHONE), "pointer": ("minefield", BOTH),
    "preview": ("disk-usage", BOTH), "print": ("viewer", BOTH), "prose": ("help", BOTH),
    "reaction": ("chat", BOTH), "reader": ("reader", BOTH, "import", "write", "read"),
    "recording": ("audio-recorder", PHONE), "reminders": ("reminders", BOTH, "write", "read"),
    "rich-copy": ("notes", BOTH), "screenshot": ("screenshot", PHONE), "secret": ("keyring", BOTH),
    "settings": ("", BOTH),
    "sidebar": ("trails", MAC), "sidebars": ("preferences", PHONE), "sign": ("viewer", BOTH),
    "site": ("", BOTH), "table": ("task-manager", BOTH), "task-lists": ("reminders", PHONE),
    "tasks": ("terminal", BOTH), "terminal": ("terminal", BOTH), "trails": ("trails", PHONE),
    "units": ("calculator", PHONE), "viewer": ("viewer", PHONE), "window": ("calculator", MAC),
    "wrap": ("editor", BOTH),
}


class Loopback(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def server_bind(self):
        # No reverse DNS lookup
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address


class Site(http.server.BaseHTTPRequestHandler):
    """A website that can be installed"""

    def do_GET(self):
        resources = {
            "/intro": ("text/html", """<!doctype html><title>Home</title>
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <link rel="manifest" href="/garden/app.webmanifest">
                <style>body {font: -apple-system-body; margin: 2em;}</style>
                <h1>Garden Journal</h1><p>Record a planting or check your calendar.</p>"""),
            "/garden/app.webmanifest": ("application/manifest+json", """{
                "name":"Garden Journal", "start_url":"home", "scope":"./",
                "icons":[{"src":"leaf.svg","sizes":"any"}], "display":"standalone"
            }"""),
            "/garden/leaf.svg": ("image/svg+xml", """<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
                <rect fill="#217553" width="64" height="64"/>
                <path fill="white" d="M14 48Q6 16 52 12Q52 53 18 50L42 23Z"/></svg>"""),
            "/garden/home": ("text/html", "<title>Garden Calendar</title><h1>Calendar</h1>"),
        }
        if self.path not in resources:
            self.send_error(404)
            return
        mime, text = resources[self.path]
        body = text.encode()
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


class Files(http.server.BaseHTTPRequestHandler):
    """Downloads that are slow, end early, or have to begin again"""

    def do_GET(self):
        if self.path not in ("/slow", "/quick", "/reject", "/private", "/restart"):
            self.send_error(404)
            return
        size = 1024 * 1024
        start = 0
        if requested := self.headers.get("Range"):
            match = re.fullmatch(r"bytes=(\d+)-", requested)
            if not match or int(match[1]) >= size:
                self.send_error(416)
                return
            start = int(match[1])
            if start and self.path == "/slow":
                self.server.resumed = True
        self.send_response(206 if start else 200)
        if start:
            self.send_header("Content-Range", f"bytes {start}-{size-1}/{size}")
        if self.path == "/restart":
            self.server.attempts += 1
        else:
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("ETag", '"test-1"')
        self.send_header("Content-Length", str(size - start))
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Disposition", 'attachment; filename="sample.bin"')
        self.end_headers()
        payload = (b"\x01" if self.path == "/slow" else b"\x02") * 16384
        try:
            for offset in range(start, size, len(payload)):
                self.wfile.write(payload[:size - offset])
                if self.path == "/restart" and self.server.attempts == 1 or self.path == "/slow" and not start:
                    time.sleep(0.075)
        except (ConnectionResetError, BrokenPipeError):
            pass

    def log_message(self, *args):
        pass


def serve(handler):
    server = Loopback(("127.0.0.1", 0), handler)
    server.attempts, server.resumed = 0, False
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


BOOK = [
    ("nav","Contents",'<nav xmlns:epub="http://www.idpf.org/2007/ops" epub:type="toc"><ol><li><a href="one.xhtml">Spring</a></li><li><a href="two.xhtml">Harvest</a></li></ol></nav>'),
    ("one","Spring","<h1>Spring</h1><p>We planted three trees by the old stone wall.</p>"),
    ("two","Harvest","<h1>Harvest</h1><p>One bright morning we found the first <em>golden pear</em> among the leaves.</p><p>When I reached for it, a sleepy little bee crawled out from underneath the stem.</p><p>We left that pear for the bee and filled our baskets from the other side of the tree.</p>")
]


def book(path):
    page = '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{0}</title></head><body>{1}</body></html>'
    with ZipFile(path, "w") as out:
        out.writestr("mimetype", "application/epub+zip")
        out.writestr("META-INF/container.xml", """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
        <rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""")
        out.writestr("book.opf", """<package version="3.0" unique-identifier="id" xmlns="http://www.idpf.org/2007/opf">
        <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
        <dc:identifier id="id">urn:uuid:597b0df0-d9c3-4f66-82ee-d7902a89de57</dc:identifier>
        <dc:title>The Orchard</dc:title><dc:creator>June Walker</dc:creator><dc:language>en</dc:language>
        <meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata>
        <manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
        <item id="one" href="one.xhtml" media-type="application/xhtml+xml"/>
        <item id="two" href="two.xhtml" media-type="application/xhtml+xml"/></manifest>
        <spine><itemref idref="one"/><itemref idref="two"/></spine></package>""")
        for key, title, body in BOOK:
            out.writestr(key + ".xhtml", page.format(title, body))


class Failed(Exception):
    pass


class Mac:
    kind = MAC
    folder = OUT / "macosx/Applications"

    def prepare(self, name):
        pass

    def finish(self, name):
        pass

    def profile(self, name):
        return Path(tempfile.mkdtemp(prefix="byo-check-"))

    def start(self, name, path, env, captures, limit, document=None):
        program = path / "Contents/MacOS"
        before = pids(program)
        log = tempfile.mkdtemp(prefix="byo-check-log-")
        output, errors = Path(log, "output"), Path(log, "errors")
        if captures:
            env = dict(env, BYO_CHECK_CAPTURE=str(captures) + ".png")
        # The same event that Finder sends
        command = ["open", "-g", "-n", "-W", "-a", path]
        for key, value in env.items():
            command += ["--env", f"{key}={value}"]
        command += ["--stdout", output, "--stderr", errors, *([document] if document else []),
                    "--args", "-ApplePersistenceIgnoreState", "YES"]
        try:
            subprocess.run(command, timeout=limit, check=False)
        except subprocess.TimeoutExpired:
            # Only what this has started
            for pid in pids(program) - before if len(before) == 0 else []:
                os.kill(pid, 15)
            raise Failed(f"no answer after {limit} seconds {tail(output)} {tail(errors)}") from None
        lines = output.read_text(errors="replace").strip().splitlines() if output.exists() else []
        if not lines or not lines[-1].startswith("Passed"):
            raise Failed((lines[-1] if lines else "ended without an answer") + "\n" + tail(errors))
        shutil.rmtree(log)


class Simulator:
    kind = PHONE
    folder = OUT / "iphonesimulator/Applications"

    def __init__(self, device):
        self.device = device
        private = Path("/Library/Developer/PrivateFrameworks/CoreSimulator.framework/Versions/A/Resources/bin/simctl")
        self.tool = os.environ.get("SIMCTL") or (str(private) if os.access(private, os.X_OK) else
                    subprocess.check_output(["xcrun", "-f", "simctl"], text=True).strip())
        self.roots = {}

    def run(self, *args, env=None):
        options = [arg for arg in args[1:] if str(arg).startswith("--")]
        rest = [arg for arg in args[1:] if arg not in options]
        done = subprocess.run([self.tool, args[0], *options, self.device, *rest], capture_output=True, text=True,
                              env={**os.environ, **{"SIMCTL_CHILD_" + k: v for k, v in (env or {}).items()}})
        if done.returncode:
            raise Failed(done.stderr.strip())
        return done.stdout.strip()

    def prepare(self, name):
        path, info = bundle(self, name)
        self.run("install", path)
        self.roots[name] = Path(self.run("get_app_container", info["CFBundleIdentifier"], "data"))

    def finish(self, name):
        # Bundles are large, and there may not be much space.
        if name in self.roots:
            self.run("uninstall", bundle(self, name)[1]["CFBundleIdentifier"])

    def profile(self, name):
        return Path(tempfile.mkdtemp(prefix="byo-check-", dir=self.roots[name] / "tmp"))

    def start(self, name, path, env, captures, limit, document=None):
        answer = self.roots[name] / "tmp/byo-check.txt"
        captured = Path(str(answer) + ".captured")
        captured.unlink(missing_ok=True)
        answer.write_text("starting")
        if captures:
            env = dict(env, BYO_CAPTURE_PREVIEW="1")
        identifier = bundle(self, name)[1]["CFBundleIdentifier"]
        self.run("launch", "--terminate-running-process", identifier, env=env)
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            result = answer.read_text(errors="replace") if answer.exists() else ""
            if result == "preview" and not captured.exists():
                self.run("io", "screenshot", str(captures) + ".png")
                captured.touch()
            elif result == "passed":
                return
            elif result.startswith("failed"):
                raise Failed(result)
            time.sleep(0.2)
        raise Failed(f"no answer after {limit} seconds")


def tail(path):
    return "\n".join(path.read_text(errors="replace").splitlines()[-8:]) if path.exists() else ""


def pids(program):
    found = subprocess.run(["pgrep", "-f", str(program)], capture_output=True, text=True).stdout
    return {int(pid) for pid in found.split()}


BUNDLES = {}


def bundles(target):
    """All bundles that were built, by the name of their app"""
    if target.kind not in BUNDLES:
        found = {}
        for path in sorted(target.folder.glob("*.app")):
            info = plistlib.loads((path / ("Contents/Info.plist" if target.kind == MAC else "Info.plist")).read_bytes())
            found[info["BYOApplication"]] = (path, info)
        BUNDLES[target.kind] = found
    return BUNDLES[target.kind]


def bundle(target, name):
    if name not in bundles(target):
        raise Failed(f"The app {name} was not built")
    return bundles(target)[name]


def steps(target, check, app):
    """What to start, one after the other: the app, the check and its phase"""
    if check == "startup":
        return [(app, "startup", "")]
    if check == "settings":
        names = [("task-manager", "sorting"), ("preferences", "appearance"), ("task-manager", "sorted"),
                 ("config-editor", "editing")]
        return [(app, name, "") for app, name in names]
    if check == "site":
        return [("browser", "site", ""), ("web-app", "site-app", "")]
    app, _, *phases = CHECKS[check]
    return [(app, check, phase) for phase in phases or [""]]


def run(target, check, app="", captures=None, limit=75):
    todo = steps(target, check, app)
    home = target.profile(todo[0][0])
    env = {f"XDG_{kind.upper()}_HOME": str(home / kind) for kind in ("data", "config", "state", "cache")}
    settings = home / "config/byo-os/settings"
    settings.mkdir(parents=True)
    document = server = None
    try:
        if check == "settings":
            (settings / "org.byo.ConfigEditor.toml").write_text("warned = true\n")
        elif check == "document":
            document = home / "Fruit #1 🍐.txt"
            document.write_text("Orchard 🍐")
        elif check == "site":
            server = serve(Site)
            env["BYO_SITE_PORT"] = str(server.server_port)
        elif check == "downloads":
            server = serve(Files)
            env["BYO_DOWNLOAD_PORT"] = str(server.server_port)
        elif check == "reader":
            shelf = home / "library/Books"
            shelf.mkdir(parents=True)
            book(home / "Orchard.epub")
            (home / "config/user-dirs.dirs").write_text(f'XDG_DOCUMENTS_DIR="{home}/library"\n')
            (settings / "org.byo.Reader.toml").write_text(f'folder = "{shelf}"\n')
        for name, wanted, phase in todo:
            path, _ = bundle(target, name)
            vars = dict(env, BYO_CHECK=wanted, BYO_CHECK_PHASE=phase)
            if check == "reader":
                vars["BYO_TEST_BOOK"] = str(home / "Orchard.epub" if phase == "import" else shelf / "Orchard.epub")
            picture = captures and captures / "-".join(filter(None, [target.kind, app or wanted, phase]))
            if wanted == "editing" and target.kind == MAC:
                follow(target, home, vars, limit)
            else:
                target.start(name, path, vars, picture, limit, document)
            if phase == "import" and (shelf / "Orchard.epub").read_bytes() != (home / "Orchard.epub").read_bytes():
                raise Failed("The imported book is another file")
        if check == "downloads" and (server.attempts != 2 or not server.resumed):
            raise Failed(f"Downloads began {server.attempts} times, resumed: {server.resumed}")
    finally:
        if server:
            server.shutdown()
        shutil.rmtree(home, ignore_errors=True)


def follow(target, home, env, limit):
    """Two apps at once: what one changes, the other hears about"""
    ready = home / "ready"
    with concurrent.futures.ThreadPoolExecutor() as pool:
        other = pool.submit(target.start, "task-manager", bundle(target, "task-manager")[0],
                            dict(env, BYO_CHECK="following", BYO_CHECK_READY=str(ready)), None, limit)
        while not ready.exists() and not other.done():
            time.sleep(0.1)
        if not other.done():
            target.start("config-editor", bundle(target, "config-editor")[0], env, None, limit)
        other.result()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("target", help="macosx, or the UDID of a booted simulator for tests")
    parser.add_argument("checks", nargs="*", help="which ones; startup is for every app")
    parser.add_argument("--app", action="append", default=[], help="only these apps for startup")
    parser.add_argument("--captures", type=Path, help="a folder for pictures of what is checked")
    parser.add_argument("--jobs", type=int, default=3, help="how many at once on a Mac")
    args = parser.parse_args()
    target = Mac() if args.target == "macosx" else Simulator(args.target)
    if args.captures:
        args.captures = args.captures.resolve()
        args.captures.mkdir(parents=True, exist_ok=True)
    known = [name for name, entry in CHECKS.items() if target.kind in entry[1]]
    if unknown := set(args.checks) - set(known) - {"startup"}:
        raise SystemExit("No such check here: " + ", ".join(sorted(unknown)))
    jobs = []
    for check in args.checks or ["startup", *known]:
        if check == "startup":
            jobs += [("startup", app) for app in args.app or bundles(target)]
        else:
            jobs.append((check, ""))
    failures = []

    def attempt(job):
        check, app = job
        begin = time.monotonic()
        try:
            run(target, check, app, args.captures)
            line = "Passed"
        except Failed as issue:
            failures.append(job)
            line = f"FAILED ({issue})"
        print(f"{check} {app}".strip(), f"{time.monotonic() - begin:.0f}s", line, flush=True)

    if target.kind == MAC:
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            list(pool.map(attempt, jobs))
    else:
        # One app is in front at a time. Install each only for its own checks.
        needed = [(job, {step[0] for step in steps(target, *job)}) for job in jobs]
        needed.sort(key=lambda entry: (sorted(entry[1])[0], len(entry[1])))
        for index, (job, apps) in enumerate(needed):
            try:
                for app in apps - set(target.roots):
                    target.prepare(app)
                attempt(job)
            except Failed as issue:
                failures.append(job)
                print(*job, f"FAILED ({issue})", flush=True)
            later = needed[index + 1][1] if index + 1 < len(needed) else set()
            for app in set(target.roots) - later:
                target.finish(app)
                del target.roots[app]
    print(f"{len(jobs) - len(failures)} of {len(jobs)} passed")
    if failures:
        raise SystemExit("Failed: " + ", ".join(" ".join(job).strip() for job in failures))


if __name__ == "__main__":
    main()
