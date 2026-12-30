#!/usr/bin/env python3
"""recoit.py DOSSIER ADRESSE:PORT -- sert DOSSIER/racine.tgz, range DOSSIER/preuves.tgz."""
import hashlib
import http.server
import os
import sys

DOSSIER, ecoute = os.path.realpath(sys.argv[1]), sys.argv[2].rsplit(":", 1)


class Service(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/racine.tgz":
            return self.send_error(404)
        with open(f"{DOSSIER}/racine.tgz", "rb") as f:
            self.send_response(200)
            self.send_header("Content-Length", str(os.fstat(f.fileno()).st_size))
            self.end_headers()
            while bloc := f.read(1 << 20):
                self.wfile.write(bloc)

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        if self.path != "/preuves" or not 0 < n <= 256 << 20:
            return self.send_error(404)
        corps = self.rfile.read(n)
        if hashlib.sha256(corps).hexdigest() != self.headers.get("X-Sha256"):
            return self.send_error(400)
        # Chaque envoi contient tout ce qui precede : le dernier remplace.
        with open(f"{DOSSIER}/preuves.tgz.neuf", "wb") as f:
            f.write(corps)
        os.replace(f"{DOSSIER}/preuves.tgz.neuf", f"{DOSSIER}/preuves.tgz")
        self.send_response(200)
        self.end_headers()
        print("PREUVES_RECUES", n, flush=True)


http.server.ThreadingHTTPServer((ecoute[0], int(ecoute[1])), Service).serve_forever()
