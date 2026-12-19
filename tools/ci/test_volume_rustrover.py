"""Contrôles hôte du volume, sans artefact JetBrains ni réseau."""
import contextlib
import gzip
import io
import ipaddress
import json
from pathlib import Path
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "paquets"))
from volume_rustrover import (APPLETS, CACHE_PLUGINS, CARGO, CLAUDE, CONNEXION, JAVA, MODULES, OUTILS, REQUIS,
                              construit, construit_outils, construit_rust)
from run_rustrover_volume import verifie


class Volume(unittest.TestCase):
    def fichiers_et_applets(self, requis, tar):
        """Ces fichiers et les liens BusyBox, rien d'autre."""
        self.assertEqual(sorted(requis), sorted(m.name for m in tar if m.isreg()))
        liens = [m for m in tar if not m.isreg()]
        self.assertEqual(sorted("usr/bin/" + a for a in APPLETS), sorted(m.name for m in liens))
        self.assertTrue(all(m.islnk() and m.linkname == "bin/busybox" for m in liens))

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        d = Path(tmp.name)
        self.stage, self.miroir = d / "stage", d / "miroir"
        for nom in ("rustrover.args", "usr/bin/Xvfb", JAVA + "bin/java",
                    JAVA + "lib/security/cacerts", JAVA + "lib/libawt_xawt.so",
                    "opt/rustrover/product-info.json", "autorun", "persist/prive",
                    "usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https",
                    "usr/libexec/git-core/git-receive-pack",
                    "usr/bin/git-faux", "usr/libexec/git-core/git-extra",
                    "bin/xbridge", "lib/ld-musl-x86_64.so.1", "lib/libc.musl-x86_64.so.1"):
            f = self.stage / nom
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(b"test")

        self.ide = self.stage / "opt/rustrover"
        (self.stage / CACHE_PLUGINS).parent.mkdir()
        (self.stage / CACHE_PLUGINS).write_bytes(b"cache")
        for chemin in MODULES:
            module = self.ide / "plugins" / chemin
            module.parent.mkdir(parents=True, exist_ok=True)
            module.touch()
        layout = []
        for nom in sorted(REQUIS | {"com.jetbrains.performancePlugin"}):
            chemins = [f"plugins/{nom}-{i}.jar" for i in range(2)]
            for chemin in chemins:
                (self.ide / chemin).touch()
            layout.append(dict(kind="plugin", name=nom, classPath=chemins))
        (self.ide / "product-info.json").write_text(json.dumps(dict(layout=layout)))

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
            self.assertIn(CACHE_PLUGINS, tar.getnames())
            for requis in ("usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https",
                           "usr/libexec/git-core/git-receive-pack"):
                self.assertIn(requis, tar.getnames())
            for interdit in ("usr/bin/git-faux", "usr/libexec/git-core/git-extra", "autorun", "persist/prive", "bin/xbridge",
                             "lib/ld-musl-x86_64.so.1", "lib/libc.musl-x86_64.so.1"):
                self.assertNotIn(interdit, tar.getnames())

    def test_cache_distribution_reduite(self):
        for jar in self.ide.glob("plugins/com.jetbrains.performancePlugin-*.jar"):
            jar.unlink()
        archives = verifie(self.index(), self.miroir)
        archive = b"".join(gzip.decompress(p.read_bytes()) for p in archives.values())
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            self.assertNotIn(CACHE_PLUGINS, tar.getnames())
            self.assertIn("opt/rustrover/plugins/com.jetbrains.rust-0.jar", tar.getnames())
        self.assertEqual((self.stage / CACHE_PLUGINS).read_bytes(), b"cache")

    def test_module_indirect(self):
        (self.ide / "plugins/jcef-plugin/lib/modules/intellij.platform.ui.jcef.jar").unlink()
        with self.assertRaisesRegex(ValueError, "ui.jcef"):
            self.index()

    def test_plugin_partiel(self):
        (self.ide / "plugins/com.jetbrains.performancePlugin-0.jar").unlink()
        with self.assertRaisesRegex(ValueError, "incomplet"):
            self.index()

    def test_plugins_obligatoires(self):
        for nom in ("org.jetbrains.plugins.terminal", "com.intellij.modules.jcef", "com.intellij.nativeDebug"):
            with self.subTest(nom=nom):
                jars = list(self.ide.glob(f"plugins/{nom}-*.jar"))
                for jar in jars:
                    jar.unlink()
                with self.assertRaisesRegex(ValueError, nom):
                    self.index()
                for jar in jars:
                    jar.touch()

    def test_connexions_sans_profils(self):
        github = "opt/rustrover/plugins/vcs-github/lib/"
        requis = [*OUTILS, *CONNEXION, github + "intellij.vcs.github.jar",
                  "etc/terminfo/x/xterm-256color",
                  "usr/lib/rust/bin/cargo", "usr/lib/rust/bin/rustc", CARGO + "config.toml"]
        for chemin in [*requis, "etc/passwd", github + "profil.json", "usr/lib/claude-code/.credentials.json", *CLAUDE,
                       "home/atelier/.codex/auth.json", "usr/bin/xdg-open-local", "root/.gitconfig"]:
            f = self.stage / chemin
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(b"test")
        p = self.stage.parent / "clients.index"
        with contextlib.redirect_stdout(io.StringIO()):
            construit_rust(self.stage, self.miroir, p, ipaddress.ip_address("127.0.0.1"), 8765)
        blocs = verifie(p.read_bytes(), self.miroir)
        archive = b"".join(gzip.decompress(p.read_bytes()) for p in blocs.values())
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            self.fichiers_et_applets(requis, tar)

    def test_complement_rust(self):
        requis = [*OUTILS, "usr/lib/rust/bin/cargo", "usr/lib/rust/bin/rustc", CARGO + "config.toml"]
        for chemin in [*requis, CARGO + "credentials.toml", "usr/lib/autre.so", "usr/bin/ld-faux"]:
            f = self.stage / chemin
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(b"test")
        p = self.stage.parent / "rust.index"
        with contextlib.redirect_stdout(io.StringIO()):
            construit_rust(self.stage, self.miroir, p, ipaddress.ip_address("127.0.0.1"), 8765)
        blocs = verifie(p.read_bytes(), self.miroir)
        archive = b"".join(gzip.decompress(f.read_bytes()) for f in blocs.values())
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            self.fichiers_et_applets(requis, tar)
        (self.stage / "usr/bin/ld").unlink()
        with self.assertRaisesRegex(ValueError, "usr/bin/ld"):
            construit_rust(self.stage, self.miroir, p, ipaddress.ip_address("127.0.0.1"), 8765)

    def test_outils_signes(self):
        complement = ("usr/bin/python3", "usr/lib/python3.12/os.py", "etc/ssl/cert.pem")
        stage = self.stage.parent / "outils"
        for chemin in (*CLAUDE, *complement, "usr/lib/claude-code/.credentials.json", "etc/passwd", "home/x"):
            f = stage / chemin
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(chemin.encode())
        d = self.stage.parent
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", d / "cle.pem"], check=True)
        subprocess.run(["openssl", "pkey", "-in", d / "cle.pem", "-pubout", "-out", d / "pub.pem"], check=True)
        with contextlib.redirect_stdout(io.StringIO()):
            construit_outils(stage, self.miroir, d / "outils.index", d / "cle.pem", 7)
        index = (d / "outils.index").read_bytes()
        magie, sequence, taille = struct.unpack(">8sQI", index[:20])
        self.assertEqual((magie, sequence, len(index)), (b"BOOUTIL1", 7, 20 + 36 + 64))
        (d / "msg").write_bytes(index[:-64])
        (d / "sig").write_bytes(index[-64:])
        self.assertEqual(0, subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", d / "pub.pem",
                                            "-in", d / "msg", "-sigfile", d / "sig"], capture_output=True).returncode)
        # Mêmes blocs que les autres volumes, donc même contrôle.
        blocs = verifie(b"\0" * 6 + index[16:-64], self.miroir)
        with tarfile.open(fileobj=io.BytesIO(b"".join(gzip.decompress(p.read_bytes()) for p in blocs.values()))) as tar:
            self.assertEqual(sorted((*CLAUDE, *complement)), sorted(tar.getnames()))
        with self.assertRaisesRegex(ValueError, "signature"):
            construit_outils(stage, self.miroir, d / "autre.index", d / "absente.pem", 8)
        self.assertFalse((d / "autre.index").exists())
        (stage / "usr/bin/claude").unlink()
        with self.assertRaisesRegex(ValueError, "usr/bin/claude"):
            construit_outils(stage, self.miroir, d / "autre.index", d / "cle.pem", 8)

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
