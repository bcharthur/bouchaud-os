"""Contrôle du premier scan sans radio ni VM."""
import contextlib
import io
from pathlib import Path
import sys
import unittest
import tempfile
from unittest.mock import Mock, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1]), *sys.path]):
    from banc_bluetooth import Banc


class Recherche(unittest.TestCase):
    ligne = "c0:ff:ee:00:11:22 rssi=-56 type=1 Clavier du banc"

    def verifie(self, premier, attendu):
        banc = Banc.__new__(Banc)
        banc.qemu = Mock()
        banc.qemu.poll.return_value = None
        trace = (f"+ bluetooth scan\n{premier}\n+ bluetooth connecte adresse 6 1\n"
                 f"TUE 0\n+ bluetooth scan\n{self.ligne}\n")
        banc.texte = lambda: trace
        sortie = io.StringIO()
        with contextlib.redirect_stdout(sortie):
            self.assertEqual(banc.premier_scan(self.ligne), attendu)
        if not attendu:
            self.assertIn("BT_SCAN_DIAGNOSTIC", sortie.getvalue())
            self.assertNotIn("confidentiel", sortie.getvalue())
            self.assertNotIn(self.ligne, sortie.getvalue())

    def test_present(self):
        self.verifie(self.ligne, True)

    def test_seulement_apres_relance(self):
        self.verifie("confidentiel", False)

    def test_ligne_entremelee(self):
        self.verifie("confidentiel" + self.ligne, False)

    def test_nom_incomplet(self):
        self.verifie(self.ligne[:-1], False)

    def test_annonce_apres_relance_avec_charges(self):
        banc = Banc.__new__(Banc)
        banc.qemu = Mock()
        banc.qemu.poll.return_value = None
        with tempfile.TemporaryDirectory() as dossier:
            banc.serie = Path(dossier) / "serie.log"
            prefixe = "[14:00:00][CPU=51% RAM=0/1971MiB(0%) DISK=NVMe:r517660/w0KiB/s][FPS: --] "
            banc.serie.write_text(f"{self.ligne}\n[13:59:59][=][FPS: --] TUE 0\n"
                                  f"\x1b[90m{prefixe}\x1b[0m{self.ligne}\r\n")
            fin = banc.attend("^TUE 0", 1).end()
            self.assertEqual(banc.texte()[fin:], "\n" + self.ligne + "\n")
            self.assertTrue(banc.attend("^" + self.ligne, 1, fin))
