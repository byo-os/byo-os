"""Open and install a local website in the Apple Browser."""
import http.server
import os
from pathlib import Path
import socketserver
import subprocess
import sys
import threading


class Loopback(http.server.ThreadingHTTPServer):
    def server_bind(self):
        # The fixture has no dependency on a reverse DNS lookup.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address


class Site(http.server.BaseHTTPRequestHandler):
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


if __name__ == "__main__":
    with Loopback(("127.0.0.1", 0), Site) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        script = "smoke.sh" if sys.argv[1:] else "document-test.sh"
        env = dict(os.environ, BYO_BROWSER_TEST="1", BYO_SITE_PORT=str(server.server_port))
        subprocess.run(["sh", str(Path(__file__).with_name(script)), *sys.argv[1:]],
                       env=env, check=True)
        print("Passed web app installation and launch")
