#!/usr/bin/env python3
"""BOUCHAUD_C22_PURGE_10MS_V1 : le bilan n'adopte 10 ms que sur preuve complete."""
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools" / "ci"))
import c22_purge_bilan as b  # noqa: E402


def lots(delai, lot, verts=6, m2=200_000, rc=0):
    out = []
    for e in range(1, 7):
        out.append(f"C22_MESURE delai={delai} lot={lot} essai={e} MEMOIRE_PROCESSUS pid=9 image=WebContent "
                   f"m0_kio=1 m1_kio=2 m2_kio={m2} g1_kio=1 g2_kio=0 verdict=borne")
        out.append(f"C22_PURGE delai={delai} lot={lot} essai={e} rc={rc} vert={1 if e <= verts else 0}")
    return out


class Bilan(unittest.TestCase):
    def juge(self, par_artefact):
        with tempfile.TemporaryDirectory() as d:
            for nom, lignes in par_artefact.items():
                p = Path(d) / nom
                p.mkdir()
                (p / "c22-purge.txt").write_text("\n".join(lignes) + "\n")
            return b.bilan(*b.lit(Path(d)))

    def complet(self, **surcharges):
        a = {f"ladybird-c22-purge-{d}-{l}": lots(d, l) for d in ("0", "10") for l in ("1", "2", "3", "4", "pression")}
        a.update(surcharges)
        return a

    def test_preuve_complete_adoptable(self):
        ok, lignes = self.juge(self.complet())
        self.assertTrue(ok, lignes)
        self.assertEqual(lignes[-1], "C22_PURGE_ADOPTABLE")

    def test_un_essai_rouge_refuse(self):
        ok, lignes = self.juge(self.complet(**{"ladybird-c22-purge-10-3": lots("10", "3", verts=5)}))
        self.assertFalse(ok)
        self.assertIn("delai10_23_sur_24", lignes[-1])

    def test_lot_absent_jamais_vert(self):
        a = self.complet()
        del a["ladybird-c22-purge-10-2"]
        ok, lignes = self.juge(a)
        self.assertFalse(ok)
        self.assertIn("delai10_18_sur_24", lignes[-1])

    def test_pression_exigee(self):
        ok, lignes = self.juge(self.complet(**{"ladybird-c22-purge-10-pression": lots("10", "pression", verts=4)}))
        self.assertFalse(ok)
        self.assertIn("pression10_4_sur_6", lignes[-1])

    def test_rc_non_nul_pas_vert(self):
        ok, lignes = self.juge(self.complet(**{"ladybird-c22-purge-10-1": lots("10", "1", rc=1)}))
        self.assertFalse(ok)

    def test_reference_absente_refuse(self):
        a = self.complet()
        del a["ladybird-c22-purge-0-4"]
        ok, lignes = self.juge(a)
        self.assertFalse(ok)
        self.assertIn("reference0_incomplete", lignes[-1])

    def test_restitution_insuffisante(self):
        a = self.complet(**{f"ladybird-c22-purge-10-{l}": lots("10", l, m2=260_000) for l in ("1", "2", "3", "4")})
        ok, lignes = self.juge(a)
        self.assertFalse(ok)
        self.assertIn("restitution_insuffisante", lignes[-1])

    def test_restitution_dans_la_tolerance(self):
        a = self.complet(**{f"ladybird-c22-purge-10-{l}": lots("10", l, m2=215_000) for l in ("1", "2", "3", "4")})
        ok, lignes = self.juge(a)
        self.assertTrue(ok, lignes)


if __name__ == "__main__":
    unittest.main()
