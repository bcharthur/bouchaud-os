#!/usr/bin/env python3
"""Les jugements du laboratoire physique (BOUCHAUD_LAB_PHYSIQUE_V1).

Ce qui est defendu : un candidat n'est jamais declare sain, ni qualifie, sur
la foi d'un silence, d'une donnee absente ou d'un autre binaire que le sien.
Et l'hote du labo ne publie ni ne journalise jamais un secret.

Lance par `tools/ci/run_host_tests.sh` (aucun materiel, aucun reseau).
"""
import importlib.util
import json
import os
import socket
import stat
import subprocess
import tempfile
import unittest
from unittest import mock
from pathlib import Path

ICI = Path(__file__).resolve().parent
RACINE = ICI.parents[1]


def charge(conf: Path, donnees: Path):
    os.environ["BOUCHAUD_LAB_CONF"] = str(conf)
    os.environ["BOUCHAUD_LAB_DONNEES"] = str(donnees)
    # Le shell du labo l'exporte : les epreuves liraient la vraie configuration.
    os.environ.pop("BOUCHAUD_LAB_JSON", None)
    spec = importlib.util.spec_from_file_location("bplab_sous_test", ICI / "bplab.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


TMP = tempfile.TemporaryDirectory()
bplab = charge(Path(TMP.name, "conf"), Path(TMP.name, "donnees"))
SHA = "0123456789abcdef0123456789abcdef01234567"


class JugeBascule(unittest.TestCase):
    avant = {"boot_id": 7, "build_commit": "aaaaaaaaaaaa", "health_confirmed": True}

    def test_le_silence_n_est_jamais_un_succes(self):
        self.assertEqual(bplab.juge_bascule(self.avant, {}, SHA), "INJOIGNABLE")

    def test_meme_demarrage_rien_n_est_installe(self):
        self.assertEqual(bplab.juge_bascule(self.avant, dict(self.avant), SHA), "NON_INSTALLE")

    def test_un_autre_binaire_est_un_rollback(self):
        apres = {"boot_id": 8, "build_commit": "aaaaaaaaaaaa", "health_confirmed": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "ROLLBACK")

    def test_un_commit_inconnu_ou_trop_court_n_est_pas_le_candidat(self):
        for c in ("", "inconnu", "0123", None):
            apres = {"boot_id": 8, "build_commit": c, "health_confirmed": True}
            self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "ROLLBACK", c)

    def test_le_candidat_sans_sante_n_est_pas_sain(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "health_confirmed": False}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "SANS_SANTE")

    def test_recovery(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "recovery": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "RECOVERY")

    def test_candidat_sain(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "health_confirmed": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "CANDIDAT_SAIN")


def vu(boot=8, t=1_000, commit=SHA[:12], sante=True, morts=0, tour2=5, sain=True):
    return {
        "update-status": {"boot_id": boot, "build_commit": commit, "health_confirmed": sante},
        "status": {"t_ns": t, "service_deaths": morts, "process_abnormal_exits": 0,
                   "rx_packets": 900, "rx_rendus_tour2": tour2, "audit": {"sain": sain}},
        "memory": {"ok": True, "cmd": 17, "heap_used": 1},
    }


class JugeReprise(unittest.TestCase):
    """BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : le seul succes est le retour du
    chargeur au slot qui tournait, sante confirmee."""
    AVANT = {"build_commit": "c53f754a511a", "slot": "A", "boot_id": 1, "health_confirmed": True, "recovery": False}

    def apres(self, **x):
        d = dict(self.AVANT, boot_id=2)
        d.update(x)
        return d

    def test_reprise_demontree(self):
        r = bplab.juge_reprise(self.AVANT, self.apres(), "ROLLBACK")
        self.assertEqual(r["verdict"], "REPRISE_DEMONTREE")

    def test_candidat_qui_tourne_est_un_echec(self):
        r = bplab.juge_reprise(self.AVANT, self.apres(build_commit="deadbeef1234", slot="B"), "CANDIDAT_SAIN")
        self.assertEqual(r["verdict"], "ECHEC")

    def test_autre_slot_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(slot="B"), "ROLLBACK")["verdict"], "ECHEC")

    def test_sante_non_confirmee_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(health_confirmed=False), "ROLLBACK")["verdict"], "ECHEC")

    def test_recovery_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(recovery=True), "ROLLBACK")["verdict"], "ECHEC")

    def test_meme_demarrage_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, dict(self.AVANT), "ROLLBACK")["verdict"], "ECHEC")


