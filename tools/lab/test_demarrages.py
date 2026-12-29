#!/usr/bin/env python3
"""Le jugement de la serie de demarrages : un silence n'est jamais un succes."""
import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import demarrages as d  # noqa: E402

AVANT = {"boot_id": 1}
VU = {"update-status": {"boot_id": 2, "build_commit": "abcdef0", "slot": "B", "boot_reason": "actif",
                        "recovery": False, "health_confirmed": True},
      "status": {"service_deaths": 0, "process_abnormal_exits": 0, "audit": {"sain": True}},
      "usb-status": {"claviers": 1, "souris": 0}}


class Juge(unittest.TestCase):
    def juge(self, serie="ok", **maj):
        vu = copy.deepcopy(VU)
        for cle, valeurs in maj.items():
            vu[cle.replace("_", "-")].update(valeurs)
        return d.juge(AVANT, vu, serie, VU)

    def test_sain(self):
        self.assertEqual(self.juge(), [])

    def test_chaque_defaut_est_vu(self):
        for cle, valeurs, raison in (
                ("update_status", {"boot_id": 1}, "nouveau_demarrage"),
                ("update_status", {"slot": "A"}, "meme_slot"),
                ("update_status", {"build_commit": "1234567"}, "meme_build"),
                ("update_status", {"boot_reason": "rollback_candidat_epuise"}, "raison_actif"),
                ("update_status", {"recovery": True}, "sans_recovery"),
                ("update_status", {"health_confirmed": False}, "sante_confirmee"),
                ("status", {"service_deaths": 1}, "aucune_mort_de_service"),
                ("status", {"process_abnormal_exits": 1}, "aucune_sortie_anormale"),
                ("status", {"audit": {"sain": False}}, "auditeur_sain"),
                ("usb_status", {"claviers": 0}, "clavier_vu")):
            self.assertEqual(self.juge(**{cle: valeurs}), [raison])

    def test_silence_et_panique(self):
        self.assertIn("sante_confirmee", d.juge(AVANT, {}, "", VU))
        self.assertEqual(self.juge(serie=""), ["journal_lu"])
        self.assertEqual(self.juge(serie="x KERNEL PANIC y"), ["sans_panique"])


class Resume(unittest.TestCase):
    def test_verdicts(self):
        bon, rate = {"n": 1, "echecs": [], "sante_s": 40}, {"n": 2, "echecs": ["meme_slot"], "sante_s": None}
        self.assertEqual(d.resume([bon, bon], 2)["verdict"], "PASS")
        self.assertEqual(d.resume([bon], 2)["verdict"], "INCOMPLET")
        self.assertEqual(d.resume([bon, rate], 2)["verdict"], "FAIL")
        self.assertEqual(d.resume([], 2)["verdict"], "INCOMPLET")


if __name__ == "__main__":
    unittest.main()
