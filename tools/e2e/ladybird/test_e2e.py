#!/usr/bin/env python3
"""Tests de l'orchestrateur E2E (BOUCHAUD_E2E_LADYBIRD_V1), sans QEMU.

    python3 -m unittest discover -s tools/e2e/ladybird -p 'test_e2e.py' -v

Ils protegent ce qui ferait mentir le banc : une definition incoherente (une
metrique qui cite une etape inexistante serait toujours `null`), une touche
logique mal traduite en AZERTY (Ctrl+W tape sur la touche Z), un controle de
pixels qui laisserait passer un ecran vide, un disque prepare qui garderait
l'autostart (le banc ne testerait plus l'ouverture par le menu), ou WHPX lance
avec `-cpu max`.
"""
import json
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
import urllib.request
from pathlib import Path
from types import SimpleNamespace

ICI = Path(__file__).resolve().parent
sys.path.insert(0, str(ICI))
import e2e  # noqa: E402
import fixture  # noqa: E402

ACTIONS = {"attend", "absent", "menu", "touches", "tape", "pause_s", "capture", "fixture_vu", "clic_client", "fixture_jamais",
           "survole_client", "molette", "attend_couleur", "attend_tous"}


class Definition(unittest.TestCase):
    def setUp(self):
        self.d = json.loads((ICI / "scenarios.json").read_text(encoding="utf-8"))

    def test_identifiants_uniques_et_prerequis_existants(self):
        ids = [s["id"] for s in self.d["scenarios"]]
        self.assertEqual(len(ids), len(set(ids)))
        for s in self.d["scenarios"]:
            for r in s.get("requiert", []):
                self.assertIn(r, ids, f"{s['id']} requiert {r}")

    def test_toutes_les_etapes_sont_connues(self):
        for s in self.d["scenarios"]:
            for e in s.get("etapes", []):
                self.assertTrue(ACTIONS & e.keys(), f"{s['id']} : etape sans action connue {e}")
                if "couleur" in e:
                    self.assertIn(e["couleur"], fixture.COULEURS)

    def test_toute_saisie_est_tapable(self):
        # Une saisie qu'aucune touche AZERTY ne produit leve ValueError en
        # plein parcours (revue #342 : `?` dans l'URL de la page lourde).
        for s in self.d["scenarios"]:
            for e in s.get("etapes", []):
                if "tape" in e:
                    texte = e["tape"].replace("${FIXTURE_TLS}", "https://10.0.2.2:18301")
                    texte = texte.replace("${FIXTURE}", "http://10.0.2.2:18300")
                    e2e.touches_de(texte)

    def test_attend_couleur_vise_une_couleur_du_site(self):
        for s in self.d["scenarios"]:
            for e in s.get("etapes", []):
                if "attend_couleur" in e:
                    self.assertIn(e["attend_couleur"], fixture.COULEURS)

    def test_metriques_citent_des_etapes_nommees(self):
        for s in self.d["scenarios"]:
            jalons = (j for e in s.get("etapes", []) for j in e.get("attend_tous", [e]))
            noms = {e["nom"] for e in jalons if "nom" in e} | {"lancement_qemu"}
            for m in s.get("metriques", []):
                if "de" in m:
                    self.assertIn(m["de"], noms, f"{s['id']} {m['nom']}")
                    self.assertIn(m["a"], noms, f"{s['id']} {m['nom']}")

    def test_les_dix_parcours_sont_declares_et_les_absents_disent_pourquoi(self):
        ids = {s["id"] for s in self.d["scenarios"]}
        for n in range(1, 11):
            self.assertIn(f"E2E-{n:02d}", ids)
        for s in self.d["scenarios"]:
            if "etapes" not in s:
                self.assertTrue(s.get("non_implemente"), s["id"])