class Qualification(unittest.TestCase):
    def verdict(self, a, b, serie="BOUCHAUD_BOOT ok\n"):
        return bplab.verdict_qualification(bplab.controles_materiels(a, b, serie, SHA))

    def test_tout_observe_et_bon(self):
        self.assertEqual(self.verdict(vu(), vu(t=2_000)), "QUALIFIE_PHYSIQUE")

    def test_une_donnee_absente_n_est_jamais_un_pass(self):
        self.assertEqual(self.verdict(vu(), {}), "INCOMPLET")
        self.assertEqual(self.verdict(vu(), vu(t=2_000), serie=""), "INCOMPLET")
        self.assertEqual(self.verdict({}, {}), "INCOMPLET")

    def test_chaque_defaut_fait_echouer(self):
        cas = {
            "autre binaire": (vu(commit="bbbbbbbbbbbb"), vu(t=2_000)),
            "sante non confirmee": (vu(sante=False), vu(t=2_000)),
            "service mort": (vu(morts=1), vu(t=2_000)),
            "reseau bloque au premier tour": (vu(tour2=0), vu(t=2_000, tour2=0)),
            "reseau au premier tour au dernier releve": (vu(tour2=5), vu(t=2_000, tour2=0)),
            "auditeur malade": (vu(sain=False), vu(t=2_000)),
            "redemarrage pendant la fenetre": (vu(), vu(boot=9, t=2_000)),
            "horloge figee": (vu(), vu(t=1_000)),
        }
        for nom, (a, b) in cas.items():
            self.assertEqual(self.verdict(a, b), "ECHEC", nom)

    def test_reseau_calme_au_demarrage_puis_second_tour_prouve(self):
        # LAN domestique : < 64 trames a t0, second tour prouve a t1.
        self.assertEqual(self.verdict(vu(tour2=0), vu(t=2_000, tour2=277)), "QUALIFIE_PHYSIQUE")

    def test_une_panique_au_journal_fait_echouer(self):
        self.assertEqual(self.verdict(vu(), vu(t=2_000), serie="x\nKERNEL PANIC at foo\n"), "ECHEC")


class Secrets(unittest.TestCase):
    def test_init_ne_montre_aucun_secret_et_ferme_les_droits(self):
        with tempfile.TemporaryDirectory() as d:
            env = dict(os.environ, BOUCHAUD_LAB_CONF=f"{d}/conf", BOUCHAUD_LAB_DONNEES=f"{d}/donnees")
            r = subprocess.run(["python3", str(ICI / "bplab.py"), "init"], env=env, capture_output=True,
                               text=True, check=True)
            conf = Path(d, "conf")
            jeton = (conf / "jeton-brdp").read_text().strip()
            prive = (conf / "lab-ed25519.pem").read_text()
            self.assertEqual(len(jeton), 64)
            self.assertNotIn(jeton, r.stdout + r.stderr)
            self.assertNotIn(prive.splitlines()[1], r.stdout + r.stderr)
            self.assertEqual(stat.S_IMODE(conf.stat().st_mode), 0o700)
            for n in ("lab-ed25519.pem", "jeton-brdp", "media-guid"):
                self.assertEqual(stat.S_IMODE((conf / n).stat().st_mode), 0o600, n)
            # Ne jamais ecraser : un second init garde la meme cle.
            subprocess.run(["python3", str(ICI / "bplab.py"), "init"], env=env, capture_output=True, check=True)
            self.assertEqual((conf / "lab-ed25519.pem").read_text(), prive)
            self.assertEqual(json.loads((conf / "lab.json").read_text())["alimentation"], {"type": "manuel"})

    def test_un_secret_lisible_par_d_autres_est_refuse(self):
        with tempfile.TemporaryDirectory() as d:
            m = charge(Path(d), Path(d, "donnees"))
            Path(d, "jeton-brdp").write_text("x" * 64)
            os.chmod(Path(d, "jeton-brdp"), 0o644)
            with self.assertRaises(m.Refus):
                m.secret("jeton-brdp")


class CanalLab(unittest.TestCase):
    def test_la_signature_lab_n_existe_que_sur_le_canal_lab(self):
        fr = bplab.fabrique()
        with tempfile.TemporaryDirectory() as d:
            cle = Path(d, "k.pem")
            subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(cle)], check=True)
            img = Path(d, "slot.img")
            img.write_bytes(b"\x01" * 4096)
            base = ["--image", str(img), "--version", "lab-x", "--sequence", "5", "--commit", SHA]
            for canal, cle_args, attendu in (("lab", ["--cle-lab", str(cle)], 0),
                                             ("stable", ["--cle-lab", str(cle)], 2),
                                             ("testing", ["--cle-lab", str(cle)], 2),
                                             ("lab", ["--cle-dev", str(cle)], 2)):
                sortie = Path(d, f"r-{canal}-{cle_args[0]}")
                r = subprocess.run(["python3", str(RACINE / "tools/release/fabrique_release.py"), *base,
                                    "--canal", canal, "--sortie", str(sortie), *cle_args],
                                   capture_output=True, text=True)
                self.assertEqual(r.returncode != 0, attendu != 0, (canal, cle_args[0], r.stderr))
            rel = json.loads(Path(d, "r-lab---cle-lab", "release.json").read_text())
            self.assertEqual(rel["signature"], {"fichier": "manifest.sig", "algorithme": "ed25519",
                                                "cle": "lab", "developpement": True})
            self.assertTrue(fr.verifie(fr.publique_de(cle), Path(d, "r-lab---cle-lab", "manifest").read_bytes(),
                                       Path(d, "r-lab---cle-lab", "manifest.sig").read_bytes()))

    def test_la_cle_atelier_ne_signe_que_son_canal_et_doit_etre_engagee(self):
        fr = bplab.fabrique()
        with tempfile.TemporaryDirectory() as d:
            cle, autre = Path(d, "k.pem"), Path(d, "autre.pem")
            for k in (cle, autre):
                subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(k)], check=True)
            Path(d, "slot.img").write_bytes(b"\x01" * 4096)
            source = fr.CLE_ATELIER
            essais = ((None, "atelier", cle, "engagee"), (cle, "stable", cle, "canal_atelier"),
                      (cle, "atelier", autre, "ne_verifie_pas"), (cle, "atelier", cle, None))
            try:
                for i, (engagee, canal, signataire, refus) in enumerate(essais):
                    fr.CLE_ATELIER = Path(d, "cle.rs")
                    valeur = f'Some("{fr.publique_de(engagee)}")' if engagee else "None"
                    fr.CLE_ATELIER.write_text(f"pub const CLE_ATELIER: Option<&str> = {valeur};\n")
                    a = mock.Mock(image=str(Path(d, "slot.img")), version="atelier-x", sequence=5, canal=canal,
                                  commit=SHA, sortie=str(Path(d, f"r{i}")), sequence_precedente=None,
                                  materiel="x86_64-uefi", essais=3, joint=None, parties_mio=1, cle=None,
                                  cle_dev=None, cle_lab=None, cle_atelier=str(signataire))
                    if refus:
                        with self.assertRaisesRegex(fr.Refus, refus):
                            fr.fabrique(a)
                    else:
                        self.assertIn('"cle": "atelier"', (fr.fabrique(a) / "release.json").read_text())
            finally:
                fr.CLE_ATELIER = source

    def test_publication_atomique(self):
        with tempfile.TemporaryDirectory() as d:
            m = charge(Path(d, "conf"), Path(d))
            for seq in ("10", "11"):
                Path(d, "releases", seq).mkdir(parents=True)
                Path(d, "releases", seq, "manifest").write_text(seq)
                m.publie(Path(d, "releases", seq))
                self.assertEqual(Path(d, "canal", "lab", "manifest").read_text(), seq)
            self.assertFalse(Path(d, "canal", ".lab.tmp").exists())


# BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : decouverte, identite, diagnostic.
import hashlib as _hashlib, hmac as _hmac  # noqa: E402

JETON = "jeton-de-test"


def annonce(canon: str, jeton: str = JETON) -> dict:
    return {"bouchaud_annonce": 1, "canon": canon,
            "preuve": _hmac.new(jeton.encode(), canon.encode(), _hashlib.sha256).hexdigest()}


CANON = "annonce|a1b2c3d4e5f6|192.168.1.97|169.254.178.21|2222|735ad759cdc7|42|90000"


class Decouverte(unittest.TestCase):
    def test_une_annonce_prouvee_est_lue(self):
        a = bplab.verifie_annonce(annonce(CANON), JETON)
        self.assertEqual(a["id"], "a1b2c3d4e5f6")
        self.assertEqual(a["ip_bail"], "192.168.1.97")
        self.assertEqual((a["brdp"], a["boot"], a["t_ms"]), (2222, 42, 90000))

    def test_une_annonce_forgee_ou_modifiee_est_refusee(self):
        self.assertIsNone(bplab.verifie_annonce(annonce(CANON, "autre-jeton"), JETON))
        a = annonce(CANON)
        a["canon"] = CANON.replace("192.168.1.97", "192.168.1.66")  # redirection
        self.assertIsNone(bplab.verifie_annonce(a, JETON))
        self.assertIsNone(bplab.verifie_annonce({"bouchaud_annonce": 1, "canon": CANON}, JETON))
        self.assertIsNone(bplab.verifie_annonce(annonce("annonce|x|y"), JETON))

    def test_rejeu_et_changement_d_identite_refuses(self):
        a = bplab.verifie_annonce(annonce(CANON), JETON)
        self.assertTrue(bplab.accepte_piste(None, a))
        self.assertFalse(bplab.accepte_piste(a, a), "rejeu exact")
        plus_tard = {**a, "t_ms": 105000, "ip_bail": "192.168.1.98"}
        self.assertTrue(bplab.accepte_piste(a, plus_tard), "nouvelle adresse, meme machine")
        redemarre = {**a, "boot": 43, "t_ms": 5000}
        self.assertTrue(bplab.accepte_piste(a, redemarre), "redemarrage : horloge repartie de zero")
        self.assertFalse(bplab.accepte_piste(a, {**plus_tard, "id": "ffffffffffff"}))

    def test_ordre_des_adresses(self):
        c = {"cible": "auto", "cible_secours": "169.254.178.21"}
        piste = {"ip_bail": "192.168.1.97", "ip_lab": "169.254.178.21", "vu_epoch": 1000}
        self.assertEqual(bplab.adresses_candidates(c, piste, 1010),
                         [("192.168.1.97", "annonce"), ("169.254.178.21", "annonce")])
        self.assertEqual(bplab.adresses_candidates(c, piste, 1000 + 121),
                         [("169.254.178.21", "secours-lien-local")], "piste perimee")
        self.assertEqual(bplab.adresses_candidates(c, {**piste, "ip_bail": "0.0.0.0"}, 1010),
                         [("169.254.178.21", "annonce")], "cable direct : pas de bail")
        self.assertEqual(bplab.adresses_candidates({**c, "cible": "10.0.0.5"}, piste, 1010),
                         [("10.0.0.5", "lab.json")], "forcage explicite")

    def test_preuve_d_identite(self):
        nonce = "ab" * 32
        r = {"id": "a1b2c3d4e5f6", "build": "735ad759cdc7"}
        texte = f"prouve|{nonce}|a1b2c3d4e5f6|735ad759cdc7"
        r["preuve"] = _hmac.new(JETON.encode(), texte.encode(), _hashlib.sha256).hexdigest()
        self.assertTrue(bplab.preuve_identite_valide(r, nonce, JETON))
        self.assertFalse(bplab.preuve_identite_valide(r, "cd" * 32, JETON), "autre nonce : rejeu")
        self.assertFalse(bplab.preuve_identite_valide({**r, "id": "ffffffffffff"}, nonce, JETON))
        self.assertFalse(bplab.preuve_identite_valide(r, nonce, "autre-jeton"))
        self.assertFalse(bplab.preuve_identite_valide({"id": "x"}, nonce, JETON))


