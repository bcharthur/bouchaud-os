"""BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 : le vrai `soak.py`, le vrai
`budgets_endurance.py` (inchange), puis la separation stabilite / precision."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ICI = Path(__file__).resolve().parent
sys.path.insert(0, str(ICI))
import budgets_endurance  # noqa: E402
import precision_reveils  # noqa: E402
from test_traces_endurance import CycleNonQualifiant, faux_check_budgets, faux_qemu, trace_sonde  # noqa: E402


class PrecisionSeparee(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.image = self.tmp / "boot.bin"
        self.image.write_bytes(b"\0" * 512)
        self.disque = self.tmp / "scenario.img"
        self.disque.write_bytes(b"\0" * 512)
        self.marqueurs = self.tmp / "marqueurs.txt"
        self.marqueurs.write_text("\n".join(CycleNonQualifiant.MARQUEURS) + "\n")

    def tearDown(self):
        self._tmp.cleanup()

    def tranche(self, contenu: str, budgets_rc: int = 0, cpus: int = 8) -> dict:
        faux = faux_qemu(self.tmp, contenu, 0)
        sortie = self.tmp / "tranche"
        env = dict(os.environ, PATH=f"{faux.parent}{os.pathsep}{os.environ['PATH']}")
        subprocess.run([
            sys.executable, str(ICI / "soak.py"), str(self.image),
            "--cpus", str(cpus), "--duration-seconds", "5", "--cycle-seconds", "2",
            "--out-dir", str(sortie), "--require-fichier", str(self.marqueurs),
            "--disque", str(self.disque), "--marqueur-sonde", "ENDURANCE_ORDONNANCEUR_OK",
        ], env=env, cwd=self.tmp, capture_output=True, text=True)
        sortie_budgets = "execution : 9/9 grandeur(s) mesuree(s)" if budgets_rc == 0 \
            else "  ready_latency_max_ms : REQUIS mais absent de x"
        budgets = faux_check_budgets(self.tmp, budgets_rc, sortie_budgets)
        rapport = budgets_endurance.juge(sortie, budgets)
        (sortie / "verdict-endurance.json").write_text(json.dumps(rapport))
        self.sortie = sortie
        return rapport

    def cli(self, cpus: int = 8) -> int:
        return subprocess.run([sys.executable, str(ICI / "precision_reveils.py"), str(self.sortie),
                               "--cpus", str(cpus)], capture_output=True, text=True).returncode

    def test_sonde_non_qualifiante_seule_stabilite_ok_precision_non_jouee(self):
        rapport = self.tranche(trace_sonde("NON_QUALIFIANT", 2))
        self.assertEqual(rapport["verdict"], "NON_QUALIFIANT", "le juge des budgets est inchange")
        r = precision_reveils.separe(rapport, 8)
        self.assertEqual(r["stabilite"], "OK")
        self.assertEqual(r["precision_reveils"], "NON_JOUEE")
        self.assertTrue(r["precision_non_jugee"])
        self.assertEqual(self.cli(), 0)
        publie = json.loads((self.sortie / "precision-reveils.json").read_text())
        self.assertEqual(publie["precision_reveils"], "NON_JOUEE")

    def test_la_precision_n_est_jamais_ok(self):
        rapport = self.tranche(trace_sonde("QUALIFIE_OK", 0, emis=True))
        self.assertEqual(rapport["verdict"], "OK")
        r = precision_reveils.separe(rapport, 8)
        self.assertEqual(r["precision_reveils"], "NON_JOUEE")

    def test_un_budget_depasse_reste_un_echec(self):
        rapport = self.tranche(trace_sonde("NON_QUALIFIANT", 2), budgets_rc=1)
        self.assertEqual(precision_reveils.separe(rapport, 8)["stabilite"], "ECHEC")
        self.assertEqual(self.cli(), 1)

    def test_une_autre_famille_en_echec_reste_un_echec(self):
        rapport = self.tranche(trace_sonde("NON_QUALIFIANT", 2, autres_ok=False))
        self.assertEqual(precision_reveils.separe(rapport, 8)["stabilite"], "ECHEC")

    def test_un_echec_mesure_de_la_sonde_reste_un_echec(self):
        rapport = self.tranche(trace_sonde("QUALIFIE_ECHEC", 1))
        self.assertEqual(precision_reveils.separe(rapport, 8)["stabilite"], "ECHEC")
        self.assertEqual(self.cli(), 1)

    def test_reserve_a_la_tranche_annoncee(self):
        self.tranche(trace_sonde("NON_QUALIFIANT", 2), cpus=4)
        self.assertEqual(self.cli(cpus=8), 1)

    def test_rapport_absent_ou_forge(self):
        self.sortie = self.tmp / "vide"
        self.sortie.mkdir()
        self.assertEqual(self.cli(), 1)
        forge = {"verdict": "NON_QUALIFIANT", "fautes": [], "non_qualifies": [], "campagne": {"cpus": 8}}
        self.assertEqual(precision_reveils.separe(forge, 8)["stabilite"], "ECHEC")
        autre = {**forge, "non_qualifies": ["budgets : quelque chose"]}
        self.assertEqual(precision_reveils.separe(autre, 8)["stabilite"], "ECHEC")


if __name__ == "__main__":
    unittest.main()
