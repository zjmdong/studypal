"""A local stand-in for the release server. GET /mode/<name> chooses what it offers next."""
import json, os, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

folder, port = sys.argv[1], int(sys.argv[2])
version = sys.argv[3]
name = f"StudyPal_{version}_aarch64.app.tar.gz"
mode = "good"
notes = "## 0.4.0\n\n- 全新的 **原生界面**\n- 公式也能显示：$x^2=4$\n- 更新后，对话和设置都会保留"


def read(file):
    with open(os.path.join(folder, file), "rb") as f:
        return f.read()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        global mode
        if self.path.startswith("/mode/"):
            mode = self.path[6:]
            return self.answer(b"ok")
        if self.path == "/latest.json":
            # "broken" is a signed file that is no app, "old" a version this app already has.
            package = "broken" if mode == "broken" else name
            item = {"signature": read(package + ".sig").decode().strip(), "url": f"http://127.0.0.1:{port}/v{version}/{name}"}
            offered = "0.1.0" if mode == "old" else version
            return self.answer(json.dumps({"version": offered, "notes": notes, "pub_date": "2026-01-01T00:00:00Z", "platforms": {"darwin-aarch64": item}}).encode())
        if self.path != f"/v{version}/{name}":
            return self.send_error(404)
        if mode == "missing":
            return self.send_error(503)
        data = read("broken" if mode == "broken" else name)
        if mode == "damaged":
            data = data[:-32]
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            if mode == "cut":
                self.wfile.write(data[: len(data) // 3])
                self.close_connection = True
            elif mode == "slow":
                for i in range(0, len(data), 1 << 20):
                    self.wfile.write(data[i : i + (1 << 20)])
                    time.sleep(0.1)
            else:
                self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def answer(self, data):
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