class Diagnostic(unittest.TestCase):
    def test_les_etats_sont_distingues(self):
        d = bplab.diagnostique
        piste = {"vu_epoch": 1000}
        self.assertEqual(d(piste, 1010, [], True), "JOIGNABLE")
        self.assertEqual(d(piste, 1010, [("a", "annonce", "delai")], True), "ANNONCE_RECENTE_BRDP_MUET")
        self.assertEqual(d(piste, 1010, [("a", "annonce", "auth_refusee")], True), "AUTH_REFUSEE")
        self.assertEqual(d(piste, 1010, [("a", "annonce", "identite_non_prouvee")], True), "IDENTITE_NON_PROUVEE")
        self.assertEqual(d(None, 1010, [("a", "secours-lien-local", "pas_de_route")], True), "PC_SANS_RESEAU")
        self.assertEqual(d(piste, 1100, [("a", "annonce", "hote_muet"), ("b", "annonce", "hote_muet")], True),
                         "ANNONCES_TUES", "cible muette a l'ARP : pas « PC sans reseau »")
        self.assertEqual(d(None, 1010, [("a", "s", "delai")], False), "COLLECTEUR_ARRETE")
        self.assertEqual(d(None, 1010, [("a", "s", "delai")], True), "JAMAIS_ANNONCE")
        self.assertEqual(d(piste, 1100, [("a", "s", "delai")], True), "ANNONCES_TUES")
        for etat in ("JOIGNABLE", "ANNONCE_RECENTE_BRDP_MUET", "ANNONCES_TUES"):
            self.assertIn(etat, bplab.ETATS_RESEAU)


    def test_brdp_occupe_n_est_pas_brdp_muet(self):
        """Le 18/12 : un enregistreur oublie tenait l'unique session, et le
        refus qui en decoule a ete pris pour un service absent."""
        d, piste, tenu = bplab.diagnostique, {"vu_epoch": 1000}, [{"pid": 7, "commande": "python3 x.py"}]
        refus = [("a", "lab.json", "port_ferme")]
        self.assertEqual(d(piste, 1010, refus, True, tenu), "BRDP_OCCUPE")
        self.assertEqual(d(piste, 1010, refus, True, []), "ANNONCE_RECENTE_BRDP_MUET", "personne ne la tient")
        self.assertEqual(d(piste, 1010, [("a", "lab.json", "delai")], True, tenu), "ANNONCE_RECENTE_BRDP_MUET",
                         "un silence n'est pas un refus")
        self.assertEqual(d(piste, 1010, [("a", "lab.json", "auth_refusee")], True, tenu), "AUTH_REFUSEE")
        self.assertIn("BRDP_OCCUPE", bplab.ETATS_RESEAU)

    def test_sessions_etablies(self):
        table = ("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n"
                 "   0: 3901A8C0:D8CA 5F01A8C0:08AE 01 00000000:00000000 00:00000000 00000000  1000        0 892943 1\n"
                 "   1: 3901A8C0:D406 5F01A8C0:08B0 01 00000000:00000000 00:00000000 00000000  1000        0 891958 1\n"
                 "   2: 3901A8C0:D8CC 5F01A8C0:08AE 06 00000000:00000000 00:00000000 00000000  1000        0 5 1\n")
        self.assertEqual(bplab.sessions_etablies(table, "192.168.1.95", 2222), {"892943"},
                         "ni le direct (2224), ni une connexion en TIME_WAIT")
        self.assertEqual(bplab.sessions_etablies(table, "192.168.1.96", 2222), set())

    @unittest.skipUnless(os.path.exists("/proc/net/tcp"), "Linux")
    def test_detenteur_trouve_sur_une_vraie_connexion(self):
        with socket.create_server(("127.0.0.1", 0)) as srv:
            port = srv.getsockname()[1]
            self.assertEqual(bplab.detenteurs_brdp(["127.0.0.1"], port), [])
            with socket.create_connection(("127.0.0.1", port)):
                self.assertEqual([x["pid"] for x in bplab.detenteurs_brdp(["127.0.0.1"], port)], [os.getpid()])