class Clavier(unittest.TestCase):
    def test_raccourcis_logiques_en_touches_physiques_azerty(self):
        self.assertEqual(e2e.combinaison("ctrl-w"), "ctrl-z")
        self.assertEqual(e2e.combinaison("ctrl-l"), "ctrl-l")
        self.assertEqual(e2e.combinaison("ctrl-t"), "ctrl-t")
        self.assertEqual(e2e.combinaison("alt-left"), "alt-left")
        self.assertEqual(e2e.combinaison("ret"), "ret")

    def test_saisie_d_une_url(self):
        t = e2e.touches_de("https://a.com")
        self.assertEqual(t[:5], ["h", "t", "t", "p", "s"])
        self.assertIn("dot", t)            # ':'
        self.assertIn("shift-dot", t)      # '/'
        self.assertIn("q", t)              # 'a' AZERTY
        with self.assertRaises(ValueError):
            e2e.touches_de("é")


class Pixels(unittest.TestCase):
    def test_png_et_ppm(self):
        l, h = 4, 3
        rgb = bytes(fixture.COULEURS["accueil"]) * (l * h)
        with tempfile.TemporaryDirectory() as t:
            ppm = Path(t) / "a.ppm"
            ppm.write_bytes(b"P6\n# c\n4 3\n255\n" + rgb)
            ll, hh, lu = e2e.lit_ppm(ppm)
            self.assertEqual((ll, hh, lu), (l, h, rgb))
            e2e.ecrit_png(Path(t) / "a.png", l, h, rgb)
            self.assertTrue((Path(t) / "a.png").read_bytes().startswith(b"\x89PNG"))

    def test_bloc_de_couleur_et_ecran_change(self):
        fond = bytes((255, 255, 255)) * 100
        bloc = bytes(fixture.COULEURS["resultats"]) * 100
        self.assertEqual(e2e.pixels_de_couleur(fond, fixture.COULEURS["resultats"]), 0)
        self.assertEqual(e2e.pixels_de_couleur(bloc, fixture.COULEURS["resultats"]), 100)
        self.assertEqual(e2e.part_differente(fond, fond), 0.0)
        self.assertEqual(e2e.part_differente(fond, bloc), 1.0)


class Qemu(unittest.TestCase):
    def test_whpx_jamais_cpu_max_tcg_max_kvm_host(self):
        o = SimpleNamespace(memoire=4096, smp=4, boot="b", disque="d", accel="whpx", whpx_irqchip="off")
        a = e2e.arguments_qemu(o, Path("s.log"), 4444)
        self.assertIn(e2e.CPU_WHPX, a)
        self.assertNotIn("max", a)
        self.assertIn("format=raw,file=d,snapshot=on", a)
        o.accel = "tcg"
        self.assertIn("max", e2e.arguments_qemu(o, Path("s.log"), 4444))
        o.accel = "kvm"
        self.assertIn("host", e2e.arguments_qemu(o, Path("s.log"), 4444))


class Disque(unittest.TestCase):
    def test_image_utilisateur_autostart_retire_url_remplacee_source_intacte(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "autorun").write_text("uname\nexport BO_AUTOSTART_BROWSER=1\nexport BOUCHAUD_M9_URL='https://x'\ndesktop\n")
            src = t / "src.img"
            with tarfile.open(src, "w", format=tarfile.USTAR_FORMAT) as tar:
                tar.add(t / "autorun", arcname="./autorun")
            avant = e2e.sha256(src)
            sortie = t / "e2e.img"
            subprocess.run([sys.executable, "-I", str(ICI / "prepare_disque.py"), "--image", str(src),
                            "--url", "http://10.0.2.2:18300/accueil.html", "--sortie", str(sortie)], check=True,
                           capture_output=True)
            self.assertEqual(e2e.sha256(src), avant)
            self.assertEqual(sortie.stat().st_size % 512, 0)
            # Zone persistante de mkdisk.sh : sans elle, pas de /persist et le
            # BrowserHost s'arrete avec le code 1.
            zone = 262144 * 512
            self.assertGreaterEqual(sortie.stat().st_size, zone + (1025 + 1) * 512)
            with sortie.open("rb") as f:
                f.seek(-zone, 2)
                self.assertEqual(f.read(4096), b"\0" * 4096)
            autorun = tarfile.open(sortie).extractfile("./autorun").read().decode()
            self.assertNotIn("BO_AUTOSTART_BROWSER", autorun)
            self.assertIn("export BOUCHAUD_M9_URL='http://10.0.2.2:18300/accueil.html'\ndesktop", autorun)
            self.assertNotIn("https://x", autorun)


