#!/usr/bin/env python3
"""Reception et comparaison du releve Linux, sans carte."""
import base64
import contextlib
import hashlib
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

sys.path.insert(0, str(Path(__file__).parent))
import registres_gfx as rg

EN_TETE = "\n".join(f"#define mm{n} 0x{v:04x}\n#define mm{n}_BASE_IDX 0" for n, v in
                    (("CP_ME_CNTL", 0x86), ("GRBM_CNTL", 0), ("CP_RB0_CNTL", 0x41), ("RLC_X", 0x90)))


def dit(f, *a):
    s = io.StringIO()
    with contextlib.redirect_stdout(s):
        f(*a)
    return s.getvalue()


class Releve(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.d = Path(self.t.name)
        self.addCleanup(self.t.cleanup)

    def test_suite_nomme_ce_qui_manque_dans_l_ordre(self):
        (self.d / "trace.txt").write_text("".join(
            f" modprobe-1 [000] ..... 1.0: amdgpu_device_wreg: 0x1638, 0x{r:08x}, 0x{v:08x}\n" for r, v in
            ((0x2090, 7), (0x16282, 1), (0x2086, 0x15000000), (0x2000, 0xff), (0x2086, 0), (0x2041, 5))))
        (self.d / "j").write_text("BOUCHAUD_AMD_ECRIT r=2086 v=0\nBOUCHAUD_AMD_ECRIT r=2041 v=4\nBOUCHAUD_AMD_ECRIT r=2077 v=1\n")
        (self.d / "h").write_text(EN_TETE)
        s = dit(rg.suite, str(self.d), str(self.d / "j"), str(self.d / "h")).splitlines()
        self.assertEqual([l.split()[0] for l in s], ["JAMAIS_ECRIT", "JAMAIS_ECRIT", "AUTRE_VALEUR", "NOUS_SEULS", "SUITE"])
        self.assertIn("RLC_X", s[0])
        self.assertIn("GRBM_CNTL", s[1])
        self.assertIn("CP_RB0_CNTL", s[2])
        self.assertIn("linux=5 bouchaud=3 jamais_ecrits=2 autres_valeurs=1", s[4])  # le SMU n'est pas du bloc

    def test_suite_vide_refusee(self):
        for f in ("trace.txt", "j", "h"):
            (self.d / f).write_text("")
        with self.assertRaises(SystemExit):
            rg.suite(str(self.d), str(self.d / "j"), str(self.d / "h"))

    def test_releve_incomplet_refuse(self):
        (self.d / "registres.txt").write_text("0 02000 00000001\n1 02000 00000001\n")
        with self.assertRaises(SystemExit):
            rg.lit_linux(str(self.d))

    def test_reception(self):
        corps = io.BytesIO()
        with tarfile.open(fileobj=corps, mode="w:gz") as a:
            for nom, texte in (("releve/trace.txt", b"x"), ("../../dehors", b"y"), ("releve/.cache", b"z")):
                m = tarfile.TarInfo(nom)
                m.size = len(texte)
                a.addfile(m, io.BytesIO(texte))
            lien = tarfile.TarInfo("releve/lien")
            lien.type, lien.linkname = tarfile.SYMTYPE, "/etc/passwd"
            a.addfile(lien)
        corps, sortie = corps.getvalue(), self.d / "recu"
        fil = threading.Thread(target=dit, args=(rg.recoit, str(sortie), 18765), daemon=True)
        fil.start()
        time.sleep(0.5)

        def poste(somme):
            r = urllib.request.Request("http://127.0.0.1:18765/releve-linux", base64.encodebytes(corps), {"X-Sha256": somme})
            return urllib.request.urlopen(r, timeout=5).read().decode()
        with self.assertRaises(urllib.error.HTTPError):
            poste("0" * 64)
        somme = hashlib.sha256(corps).hexdigest()
        self.assertEqual(poste(somme), f"RECU {somme}\n")
        fil.join(5)
        self.assertFalse(fil.is_alive())
        self.assertEqual(sorted(p.name for p in sortie.iterdir()), ["dehors", "trace.txt"])


if __name__ == "__main__":
    unittest.main()