class Autonomie(unittest.TestCase):
    def r(self, pc, boot=1, t=0, sante=True):
        return {"pc_epoch": pc, "pc": str(pc), "boot_id": boot, "t_ns": int(t * 1e9), "sante": sante, "build": "x"}

    def test_absence_tenue(self):
        a = bplab.juge_autonomie([self.r(0, t=100), self.r(300, t=400), self.r(8000, t=8100)])
        self.assertEqual([x["verdict"] for x in a], ["AUTONOME"])
        self.assertEqual(a[0]["absence_s"], 7700)

    def test_defauts(self):
        j = bplab.juge_autonomie
        self.assertEqual(j([self.r(0), self.r(7000, boot=2, t=50)])[0]["verdict"], "REDEMARRE_PENDANT_L_ABSENCE")
        self.assertEqual(j([self.r(0), self.r(7000, t=7000, sante=False)])[0]["verdict"], "SANTE_PERDUE")
        self.assertEqual(j([self.r(0), self.r(7000, t=100)])[0]["verdict"], "HORLOGE_INCOHERENTE")
        self.assertEqual(j([self.r(0), {"pc_epoch": 7000, "pc": "x", "injoignable": True}]), [])


class CanalJamaisLaisseAuCandidat(unittest.TestCase):
    """Un candidat non qualifie ne reste jamais servi a l'agent OTA."""

    def setUp(self):
        self.d = bplab.DONNEES
        import shutil
        shutil.rmtree(self.d / "runs", ignore_errors=True)  # un run par seconde et par commit
        for n in ("1000", "2000"):
            (self.d / "releases" / n).mkdir(parents=True, exist_ok=True)
            (self.d / "releases" / n / "manifest").write_text(f"sequence={n}\n")
        bplab.ecrit_json(self.d / "etat.json", {"dernier_sain": {"commit": "c" * 40, "sequence": 1000}})
        bplab.publie(self.d / "releases" / "2000")
        self.appels = []
        self.orig = {n: getattr(bplab, n) for n in ("interroge", "fait_candidat_commit", "demande_ota", "time")}
        bplab.fait_candidat_commit = lambda c: self.appels.append("candidat") or {"commit": c, "sequence": 2000}
        bplab.demande_ota = lambda: self.appels.append("ota")

        class T:
            @staticmethod
            def sleep(_):
                pass
        bplab.time = T

    def tearDown(self):
        for n, v in self.orig.items():
            setattr(bplab, n, v)

    def servi(self):
        return (self.d / "canal" / "lab").resolve().name

    def test_cible_muette_rien_n_est_publie(self):
        bplab.interroge = lambda *c: {}
        r = bplab.deploie(SHA)
        self.assertEqual(r["bascule"], "INJOIGNABLE_AVANT")
        self.assertNotIn("candidat", self.appels)
        self.assertNotIn("ota", self.appels)
        self.assertEqual(self.servi(), "1000")

    def test_candidat_deja_publie_retire_si_cible_muette(self):
        bplab.interroge = lambda *c: {}
        bplab.deploie(SHA, deja_publie=True)
        self.assertEqual(self.servi(), "1000")

    def test_candidat_non_installe_retire(self):
        bplab.interroge = lambda *c: {"update-status": {"boot_id": 7, "build_commit": "aaaaaaaaaaaa"}}
        orig = bplab.attend_bascule
        bplab.attend_bascule = lambda avant, commit: ("NON_INSTALLE", dict(avant), 0)
        orig_cap = bplab.capture
        bplab.capture = lambda *a, **k: {}
        try:
            r = bplab.deploie(SHA, retablir_si_echec=False)
        finally:
            bplab.attend_bascule, bplab.capture = orig, orig_cap
        self.assertEqual(r["canal"], "DERNIER_SAIN")
        self.assertEqual(self.servi(), "1000")



