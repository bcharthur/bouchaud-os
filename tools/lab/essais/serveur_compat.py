#!/usr/bin/env python3
"""Sert compat.html en local, pose des cookies et dit lesquels reviennent.

    python3 tools/lab/essais/serveur_compat.py [PORT]
"""
import http.server
import sys
from pathlib import Path

ICI = Path(__file__).resolve().parent


class Sonde(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        chemin = self.path.split("?")[0]
        corps, genre, cookies = b"", "text/plain; charset=utf-8", []
        if chemin in ("/", "/compat.html"):
            corps, genre = (ICI / "compat.html").read_bytes(), "text/html; charset=utf-8"
        elif chemin == "/pose-cookies":
            cookies = ["lax=1; Path=/; SameSite=Lax", "strict=1; Path=/; SameSite=Strict",
                       "cache=1; Path=/; HttpOnly", "dure=1; Path=/; Max-Age=86400"]
            corps = b"ok"
        elif chemin == "/relit-cookies":
            corps = self.headers.get("Cookie", "").encode()
        elif chemin != "/compat-resultat":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", genre)
        self.send_header("Cache-Control", "no-store")
        for c in cookies:
            self.send_header("Set-Cookie", c)
        self.send_header("Content-Length", str(len(corps)))
        self.end_headers()
        self.wfile.write(corps)


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8777
    http.server.ThreadingHTTPServer(("127.0.0.1", port), Sonde).serve_forever()
