"""Le relais OTA (tools/lab/relais_ota_github.sh) : un transport, jamais une confiance.

`gh` est remplace par un faux qui depose une release prefabriquee. On verifie que
le relais refuse une release incomplete ou alteree, ne sert que les fichiers de
SHA256SUMS, en lecture seule, et seulement sur la boucle locale.
"""
import hashlib
import os
import shutil
import socket
import stat
import subprocess
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "relais_ota_github.sh"
NODE = shutil.which("node")


def port_libre():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


@unittest.skipUnless(NODE and shutil.which("sh") and shutil.which("sha256sum"), "node, sh et sha256sum requis")
class RelaisOta(unittest.TestCase):
    def setUp(self):
        self.t = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.t, True)
        self.release = self.t / "fixture"
        self.release.mkdir()
        self.bin = self.t / "bin"
        self.bin.mkdir()
        gh = self.bin / "gh"
        # `gh release download TAG -R DEPOT -D DIR` et `gh run download N -R DEPOT -n NOM -D DIR`
        gh.write_text('#!/bin/sh\nwhile [ $# -gt 0 ]; do [ "$1" = -D ] && d=$2; shift; done\ncp -r "$BO_FIXTURE"/. "$d"/\n')
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
        self.port = port_libre()
        self.env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", BO_FIXTURE=str(self.release),
                        BO_RELAIS_PORT=str(self.port), BO_RELAIS_DIR=str(self.t / "travail"),
                        BO_NODE=NODE, BO_SHA256SUM="sha256sum", no_proxy="*")

    def fabrique(self, fichiers, sommes=None):
        for nom, contenu in fichiers.items():
            (self.release / nom).write_bytes(contenu)
        lignes = sommes if sommes is not None else [
            f"{hashlib.sha256(c).hexdigest()}  {n}" for n, c in fichiers.items() if n != "SHA256SUMS"]
        (self.release / "SHA256SUMS").write_text("\n".join(lignes) + "\n")

    def lance(self, *args):
        return subprocess.Popen(["sh", str(SCRIPT), *args], env=self.env, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True)

    def get(self, chemin):
        ouvre = urllib.request.build_opener(urllib.request.ProxyHandler({})).open
        try:
            with ouvre(f"http://127.0.0.1:{self.port}{chemin}", timeout=5) as r:
                return r.status, r.read()
        except urllib.error.HTTPError as e:
            return e.code, b""

    def test_sert_ce_que_sha256sums_nomme_et_rien_d_autre(self):
        self.fabrique({"manifest": b"M", "manifest.sig": b"S" * 64, "system-slot.img.part000": b"P" * 1000})
        (self.release / "secret.txt").write_text("ne pas servir")
        p = self.lance("release", "trigkey-s7-2026.12")
        self.addCleanup(p.kill)
        self.assertTrue(p.stdout.readline().startswith("RELAIS_PRET"))
        self.assertEqual(self.get("/rel/manifest"), (200, b"M"))
        self.assertEqual(self.get("/rel/system-slot.img.part000")[1], b"P" * 1000)
        self.assertEqual(self.get("/rel/SHA256SUMS")[0], 200)
        for refuse in ("/rel/secret.txt", "/rel/../x", "/rel/%2e%2e/manifest", "/manifest", "/rel/", "/rel/a/b"):
            self.assertEqual(self.get(refuse)[0], 404, refuse)

    def test_artefact_de_run_aussi(self):
        self.fabrique({"manifest": b"M", "manifest.sig": b"S" * 64})
        p = self.lance("run", "12345", "release-trigkey-signee")
        self.addCleanup(p.kill)
        self.assertTrue(p.stdout.readline().startswith("RELAIS_PRET"))
        self.assertEqual(self.get("/rel/manifest.sig")[0], 200)

    def test_fichier_altere_refuse(self):
        self.fabrique({"manifest": b"M", "manifest.sig": b"S" * 64})
        (self.release / "manifest").write_bytes(b"altere")
        p = self.lance("release", "t")
        self.assertEqual(p.wait(timeout=20), 1)
        self.assertIn("RELAIS_REFUS", p.stderr.read())

    def test_release_incomplete_refusee(self):
        self.fabrique({"manifest": b"M"})
        p = self.lance("release", "t")
        self.assertEqual(p.wait(timeout=20), 1)
        self.assertIn("incomplete", p.stderr.read())

    def test_usage(self):
        self.assertEqual(self.lance().wait(timeout=20), 2)
        self.assertEqual(self.lance("release").wait(timeout=20), 2)
        self.assertEqual(self.lance("run", "1").wait(timeout=20), 2)


if __name__ == "__main__":
    unittest.main()