class ComposantsDuDernierSain(unittest.TestCase):
    """BOUCHAUD_LAB_COMPOSANTS_V1 : un candidat ne perd pas en silence ce que
    le dernier sain avait (2d881ebd construit sans Ladybird apres 0d1be736)."""

    def test_navigateur_perdu_detecte(self):
        sain = {"ladybird": "present", "doom": "present", "ota": "lab"}
        self.assertEqual(bplab.composants_perdus({"ladybird": "absent", "doom": "present"}, sain), ["ladybird"])
        self.assertEqual(bplab.composants_perdus({}, sain), ["doom", "ladybird"])

    def test_rien_de_perdu(self):
        sain = {"ladybird": "present", "ota": "lab"}
        self.assertEqual(bplab.composants_perdus({"ladybird": "present", "ota": "lab"}, sain), [])
        self.assertEqual(bplab.composants_perdus({"ladybird": "absent"}, {}), [])

    def test_lecture_composants(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(bplab.composants(Path(d)), {})
            (Path(d) / "composants.txt").write_text("ladybird=present\nservices=a,b\n")
            self.assertEqual(bplab.composants(Path(d)), {"ladybird": "present", "services": "a,b"})



class VolumesRustRover(unittest.TestCase):
    """Un candidat lab-nvme sans les index des volumes n'est pas construit."""

    def env(self, d, **plus):
        e = {}
        for v in ("BO_RR_INDEX", "BO_RR_RUST_INDEX", "BO_OUTILS_INDEX", "BO_RR_LOGO"):
            f = Path(d) / v
            f.write_text("x")
            e[v] = str(f)
        e.update(plus)
        return e

    def test_complet_accepte(self):
        with tempfile.TemporaryDirectory() as d:
            bplab.volumes_rustrover_requis("lab-nvme", self.env(d))

    def test_index_absent_refuse(self):
        with tempfile.TemporaryDirectory() as d:
            e = self.env(d)
            del e["BO_RR_INDEX"]
            with self.assertRaisesRegex(bplab.Refus, "BO_RR_INDEX_absent"):
                bplab.volumes_rustrover_requis("lab-nvme", e)
            e = self.env(d, BO_RR_RUST_INDEX=str(Path(d) / "inexistant"))
            with self.assertRaisesRegex(bplab.Refus, "BO_RR_RUST_INDEX_absent"):
                bplab.volumes_rustrover_requis("lab-nvme", e)

    def test_profil_usb_et_derogation_explicite(self):
        bplab.volumes_rustrover_requis("lab", {})
        bplab.volumes_rustrover_requis("lab-nvme", {"BO_LAB_SANS_RUSTROVER": "1"})


class HorlogeMurale(unittest.TestCase):
    """BOUCHAUD_HORLOGE_MURALE_OBSERVABLE_V1."""

    def controles(self, mural):
        u = {"build_commit": SHA[:12], "health_confirmed": True, "boot_id": 1}
        if mural is not None:
            u["mural_s"] = mural
        vu = {"update-status": u, "status": {"t_ns": 1}}
        return {x["controle"]: x["verdict"] for x in bplab.controles_materiels(vu, vu, "", SHA)}

    def test_absente_pas_de_controle(self):
        self.assertNotIn("horloge_murale", self.controles(None))

    def test_juste_et_fausse(self):
        import time
        self.assertEqual(self.controles(int(time.time()) + 10)["horloge_murale"], "PASS")
        self.assertEqual(self.controles(1_700_000_000)["horloge_murale"], "FAIL")



def fausse_construction(racine: Path, nom: str, *, sans=(), composants_txt=None, ramdisk_hors_image=False) -> Path:
    """Une construction de laboratoire minimale mais REELLE : ramdisk tar.gz dans
    slot-a et copie octet pour octet dans system-slot.img."""
    import gzip, io, tarfile
    c = racine / nom
    (c / "slot-a").mkdir(parents=True)
    comp = composants_txt or "services=serviced,healthd,updated,logd,ota\ncomposited=present\nladybird=present\n"
    (c / "composants.txt").write_text(comp)
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as t:
        def fichier(nom_, contenu=b"x", mode=0o755):
            if nom_ in sans:
                return
            i = tarfile.TarInfo(nom_); i.size = len(contenu); i.mode = mode
            t.addfile(i, io.BytesIO(contenu))
        for e in ("bin/serviced", "bin/healthd", "bin/updated", "bin/logd", "bin/bo-ota", "bin/composited",
                  "bo-navigateur", "usr/libexec/ladybird/webcontent-bootstrap",
                  "usr/libexec/ladybird/cranelift-compiler"):
            fichier(e)
        for l in ("BouchaudBrowserHost", "BouchaudServices", "Compositor", "ImageDecoder",
                  "RequestServer", "WebContent", "WebWorker"):
            n = "usr/libexec/ladybird/" + l
            if n not in sans:
                i = tarfile.TarInfo(n); i.type = tarfile.LNKTYPE; i.linkname = "bo-navigateur"; i.mode = 0o755
                t.addfile(i)
        fichier("etc/bouchaud/composants", comp.encode(), 0o644)
        for d in ("etc/bouchaud/version", "etc/bouchaud/ladybird-provenance",
                  "etc/ssl/certs/ca-certificates.crt", "usr/share/ladybird/fontconfig/fonts.conf",
                  "usr/share/ladybird/fonts/SerenitySans-Regular.ttf"):
            fichier(d, b"d", 0o644)
    ramdisk = gzip.compress(buf.getvalue())
    (c / "slot-a" / "ramdisk").write_bytes(ramdisk)
    (c / "system-slot.img").write_bytes(b"\0" * 4096 + (b"autre" if ramdisk_hors_image else ramdisk) + b"\0" * 4096)
    return c


class ContratProduit(unittest.TestCase):
    """BOUCHAUD_LAB_CONTRAT_PRODUIT_V1 : tout manque est un refus."""

    REF = {"ladybird": "present", "composited": "present", "doom": "present"}

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.r = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def refuse(self, construction, ref=None, motif=""):
        with self.assertRaises(bplab.Refus) as e:
            bplab.verifie_contrat_produit(construction, self.REF if ref is None else ref)
        self.assertIn(motif, str(e.exception))

    def test_construction_complete_acceptee(self):
        ref = {"ladybird": "present", "composited": "present"}
        bplab.verifie_contrat_produit(fausse_construction(self.r, "ok"), ref)

    def test_navigateur_absent_refuse_meme_si_le_dernier_sain_ne_l_a_pas(self):
        c = fausse_construction(self.r, "sans", composants_txt="services=serviced,healthd,updated,logd,ota\ncomposited=present\nladybird=absent\n")
        self.refuse(c, ref={"ladybird": "absent"}, motif="ladybird!=present")

    def test_composant_de_la_reference_perdu(self):
        self.refuse(fausse_construction(self.r, "doom"), motif="perdu:doom")

    def test_executable_absent_malgre_la_declaration(self):
        c = fausse_construction(self.r, "exe", sans=("usr/libexec/ladybird/cranelift-compiler",))
        self.refuse(c, ref={}, motif="executable:usr/libexec/ladybird/cranelift-compiler")

    def test_lien_vers_binaire_absent(self):
        c = fausse_construction(self.r, "lien", sans=("bo-navigateur",))
        self.refuse(c, ref={}, motif="executable:usr/libexec/ladybird/WebContent")

    def test_dependance_absente(self):
        c = fausse_construction(self.r, "certs", sans=("etc/ssl/certs/ca-certificates.crt",))
        self.refuse(c, ref={}, motif="fichier:etc/ssl/certs/ca-certificates.crt")

    def test_ramdisk_hors_de_l_image_publiee(self):
        self.refuse(fausse_construction(self.r, "hors", ramdisk_hors_image=True), ref={}, motif="ramdisk_absent")

    def test_service_obligatoire_absent(self):
        c = fausse_construction(self.r, "svc", composants_txt="services=serviced,healthd,updated,logd\ncomposited=present\nladybird=present\n")
        self.refuse(c, ref={}, motif="service:ota")


class ReferenceProduit(unittest.TestCase):
    def setUp(self):
        self.avant = bplab.lit_json(bplab.DONNEES / "etat.json", {})

    def tearDown(self):
        bplab.ecrit_json(bplab.DONNEES / "etat.json", self.avant)

    def test_reference_absente_refuse(self):
        bplab.ecrit_json(bplab.DONNEES / "etat.json", {"dernier_sain": {"commit": "a" * 40, "sequence": 5}})
        with self.assertRaises(bplab.Refus):
            bplab.composants_du_dernier_sain_complet()

    def test_reference_illisible_refuse(self):
        bplab.ecrit_json(bplab.DONNEES / "etat.json", {"dernier_sain_complet": {"commit": "b" * 40, "sequence": 6}})
        with self.assertRaises(bplab.Refus):
            bplab.composants_du_dernier_sain_complet()

    def test_reference_lue(self):
        c = bplab.DONNEES / "constructions" / ("s7-" + "c" * 12)
        c.mkdir(parents=True, exist_ok=True)
        (c / "composants.txt").write_text("ladybird=present\n")
        bplab.ecrit_json(bplab.DONNEES / "etat.json", {"dernier_sain_complet": {"commit": "c" * 40, "sequence": 7}})
        self.assertEqual(bplab.composants_du_dernier_sain_complet(), {"ladybird": "present"})

    def test_minimal_interdit_pour_un_deploiement_physique(self):
        os.environ["BO_LAB_MINIMAL"] = "1"
        try:
            with self.assertRaises(bplab.Refus) as e:
                bplab.construit(SHA, 1, "x", produit=True)
            self.assertIn("BO_LAB_MINIMAL", str(e.exception))
        finally:
            del os.environ["BO_LAB_MINIMAL"]


class DejaPublie(unittest.TestCase):
    """`deployer --deja-publie` repasse le contrat produit."""

    def setUp(self):
        self.avant = bplab.lit_json(bplab.DONNEES / "etat.json", {})
        (bplab.DONNEES / "canal" / "lab").mkdir(parents=True, exist_ok=True)
        self.manifeste = bplab.DONNEES / "canal" / "lab" / "manifest"
        ref = bplab.DONNEES / "constructions" / ("s7-" + "c" * 12)
        ref.mkdir(parents=True, exist_ok=True)
        (ref / "composants.txt").write_text("ladybird=present\ncomposited=present\n")
        bplab.ecrit_json(bplab.DONNEES / "etat.json", {"dernier_sain_complet": {"commit": "c" * 40, "sequence": 7}})

    def tearDown(self):
        bplab.ecrit_json(bplab.DONNEES / "etat.json", self.avant)
        self.manifeste.unlink(missing_ok=True)

    def test_candidat_sans_navigateur_refuse(self):
        import shutil
        d = bplab.DONNEES / "constructions"
        shutil.rmtree(d / ("s9-" + "d" * 12), ignore_errors=True)
        fausse_construction(d, "s9-" + "d" * 12, composants_txt="services=serviced,healthd,updated,logd,ota\ncomposited=present\nladybird=absent\n")
        self.manifeste.write_text("sequence=9\n")
        with self.assertRaises(bplab.Refus) as e:
            bplab.verifie_candidat_deja_publie({"commit": "d" * 40, "sequence": 9})
        self.assertIn("ladybird!=present", str(e.exception))

    def test_canal_sert_autre_chose(self):
        self.manifeste.write_text("sequence=8\n")
        with self.assertRaises(bplab.Refus) as e:
            bplab.verifie_candidat_deja_publie({"commit": "d" * 40, "sequence": 9})
        self.assertIn("canal_sert_une_autre_sequence", str(e.exception))

    def test_candidat_complet_accepte(self):
        import shutil
        d = bplab.DONNEES / "constructions"
        shutil.rmtree(d / ("s10-" + "e" * 12), ignore_errors=True)
        fausse_construction(d, "s10-" + "e" * 12)
        self.manifeste.write_text("sequence=10\n")
        bplab.verifie_candidat_deja_publie({"commit": "e" * 40, "sequence": 10})


class ArtefactLadybird(unittest.TestCase):
    def setUp(self):
        import hashlib
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name, "art"); self.d.mkdir()
        self.arbre = Path(self.tmp.name, "arbre"); (self.arbre / "third_party").mkdir(parents=True)
        (self.arbre / "third_party/UPSTREAM.md").write_text("## Ladybird\n    sha     " + "f" * 40 + "\n")
        fichiers = []
        for n in bplab.ARTEFACT_OBLIGATOIRE:
            (self.d / n).write_bytes(n.encode())
            fichiers.append({"path": n, "bytes": len(n), "sha256": hashlib.sha256(n.encode()).hexdigest()})
        self.m = {"kind": "bouchaud-ladybird-native-browser", "files": fichiers, "ladybird_upstream": {"sha": "f" * 40}}
        self.ecrit()

    def ecrit(self):
        (self.d / "BOUCHAUD_ARTIFACT_MANIFEST.json").write_text(json.dumps(self.m))

    def tearDown(self):
        self.tmp.cleanup()

    def refuse(self, motif):
        with self.assertRaises(bplab.Refus) as e:
            bplab.verifie_artefact_ladybird(self.d, self.arbre)
        self.assertIn(motif, str(e.exception))

    def test_valide(self):
        bplab.verifie_artefact_ladybird(self.d, self.arbre)

    def test_manifeste_absent(self):
        (self.d / "BOUCHAUD_ARTIFACT_MANIFEST.json").unlink()
        self.refuse("manifeste_absent")

    def test_empreinte_fausse(self):
        (self.d / "WebContent").write_bytes(b"WebConteNt")
        self.refuse("empreinte WebContent")

    def test_cranelift_absent(self):
        self.m["files"] = [f for f in self.m["files"] if f["path"] != "cranelift-compiler"]
        self.ecrit()
        self.refuse("cranelift-compiler")

    def test_amont_different(self):
        self.m["ladybird_upstream"] = {"sha": "e" * 40}
        self.ecrit()
        self.refuse("amont=")


