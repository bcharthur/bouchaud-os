#!/usr/bin/env python3
"""BOUCHAUD_REGIME_HOTE_V1 : le releve lit les phases sous charge, et elles seules."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from preuve_reveils_locale import regime_hote  # noqa: E402

BANC = """\
    comptes au repos : preuve_hote=kvm-steal externe_us=900 inexplique_us=900 vol_hote_pour_mille=0
    attribution au repos : reveils=300 tic_ecart_pire_us=9999 tic_ecarts_gt_2ms=99 masque_pire_us=1
    comptes sous charge (normal) : preuve_hote=kvm-steal externe_us=10 inexplique_us=20 inexplique_pire_us=7
    attribution sous charge (normal) : reveils=300 tic_ecart_pire_us=0 tic_rip=0x0 tic_ecarts_gt_2ms=0 x=1
    comptes sous charge (interactif) : preuve_hote=kvm-steal externe_us=1 inexplique_us=4963 inexplique_pire_us=2306
    attribution sous charge (interactif) : reveils=300 tic_ecart_pire_us=11846 tic_rip=0x85705b tic_ecarts_gt_2ms=6 x=1
"""


class RegimeHote(unittest.TestCase):
    def test_phases_sous_charge_seulement(self):
        self.assertEqual(regime_hote(BANC), {
            "phases_sous_charge": 2, "trous_tic_gt_2ms_median": 3, "trous_tic_gt_2ms_pire": 6,
            "tic_ecart_pire_us": 11846, "vole_declare_us": 11, "inexplique_us": 4983})

    def test_banc_muet(self):
        r = regime_hote("")
        self.assertEqual((r["phases_sous_charge"], r["trous_tic_gt_2ms_median"], r["tic_ecart_pire_us"]), (0, None, None))


if __name__ == "__main__":
    unittest.main()