class Metriques(unittest.TestCase):
    def test_e2e02_exige_trame_et_document_dans_les_deux_ordres(self):
        definition = json.loads((ICI / "scenarios.json").read_text(encoding="utf-8"))
        scenario = next(sc for sc in definition["scenarios"] if sc["id"] == "E2E-02")
        groupe = next(e for e in scenario["etapes"] if "attend_tous" in e)
        fenetre = "BOUCHAUD_ATELIER_CLIENT_PREMIERE_TRAME pid=17 titre=Ladybird\n"
        trame = "BOUCHAUD_UI_FIRST_FRAME onglet=1 page=1\n"
        document = "[LB:NAV] onglet=1 document_charge url=http://10.0.2.2:18300/accueil.html\n"
        with tempfile.TemporaryDirectory() as dossier:
            options = SimpleNamespace(tls_dir=None, port_fixture=18300)
            banc = e2e.Banc(options, Path(dossier))
            banc.vars["pid_navigateur"] = "17"
            banc.qemu = SimpleNamespace(poll=lambda: 0, returncode=0)
            for sequence in (fenetre + trame + document, fenetre + document + trame):
                with self.subTest(sequence=sequence):
                    banc.curseur = 0
                    banc.instants = {}
                    banc.serie.write_text(sequence)
                    self.assertEqual(banc.etape(groupe), (True, ""))
                    self.assertEqual(set(banc.instants), {"fenetre", "premiere_trame", "accueil_charge"})
                    reste = banc.texte()[banc.curseur:]
                    self.assertNotIn("document_charge", reste)
                    self.assertNotIn("BOUCHAUD_UI_FIRST_FRAME", reste)
            cas_invalides = {
                "document absent": (fenetre + trame, 0),
                "trame absente": (fenetre + document, 0),
                "autre navigation": (fenetre + trame + document.replace("accueil.html", "accueil.html-autre"), 0),
                "autre onglet": (fenetre + trame + document.replace("onglet=1", "onglet=2"), 0),
                "document ancien": (document + fenetre + trame, len(document)),
                "navigation remplacée": (fenetre + trame + "BOUCHAUD_STAGE2_LADYBIRD_LAUNCHED pid=18\n" + document, 0),
            }
            for cas, (texte, curseur) in cas_invalides.items():
                with self.subTest(cas=cas):
                    banc.serie.write_text(texte)
                    banc.curseur = curseur
                    self.assertFalse(banc.etape(groupe)[0])

    def test_e2e02_conserve_la_capture_de_pixels(self):
        definition = json.loads((ICI / "scenarios.json").read_text(encoding="utf-8"))
        scenario = next(sc for sc in definition["scenarios"] if sc["id"] == "E2E-02")
        etapes = scenario["etapes"]
        self.assertEqual(etapes[-1], {"capture": "02-navigateur", "couleur": "accueil", "min_px": 20000})

        class BancSansPixels:
            curseur = 0
            instants = {}

            def etape(self, etape):
                if "capture" in etape:
                    return False, "bloc absent"
                return True, ""

            def texte(self):
                return ""

            def maintenant_ms(self):
                return 0

        obtenu = e2e.joue(BancSansPixels(), scenario, {"E2E-01": {"statut": "PASS"}})
        self.assertEqual(obtenu["statut"], "FAIL")
        self.assertEqual(obtenu["cause"], "bloc absent")

    def test_instants_locaux_au_parcours(self):
        class FauxBanc:
            def __init__(self):
                self.instants = {"lancement_qemu": 0.0, "requete": 100.0, "resultats": 900.0}
                self.t = 1000.0
            def texte(self):
                return ""
            def maintenant_ms(self):
                self.t += 10
                return self.t
            def etape(self, e):
                if "nom" in e:
                    self.instants[e["nom"]] = self.maintenant_ms()
                return (False, "bloque") if e.get("echoue") else (True, "")
        sc = {"id": "X", "titre": "x", "etapes": [{"pause_s": 0, "nom": "requete"}, {"pause_s": 0, "echoue": True}],
              "metriques": [{"nom": "m", "de": "requete", "a": "resultats"},
                            {"nom": "boot", "de": "lancement_qemu", "a": "requete"}]}
        r = e2e.joue(FauxBanc(), sc, {})
        self.assertEqual(r["statut"], "FAIL")
        # `resultats` vient d'un AUTRE parcours : jamais reutilise.
        self.assertIsNone(r["metriques"]["m"])
        self.assertIsNotNone(r["metriques"]["boot"])

    def test_e2e04g_joue_en_dernier_dans_l_onglet_actif(self):
        # BOUCHAUD_E2E_04G_EN_DERNIER_V1 : Google reel, sous TCG, peut tenir
        # le WebContent de l'onglet plusieurs minutes (ed0a8e78 : article-1
        # jamais demarre apres 04G). Aucun parcours bloquant ne le suit, et le
        # numero d'onglet est releve (Ladybird l'ecrit), pas suppose.
        d = json.loads((ICI / "scenarios.json").read_text(encoding="utf-8"))
        scenarios = d["scenarios"]
        self.assertEqual(scenarios[-1]["id"], "E2E-04G")
        self.assertFalse(scenarios[-1].get("bloquant", True))
        etapes = scenarios[-1]["etapes"]
        for e in etapes:
            self.assertNotIn("onglet=1 ", e.get("attend", ""), e)
        releve = [i for i, e in enumerate(etapes) if "(?P<onglet_g>" in e.get("attend", "")]
        premiere_attente = next(i for i, e in enumerate(etapes) if "document_charge" in e.get("attend", ""))
        self.assertEqual(len(releve), 1)
        self.assertLess(releve[0], premiere_attente)

    def test_e2e05_ramene_l_onglet_1_avant_d_y_revenir(self):
        d = json.loads((ICI / "scenarios.json").read_text(encoding="utf-8"))
        etapes = [x for x in d["scenarios"] if x["id"] == "E2E-05"][0]["etapes"]
        i_charge = next(i for i, e in enumerate(etapes) if "onglet=1 document_charge url=${FIXTURE}/article-1.html" in e.get("attend", ""))
        i_capture = next(i for i, e in enumerate(etapes) if e.get("couleur") == "article-1")
        i_ctrl_t = next(i for i, e in enumerate(etapes) if e.get("touches") == ["ctrl-t"])
        self.assertLess(i_charge, i_ctrl_t)
        self.assertLess(i_charge, i_capture)


