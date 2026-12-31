"""Exercise actual WKDownload requests against a disposable loopback server."""

import http.server
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import time


class Files(http.server.BaseHTTPRequestHandler):
    resumed = threading.Event()
    attempts = 0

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
                self.resumed.set()
        self.send_response(206 if start else 200)
        if start:
            self.send_header("Content-Range", f"bytes {start}-{size-1}/{size}")
        if self.path == "/restart":
            Files.attempts += 1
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
                if self.path == "/restart" and Files.attempts == 1:
                    time.sleep(0.075)
                if self.path == "/slow" and not start:
                    time.sleep(0.075)
        except (ConnectionResetError, BrokenPipeError):
            pass


if __name__ == "__main__":
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Files) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        script = "smoke.sh" if sys.argv[1:] else "document-test.sh"
        env = dict(os.environ, BYO_BROWSER_TEST="1", BYO_DOWNLOAD_PORT=str(server.server_port))
        subprocess.run(["sh", str(Path(__file__).with_name(script)), *sys.argv[1:]],
                       env=env, check=True)
        if Files.attempts != 2:
            raise SystemExit("Expected a full restart without range support")
        if not Files.resumed.is_set():
            raise SystemExit("WebKit did not request the remaining bytes")
        print("Passed concurrent downloads, HTTP range resume and private cleanup")
