"""Contrôles hôte du volume, sans artefact JetBrains ni réseau."""
import contextlib
import gzip
import io
import ipaddress
from pathlib import Path
import struct
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "paquets"))
from volume_rustrover import construit, JAVA
from run_rustrover_volume import verifie


class Volume(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        d = Path(tmp.name)
        self.stage, self.miroir = d / "stage", d / "miroir"
        for nom in ("rustrover.args", "usr/bin/Xvfb", JAVA + "bin/java",
                    JAVA + "lib/security/cacerts", JAVA + "lib/libawt_xawt.so",
                    "opt/rustrover/product-info.json", "autorun", "persist/prive",
                    "usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https",
                    "usr/bin/git-faux", "usr/libexec/git-core/git-extra",
                    "bin/xbridge", "lib/ld-musl-x86_64.so.1", "lib/libc.musl-x86_64.so.1"):
            f = self.stage / nom
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(b"test")

    def index(self, nom="index"):
        p = self.stage.parent / nom
        with contextlib.redirect_stdout(io.StringIO()):
            construit(self.stage, self.miroir, p, ipaddress.ip_address("127.0.0.1"), 8765)
        return p.read_bytes()

    def test_multibloc(self):
        with (self.stage / "opt/rustrover/test").open("wb") as f:
            f.truncate(9 << 20)
        index = self.index()
        self.assertEqual(self.index("second"), index)
        self.assertEqual(len(index), 10 + 2 * 36)
        fichiers = verifie(index, self.miroir)
        archive = b"".join(gzip.decompress(p.read_bytes()) for p in fichiers.values())
        self.assertEqual(len(archive), struct.unpack(">I", index[6:10])[0])
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            self.assertIn("opt/rustrover/test", tar.getnames())
            for requis in ("usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https"):
                self.assertIn(requis, tar.getnames())
            for interdit in ("usr/bin/git-faux", "usr/libexec/git-core/git-extra", "autorun", "persist/prive", "bin/xbridge",
                             "lib/ld-musl-x86_64.so.1", "lib/libc.musl-x86_64.so.1"):
                self.assertNotIn(interdit, tar.getnames())

    def test_corruption(self):
        index = self.index()
        bloc = next(iter(verifie(index, self.miroir).values()))
        data = bytearray(bloc.read_bytes())
        data[-1] ^= 1
        bloc.write_bytes(data)
        with self.assertRaisesRegex(ValueError, "empreinte"):
            verifie(index, self.miroir)
        with self.assertRaisesRegex(ValueError, "incomplet"):
            verifie(index[:-1], self.miroir)

    def test_lien_refuse(self):
        (self.stage / "opt/rustrover/lien").symlink_to("../../persist/prive")
        with self.assertRaisesRegex(ValueError, "lien"):
            self.index()

    def test_ancres_obligatoires(self):
        (self.stage / JAVA / "lib/security/cacerts").rename(self.stage / "hors-volume")
        with self.assertRaisesRegex(ValueError, "cacerts"):
            self.index()


if __name__ == "__main__":
    unittest.main()