class Fenetre(unittest.TestCase):
    def test_zone_client_derniere_publiee(self):
        t = ("BOUCHAUD_ATELIER_FENETRE_CLIENT titre=Ladybird x=10 y=20 w=300 h=200\n"
             "BOUCHAUD_ATELIER_FENETRE_CLIENT titre=DOOM x=1 y=2 w=3 h=4\n"
             "BOUCHAUD_ATELIER_FENETRE_CLIENT titre=Ladybird x=90 y=60 w=1100 h=604\n")
        self.assertEqual(e2e.zone_client(t, "Ladybird"), (90, 60, 1100, 604))
        self.assertIsNone(e2e.zone_client(t, "Notes"))

    def test_page_de_resultats_bloc_cliquable_vers_l_article(self):
        html = fixture.page("resultats", "R", "x", lien_bloc="/article-1.html")
        self.assertIn("<a id='lien-bloc' href='/article-1.html'", html)
        self.assertIn(fixture.hexa(fixture.COULEURS["resultats"]), html)


class CausesParParcours(unittest.TestCase):
    def test_lignes_du_parcours_causes_puis_fin(self):
        t = "\n".join(["[x] [MEM-NG-HEAP] a=1", "[LB:NAV] onglet=1 demande url=https://expired.badssl.com/",
                        "RS_ECHEC url=https://expired.badssl.com/ code=60", "autre chose"])
        l = e2e.lignes_du_parcours(t)
        self.assertEqual(l[0], "[LB:NAV] onglet=1 demande url=https://expired.badssl.com/")
        self.assertIn("RS_ECHEC url=https://expired.badssl.com/ code=60", l)
        self.assertIn("autre chose", l)
        self.assertFalse(any("MEM-NG" in x for x in l))


