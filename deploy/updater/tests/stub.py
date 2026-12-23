"""GitHub and ntfy for e2e.sh: serves /www (a git repository over plain HTTP and
check-runs answers as files) and writes POSTed messages to /www/messages."""

import http.server


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args):
        super().__init__(*args, directory="/www")

    def do_POST(self):
        text = self.rfile.read(int(self.headers["Content-Length"])).decode()
        with open("/www/messages", "a", encoding="utf-8") as out:
            out.write(f"[{self.headers['Priority']}] {self.headers['Title']}: {text}")
        self.send_response(200)
        self.end_headers()


http.server.ThreadingHTTPServer(("", 80), Handler).serve_forever()
