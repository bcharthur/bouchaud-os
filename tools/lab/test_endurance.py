#!/usr/bin/env python3
"""Le jugement d'une endurance (tools/lab/endurance.py), sans machine."""
import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import endurance as e  # noqa: E402

H = 3600


def releve(t):
    return {"t": t, "update": {"boot_id": 7, "health_confirmed": True},
            "status": {"t_ns": t * 10**9, "service_deaths": 0, "service_restarts": 0, "process_abnormal_exits": 2,
                       "audit": {"sain": True}}}


def journal(t, memoire=900 << 20):
    return {"t": t, "cadence": 100, "memoire": memoire, "fond": t * 60 + 1, "programmes": {"/A/Cube/programme": 40},
            "panique": False, "pannes_gpu": 0}


class Endurance(unittest.TestCase):
    def setUp(self):
        self.r = [releve(t) for t in range(0, 24 * H + 60, 60)]
        self.j = [journal(t) for t in range(0, 24 * H + 60, 300)]
        self.g = [{"t": t, "travaux": t + 5, "fautes": 0, "generation": 3} for t in range(0, 24 * H + 60, H)]

    def juge(self):
        return e.juge(self.r, self.j, self.g, ["Cube/programme"], 24 * H)

    def test_tout_va_bien(self):
        self.assertEqual((self.juge()["verdict"], self.juge()["echecs"]), ("PASS", []))

    def test_trop_court_n_est_pas_un_succes(self):
        self.r, self.j, self.g = self.r[:600], self.j[:120], self.g[:11]
        self.assertEqual(self.juge()["verdict"], "INCOMPLET")

    def test_chaque_defaut_est_nomme(self):
        def sur(liste, i, chemin, valeur):
            def f():
                x = getattr(self, liste)[i]
                for c in chemin[:-1]:
                    x = x[c]
                x[chemin[-1]] = valeur
            return f
        cas = {
            "meme_demarrage": sur("r", 700, ["update", "boot_id"], 8),
            "sante_confirmee": sur("r", 700, ["update", "health_confirmed"], False),
            "aucun_service_mort": sur("r", -1, ["status", "service_deaths"], 1),
            "aucune_sortie_anormale": sur("r", -1, ["status", "process_abnormal_exits"], 3),
            "auditeur_sain": sur("r", 5, ["status", "audit"], {}),
            "horloge_noyau": sur("r", -1, ["status", "t_ns"], 20 * H * 10**9),
            "jamais_perdu_de_vue": lambda: self.r.__delitem__(slice(300, 320)),
            "sans_panique": sur("j", 9, ["panique"], True),
            "sans_panne_gpu": sur("j", 9, ["pannes_gpu"], 1),
            "rendu_au_travail": sur("g", 9, ["travaux"], 5),
            "bureau_fluide": sur("j", 9, ["cadence"], None),
            "fond_anime": sur("j", 9, ["fond"], 1),
            "vivant:Cube/programme": sur("j", 9, ["programmes"], {"/A/Cube/programme": 41}),
        }
        r, j, g = self.r, self.j, self.g
        for nom, abime in cas.items():
            with self.subTest(nom):
                self.r, self.j, self.g = copy.deepcopy(r), copy.deepcopy(j), copy.deepcopy(g)
                abime()
                self.assertEqual((self.juge()["verdict"], self.juge()["echecs"]), ("FAIL", [nom]))

    def test_une_panne_entre_deux_journaux_se_voit(self):
        for compteur in ("fautes", "generation"):
            with self.subTest(compteur):
                self.setUp()
                self.g[-1][compteur] += 1
                self.assertEqual(self.juge()["echecs"], ["sans_panne_gpu"])

    def test_compteurs_du_rendu_absents(self):
        self.g = []
        self.assertEqual(self.juge()["echecs"], ["sans_panne_gpu", "rendu_au_travail"])

    def test_une_fuite_lente_se_voit(self):
        self.j = [journal(t, (900 << 20) + t * 6000) for t in range(0, 24 * H + 60, 300)]
        self.assertEqual(self.juge()["echecs"], ["memoire_stable"])

    def test_lecture_du_journal(self):
        s = ("\x1b[90m[13:00:01][=][FPS: 99] \x1b[0mSYSTEM_METRICS version=1 ram_used_bytes=1048576 ram_free_bytes=4\n"
             "[13:00:02][=][FPS:101] [PROC-SAMPLE] v=1 t_ns=5 pid=40 name=/A/Cube/programme cpu_pct=1\n"
             "[13:00:03][=][FPS:101] FRAME_FOND images=72000 moyenne_us=1\n")
        self.assertEqual(e.lit_journal(s), {"cadence": 101, "memoire": 1048576, "fond": 72000, "pannes_gpu": 0,
                                            "programmes": {"/A/Cube/programme": 40}, "panique": False})
        self.assertTrue(e.lit_journal(s + "KERNEL PANIC\n")["panique"])
        self.assertEqual(e.lit_journal(s + "BOUCHAUD_AMD_RENDU bloque travail=8 faute=None\n")["pannes_gpu"], 1)


if __name__ == "__main__":
    unittest.main()
