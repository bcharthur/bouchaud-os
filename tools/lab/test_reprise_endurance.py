import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import endurance as e


class Reprise(unittest.TestCase):
    def setUp(self):
        dossier = tempfile.TemporaryDirectory()
        self.addCleanup(dossier.cleanup)
        self.a = SimpleNamespace(heures=24, programme=["Cube"], sortie=Path(dossier.name), reprendre=False)
        self.instant = 100
        self.version = "abc"
        self.addCleanup(patch.stopall)
        patch.object(e.time, "time", side_effect=lambda: self.instant).start()
        patch.object(e.time, "sleep", side_effect=InterruptedError).start()
        patch.object(e, "journal_serie", return_value="").start()
        patch.object(e, "lit_rendu", return_value={}).start()
        patch.object(e.bplab, "interroge", side_effect=lambda *_: {
            "update-status": {"build_commit": self.version, "boot_id": 1}}).start()
        with self.assertRaises(InterruptedError):
            e.mesure(self.a)
        self.a.reprendre = True
        self.instant += 60

    def test_continuite(self):
        with self.assertRaises(InterruptedError):
            e.mesure(self.a)
        etat = json.loads((self.a.sortie / "etat.json").read_text())
        self.assertEqual([x["t"] for x in etat["releves"]], [100, 160])
        self.assertEqual(etat["debut"], 100)

    def test_interruption(self):
        self.instant += 700
        self.assertEqual(e.mesure(self.a), 1)
        self.assertEqual(e.mesure(self.a), 1)

    def test_coupure_avant_rapport_final(self):
        self.instant += 700
        rapport = self.a.sortie / "rapport.json"
        with patch.object(e, "publie_rapport", side_effect=InterruptedError):
            with self.assertRaises(InterruptedError):
                e.mesure(self.a)
        self.assertFalse(json.loads(rapport.read_text())["termine"])
        point = self.a.sortie / "etat.json"
        avant = point.read_bytes()
        etat = json.loads(avant)
        self.assertTrue(etat["termine"])
        attendu = dict(build=self.version, niveau="PHYSICAL", programmes=["Cube"],
                       termine=True, **etat["verdict"])
        with patch.object(e.bplab, "interroge") as interroge:
            for cas in ("obsolete", "absent"):
                with self.subTest(cas=cas):
                    if cas == "absent":
                        rapport.unlink()
                    self.assertEqual(e.mesure(self.a), 1)
                    self.assertEqual(json.loads(rapport.read_text()), attendu)
                    self.assertEqual(point.read_bytes(), avant)
            interroge.assert_not_called()

    def test_version(self):
        self.version = "def"
        self.assertEqual(e.mesure(self.a), 1)

    def test_contrat(self):
        self.a.heures = 1
        with self.assertRaises(ValueError):
            e.mesure(self.a)


if __name__ == "__main__":
    unittest.main()