class Radio(unittest.TestCase):
    def test_aucune_fonction_n_en_masque_une_autre(self):
        # Un second `client_brdp` avait casse `interroge`, donc tout deploiement.
        import ast
        arbre = ast.parse((ICI / "bplab.py").read_text())
        noms = [n.name for n in arbre.body if isinstance(n, (ast.FunctionDef, ast.ClassDef))]
        self.assertEqual(sorted({n for n in noms if noms.count(n) > 1}), [])

    def test_une_action_rend_le_releve_qui_la_conclut(self):
        import contextlib
        from unittest import mock

        class Faux:
            def commande(self, nom, valeur=None):
                if nom == "radio-action":
                    return {"accepted": True, "terminees": 3}
                return {"terminees": 4, "action": 3, "reussie": True, "rapport": "2 reseau(x)"}

        @contextlib.contextmanager
        def session(delai=None):
            yield Faux()

        with mock.patch.object(bplab, "client_brdp", session), mock.patch.object(bplab.time, "sleep"):
            r = bplab.action_radio("wifi-scan")
        self.assertEqual((r["verdict"], r["rapport"]), ("PASS", "2 reseau(x)"))


class ImagePilotable(unittest.TestCase):
    def test_un_noyau_sans_jeton_est_refuse(self):
        with tempfile.TemporaryDirectory() as d:
            noyau = Path(d, "kernel-slot.elf")
            noyau.write_bytes(b"\x7fELF...sans jeton")
            with self.assertRaises(bplab.Refus) as e:
                bplab.verifie_brdp_embarque(Path(d), "jeton-secret-de-test")
            self.assertNotIn("jeton-secret-de-test", str(e.exception))
            noyau.write_bytes(b"\x7fELF...jeton-secret-de-test...")
            bplab.verifie_brdp_embarque(Path(d), "jeton-secret-de-test")


class ProfilLabNvme(unittest.TestCase):
    """BOUCHAUD_LAB_NVME_V1 : un canal par profil."""

    def test_la_cle_usb_garde_son_canal(self):
        self.assertEqual(bplab.sources_ota({"source_ota": ["http://h:1/lab"]}), ["http://h:1/lab"])

    def test_le_disque_installe_a_le_sien(self):
        c = {"profil": "lab-nvme", "source_ota": ["http://h:1/lab", "http://g:1/lab/"]}
        self.assertEqual(bplab.sources_ota(c), ["http://h:1/lab-nvme", "http://g:1/lab-nvme"])

    def test_la_source_poussee_suit_le_profil(self):
        self.assertEqual(bplab.url_miroir("h", 1), "http://h:1/lab")
        self.assertEqual(bplab.url_miroir("h", 1, "lab-nvme"), "http://h:1/lab-nvme")

    def test_source_inattendue_refusee(self):
        with self.assertRaises(bplab.Refus):
            bplab.sources_ota({"profil": "lab-nvme", "source_ota": "http://h:1/autre"})

    def test_profil_inconnu_refuse(self):
        with self.assertRaises(bplab.Refus):
            bplab.profil({"profil": "production"})


if __name__ == "__main__":
    unittest.main()