class RefusTls(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(ICI / "tls"))
        import genere_tls
        self.t = tempfile.TemporaryDirectory()
        self.dossier = Path(self.t.name)
        self.moyen = genere_tls.genere(self.dossier)
        if not self.moyen:
            self.skipTest("ni cryptography ni openssl : materiel TLS de banc indisponible")

    def tearDown(self):
        self.t.cleanup()

    def test_certificat_expire_refuse_pour_son_expiration(self):
        import socket
        import ssl
        serveur = fixture.serveur_tls(0, self.dossier)
        port = serveur.server_address[1]
        threading.Thread(target=serveur.serve_forever, daemon=True).start()
        try:
            ctx = ssl.create_default_context(cafile=str(self.dossier / "ca.pem"))
            ctx.check_hostname = False  # 10.0.2.2 cote invite ; ici 127.0.0.1
            with socket.create_connection(("127.0.0.1", port), timeout=10) as brut:
                with self.assertRaises(ssl.SSLCertVerificationError) as e:
                    ctx.wrap_socket(brut).close()
            # Refuse pour l'EXPIRATION : l'autorite et les extensions sont reconnues.
            self.assertIn("expired", str(e.exception))
        finally:
            serveur.shutdown()

    def test_aucune_cle_privee_dans_le_depot(self):
        for p in (q for q in (ICI / "tls").iterdir() if q.is_file()):
            self.assertNotIn(b"PRIVATE KEY", p.read_bytes(), p)

    def test_disque_e2e_recoit_l_autorite_de_test(self):
        sys.path.insert(0, str(ICI))
        import prepare_disque
        ca = (self.dossier / "ca.pem").read_bytes()
        base = b"-----BEGIN CERTIFICATE-----\nX\n-----END CERTIFICATE-----\n"
        self.assertEqual(prepare_disque.avec_ca_de_test(base, b""), base)
        magasin = prepare_disque.avec_ca_de_test(base, ca)
        self.assertTrue(magasin.startswith(base.rstrip(b"\n")))
        self.assertTrue(magasin.endswith(ca))


class Extrait(unittest.TestCase):
    def test_extrait_sans_bruit_ni_couleur_borne(self):
        with tempfile.TemporaryDirectory() as t:
            j = Path(t) / "serial.log"
            j.write_text("\n".join(["\x1b[36m[PROC-STAT] x\x1b[0m", "gui: navigateur : refus"]
                                   + [f"ligne {i}" for i in range(200)]) + "\n")
            ex = e2e.extrait_journal(j, 50)
            self.assertEqual(len(ex), 50)
            self.assertEqual(ex[-1], "ligne 199")
            self.assertFalse(any("PROC-STAT" in l or "\x1b" in l for l in ex))
            self.assertEqual(e2e.extrait_journal(Path(t) / "absent.log"), [])

    def test_bilans_periodiques_filtres_causes_gardees(self):
        with tempfile.TemporaryDirectory() as t:
            j = Path(t) / "serial.log"
            j.write_text("\n".join([
                "[02:56:29][  0%:  1%:  4%][FPS:  0] [MEM-NG-HEAP] cached_bytes=1",
                "[02:56:29][  0%:  1%:  4%][FPS:  0] [kernel] [NET-TCP] retransmissions=0",
                "[02:56:29][  0%:  1%:  4%][FPS:  0] [kernel] FAULT_FILE_BREAKDOWN faults=1",
                "[02:56:29][  0%:  1%:  4%][FPS:  0] PROCESS_DEATH pid=17 image=/bo-navigateur reason=fault",
                "[02:56:29][  0%:  1%:  4%][FPS:  0] gui: autre chose",
            ]) + "\n")
            ex = e2e.extrait_journal(j)
            self.assertEqual(len(ex), 2, ex)
            causes = e2e.causes_journal(j)
            self.assertEqual(len(causes), 1)
            self.assertIn("PROCESS_DEATH pid=17", causes[0])


class Fixture(unittest.TestCase):
    def test_requete_echappee_et_journalisee(self):
        with tempfile.TemporaryDirectory() as t:
            journal = Path(t) / "j.jsonl"
            fixture.Gestionnaire.journal = str(journal)
            journal.write_text("")
            serveur = fixture.ThreadingHTTPServer(("127.0.0.1", 0), fixture.Gestionnaire)
            threading.Thread(target=serveur.serve_forever, daemon=True).start()
            try:
                url = f"http://127.0.0.1:{serveur.server_address[1]}/resultats?q=%3Cscript%3E"
                corps = urllib.request.urlopen(url, timeout=10).read().decode()
            finally:
                serveur.shutdown()
            self.assertNotIn("<script>alert", corps)
            self.assertIn("&lt;script&gt;", corps)
            self.assertIn(fixture.hexa(fixture.COULEURS["resultats"]), corps)
            self.assertEqual(json.loads(journal.read_text().splitlines()[0])["q"], "<script>")


class ReseauEnVol(unittest.TestCase):
    """BOUCHAUD_E2E_RESEAU_EN_VOL_V1 : le diagnostic de famine lit la machine a
    etats RequestServer sans jamais changer un verdict."""

    def test_requete_terminee_absente_requete_en_cours_presente(self):
        texte = (
            "M9_RS_STATE id=1 Init -> DNSLookup\n"
            "M9_RS_STATE id=1 DNSLookup -> RetrieveCookie\n"
            "M9_RS_STATE id=1 Fetch -> Complete\n"       # 1 terminee
            "M9_RS_STATE id=2 Init -> DNSLookup\n"        # 2 encore en vol
            "M9_RS_STATE id=3 Init -> DNSLookup\n"
            "M9_RS_STATE id=3 DNSLookup -> Error\n"       # 3 en erreur (terminal)
        )
        self.assertEqual(e2e.requetes_en_vol(texte, len(texte)), ["2"])

    def test_ordre_serie_l_offset_fait_foi(self):
        # id=2 n'est en vol qu'une fois sa transition apparue dans le journal.
        texte = (
            "M9_RS_STATE id=1 Init -> DNSLookup\n"        # offset de E2E-05 ici
        )
        bord = len(texte)
        suite = texte + "M9_RS_STATE id=2 Init -> DNSLookup\n"
        self.assertEqual(e2e.requetes_en_vol(suite, bord), ["1"])      # a l'entree
        self.assertEqual(e2e.requetes_en_vol(suite, len(suite)), ["1", "2"])  # a la sortie

    def test_ids_tries_numeriquement(self):
        texte = "".join(f"M9_RS_STATE id={i} Init -> DNSLookup\n" for i in (2, 10, 1))
        self.assertEqual(e2e.requetes_en_vol(texte, len(texte)), ["1", "2", "10"])


if __name__ == "__main__":
    unittest.main()
