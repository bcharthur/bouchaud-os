#!/usr/bin/env python3
"""Bouchaud Physical Lab -- l'hote du laboratoire physique (BOUCHAUD_LAB_PHYSIQUE_V1).

Construit, signe, publie, deploie et qualifie des candidats sur le Trigkey en
REUTILISANT la chaine existante, sans infrastructure parallele :

  image A/B         tools/release/build_trigkey_ab_image.sh  (BO_PROFIL=lab)
  signature         tools/release/fabrique_release.py        (--canal lab --cle-lab)
  transport         agent OTA de l'image (bo-ota, anneau 3) qui lit un miroir HTTP
  installation      updated -> slot INACTIF, revérifié par le noyau (signature,
                    plancher anti-retour, empreinte relue sur disque)
  bascule, rollback chargeur A/B (essais bornes, retour automatique au slot sain)
  controle          BRDP authentifie (tools/remote/bouchaud-lab.py)
  ecriture cle USB  tools/install/installe_ssd.py (identite exacte + phrase tapee)

Ce que ce script ne fait JAMAIS : ecrire sur un disque, afficher un secret,
fusionner quoi que ce soit, declarer PHYSICAL ce qu'il n'a pas observe.

    bplab.py init                     cles LAB, jeton BRDP, GUID de la cle USB, lab.json
    bplab.py image [COMMIT]           image USB A/B initiale (fichier ; aucun flash)
    bplab.py candidat [COMMIT]        construit, signe et PUBLIE un candidat sur le canal lab
    bplab.py servir                   miroir HTTP du canal lab (a laisser tourner)
    bplab.py deployer [COMMIT]        candidat + declenchement + attente + qualification
    bplab.py qualifier                controles de sante materiels sur ce qui tourne
    bplab.py retablir                 republie le dernier candidat QUALIFIE (sequence neuve)
    bplab.py file ajoute [COMMIT]     met un deploiement en file (rend la main aussitot)
    bplab.py travailleur              traite la file, un deploiement a la fois
    bplab.py etat                     resume : installe, candidat, dernier sain, derniers runs
    bplab.py telemetrie               enregistre la telemetrie UDP 2223 (canal de survie)
    bplab.py alimentation cycle       coupe puis remet le courant (mecanisme externe configure)

Secrets : ~/.config/bouchaud-lab (0700 ; fichiers 0600). Donnees :
~/.local/share/bouchaud-lab. Surcharges : BOUCHAUD_LAB_CONF, BOUCHAUD_LAB_DONNEES.
"""
from __future__ import annotations

import argparse
import datetime as dt
import functools
import http.server
import importlib.util
import json
import os
import secrets
import shutil
import socketserver
import subprocess
import sys
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
CONF = Path(os.environ.get("BOUCHAUD_LAB_CONF", Path.home() / ".config/bouchaud-lab"))
DONNEES = Path(os.environ.get("BOUCHAUD_LAB_DONNEES", Path.home() / ".local/share/bouchaud-lab"))
# La repetition QEMU (tools/lab/repetition_qemu.sh) garde les secrets et
# l'arbre de construction, mais pas la configuration ni l'etat du vrai labo.
CONFIG = Path(os.environ.get("BOUCHAUD_LAB_JSON", CONF / "lab.json"))
ARBRE = Path(os.environ.get("BOUCHAUD_LAB_ARBRE", DONNEES / "arbre"))

CONFIG_DEFAUT = {
    # Une liste : l'agent OTA essaie chaque source. Gravees dans l'image.
    "source_ota": ["http://192.168.1.57:8765/lab", "http://192.168.137.1:8765/lab"],
    "ecoute": ["0.0.0.0", 8765],
    "cible": "169.254.178.21",
    "port_brdp": 2222,
    "source_ip": None,
    "alimentation": {"type": "manuel"},
    "delais": {"installation_s": 1800, "sante_s": 300, "gel_s": 240, "stabilite_s": 120, "brdp_s": 10},
}


class Refus(Exception):
    pass


def horodatage() -> str:
    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def journal(*mots) -> None:
    """Le recit va sur stderr ; stdout ne porte que les resultats (JSON)."""
    print(f"[{horodatage()}] " + " ".join(str(m) for m in mots), file=sys.stderr, flush=True)


def ecrit_json(p: Path, objet) -> None:
    """Atomique : un lecteur voit l'ancien ou le nouveau, jamais un demi-fichier."""
    p.parent.mkdir(parents=True, exist_ok=True)
    t = p.with_name(p.name + ".tmp")
    t.write_text(json.dumps(objet, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    os.replace(t, p)


def lit_json(p: Path, defaut=None):
    try:
        return json.loads(p.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return defaut


def module(chemin: Path, nom: str):
    spec = importlib.util.spec_from_file_location(nom, chemin)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


@functools.cache
def brdp():
    return module(RACINE / "tools/remote/bouchaud-lab.py", "bouchaud_lab")


@functools.cache
def fabrique():
    return module(RACINE / "tools/release/fabrique_release.py", "fabrique_release")


# ---------------------------------------------------------------------------
# Secrets et configuration
# ---------------------------------------------------------------------------

def secret(nom: str) -> str:
    p = CONF / nom
    if not p.is_file():
        raise Refus(f"secret_absent {p} (bplab.py init)")
    if p.stat().st_mode & 0o077:
        raise Refus(f"secret_trop_ouvert {p} (chmod 600)")
    return p.read_text(encoding="utf-8").strip()


def config() -> dict:
    c = lit_json(CONFIG)
    if c is None:
        raise Refus(f"configuration_absente {CONFIG} (bplab.py init)")
    fusion = dict(CONFIG_DEFAUT)
    fusion.update(c)
    fusion["delais"] = {**CONFIG_DEFAUT["delais"], **c.get("delais", {})}
    return fusion


def sources_ota(c: dict) -> list[str]:
    s = c["source_ota"]
    return [s] if isinstance(s, str) else list(s)


def cle_publique() -> str:
    pub = (CONF / "lab.pub").read_text(encoding="utf-8").strip()
    if pub != fabrique().publique_de(CONF / "lab-ed25519.pem"):
        raise Refus("lab.pub_ne_correspond_pas_a_la_cle_privee")
    return pub


def fait_init(_args) -> int:
    CONF.mkdir(parents=True, exist_ok=True)
    os.chmod(CONF, 0o700)
    ancien = os.umask(0o077)
    try:
        pem = CONF / "lab-ed25519.pem"
        if not pem.exists():
            subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(pem)], check=True)
            journal("CLE_LAB_CREEE", pem)
        (CONF / "lab.pub").write_text(fabrique().publique_de(pem) + "\n")
        jeton = CONF / "jeton-brdp"
        if not jeton.exists():
            jeton.write_text(secrets.token_hex(32) + "\n")
            journal("JETON_BRDP_CREE", jeton)
        guid = CONF / "media-guid"
        if not guid.exists():
            tire = subprocess.run([sys.executable, str(RACINE / "tools/release/pose_guid_disque_gpt.py"), "--tire"],
                                  check=True, capture_output=True, text=True).stdout.strip().lower()
            guid.write_text(tire + "\n")
            journal("GUID_CLE_USB_TIRE", guid)
        if not CONFIG.exists():
            ecrit_json(CONFIG, CONFIG_DEFAUT)
            journal("CONFIGURATION_CREEE", CONFIG, "(a relire : source_ota, cible, alimentation)")
    finally:
        os.umask(ancien)
    for nom in ("lab-ed25519.pem", "jeton-brdp", "media-guid", "lab.pub"):
        os.chmod(CONF / nom, 0o600)
    journal("LAB_PRET cle_publique=" + cle_publique(), "conf=" + str(CONF))
    return 0


# ---------------------------------------------------------------------------
# Construction : un arbre de construction PERSISTANT (cache cargo), detache
# ---------------------------------------------------------------------------

def resout_commit(ref: str) -> str:
    subprocess.run(["git", "-C", str(RACINE), "fetch", "-q", "origin"], check=False)
    r = subprocess.run(["git", "-C", str(RACINE), "rev-parse", "--verify", f"{ref}^{{commit}}"],
                       capture_output=True, text=True)
    if r.returncode != 0:
        raise Refus(f"commit_introuvable {ref}")
    return r.stdout.strip()


def arbre_a(commit: str) -> Path:
    """Le worktree de construction du labo, place sur `commit` (jamais le tien)."""
    arbre = ARBRE
    if not (arbre / ".git").exists():
        subprocess.run(["git", "-C", str(RACINE), "worktree", "add", "--detach", str(arbre), commit], check=True)
    else:
        if subprocess.run(["git", "-C", str(arbre), "status", "--porcelain"], capture_output=True,
                          text=True, check=True).stdout.strip():
            raise Refus(f"arbre_de_construction_sale {arbre} (un build a laisse des fichiers suivis ou non ignores)")
        subprocess.run(["git", "-C", str(arbre), "checkout", "-q", "--detach", commit], check=True)
    return arbre


def construit(commit: str, sequence: int, nom: str, diag: bool = False) -> Path:
    """Image A/B de profil lab pour `commit`, avec la sequence anti-retour `sequence`."""
    c = config()
    arbre = arbre_a(commit)
    sortie = DONNEES / "constructions" / nom
    if sortie.exists():
        raise Refus(f"construction_deja_presente {sortie}")
    env = dict(os.environ)
    env.update({
        "BO_PROFIL": "lab",
        "BOUCHAUD_CLE_LAB": cle_publique(),
        "BOUCHAUD_DEBUG_TOKEN": secret("jeton-brdp"),
        "BO_MEDIA_AUTORISE": secret("media-guid"),
        "BO_OTA_SOURCE": " ".join(sources_ota(c)),
        "BO_SEQUENCE": str(sequence),
        # Un candidat defaillant le dit dans sa version (jamais confondu).
        "BO_VERSION": f"lab-{commit[:12]}-s{sequence}" + (f"-{os.environ['BO_BANC_AB']}" if os.environ.get("BO_BANC_AB") else ""),
        "BO_DIAG_JALONS": "1" if diag else "0",
    })
    for v in ("BOUCHAUD_CLE_VERSION_DEV", "BOUCHAUD_CA_BANC_DEV"):
        env.pop(v, None)
    # Composants hors depot declares dans lab.json : chaque candidat les porte,
    # sans variable a exporter. L'environnement, s'il les pose, a priorite.
    for cle, variable in (("ladybird_natif", "BO_NATIF_LADYBIRD"), ("firmware_wifi_bt", "BO_FIRMWARE_WIFI_BT")):
        if c.get(cle) and not env.get(variable):
            chemin = Path(c[cle]).expanduser()
            if not chemin.is_absolute():
                chemin = DONNEES / chemin
            if not chemin.is_dir():
                raise Refus(f"composant_absent {cle}={chemin}")
            env[variable] = str(chemin)
    if env.get("BO_NATIF_LADYBIRD"):
        env.setdefault("BO_LAB_COMPLET", "1")
    journaux = DONNEES / "journal"
    journaux.mkdir(parents=True, exist_ok=True)
    trace = journaux / f"construction-{nom}.log"
    journal("CONSTRUCTION", commit[:12], f"sequence={sequence}", f"journal={trace}")
    with trace.open("w") as f:
        r = subprocess.run(["bash", "tools/release/build_trigkey_ab_image.sh", str(sortie)],
                           cwd=arbre, env=env, stdout=f, stderr=subprocess.STDOUT)
    if r.returncode != 0:
        raise Refus(f"construction_echouee code={r.returncode} journal={trace}")
    ab = lit_json(sortie / "manifest-ab.json", {})
    if ab.get("profil") != "lab" or ab.get("commit") != commit:
        raise Refus("manifest-ab.json_ne_decrit_pas_cette_construction")
    return sortie


def nouvelle_sequence() -> int:
    """Monotone : l'horloge, jamais moins que la derniere sequence emise + 1."""
    etat = lit_json(DONNEES / "etat.json", {})
    return max(int(time.time()), int(etat.get("derniere_sequence", 0)) + 1)


def note_etat(**champs) -> dict:
    etat = lit_json(DONNEES / "etat.json", {})
    etat.update(champs)
    ecrit_json(DONNEES / "etat.json", etat)
    return etat


def fait_image(args) -> int:
    commit = resout_commit(args.commit)
    seq = nouvelle_sequence()
    note_etat(derniere_sequence=seq)
    diag = bool(getattr(args, "diag", False))
    sortie = construit(commit, seq, f"image-s{seq}-{commit[:12]}{'-diag' if diag else ''}", diag=diag)
    note_etat(image_initiale={"commit": commit, "sequence": seq, "chemin": str(sortie / "disque-ab.img"),
                              "construite": horodatage()})
    journal("IMAGE_INITIALE_PRETE", sortie / "disque-ab.img", f"commit={commit[:12]} sequence={seq}",
            "niveau=BUILD_ONLY PHYSICAL=NOT_RUN")
    journal("AUCUNE_ECRITURE_DISQUE : flasher avec tools/install/installe_ssd.py (identite exacte) "
            "ou Rufus en mode DD, uniquement sur la cle USB dediee")
    return 0


# ---------------------------------------------------------------------------
# Canal lab : releases signees LAB, publication atomique
# ---------------------------------------------------------------------------

def publie(release: Path) -> None:
    canal = DONNEES / "canal"
    canal.mkdir(parents=True, exist_ok=True)
    tmp = canal / ".lab.tmp"
    if tmp.is_symlink() or tmp.exists():
        tmp.unlink()
    tmp.symlink_to(os.path.relpath(release, canal))
    os.replace(tmp, canal / "lab")


def fait_candidat_commit(commit: str) -> dict:
    seq = nouvelle_sequence()
    note_etat(derniere_sequence=seq)
    nom = f"s{seq}-{commit[:12]}"
    sortie = construit(commit, seq, nom)
    release = DONNEES / "releases" / str(seq)
    version = f"lab-{commit[:12]}-s{seq}"
    r = subprocess.run([sys.executable, str(RACINE / "tools/release/fabrique_release.py"),
                        "--image", str(sortie / "system-slot.img"), "--version", version,
                        "--sequence", str(seq), "--canal", "lab", "--commit", commit,
                        "--sortie", str(release), "--cle-lab", str(CONF / "lab-ed25519.pem"),
                        "--parties-mio", "4", "--joint", str(sortie / "manifest-ab.json")],
                       capture_output=True, text=True)
    if r.returncode != 0:
        raise Refus(f"signature_lab_refusee {r.stderr.strip()[-300:]}")
    publie(release)
    candidat = {"commit": commit, "sequence": seq, "version": version, "release": str(release),
                "publie": horodatage()}
    note_etat(candidat=candidat)
    journal("CANDIDAT_PUBLIE", version, "sources=" + ",".join(sources_ota(config())))
    return candidat


def fait_candidat(args) -> int:
    fait_candidat_commit(resout_commit(args.commit))
    return 0


class Miroir(http.server.SimpleHTTPRequestHandler):
    """GET/HEAD seulement, pas d'index de repertoire, chaque requete journalisee."""

    def list_directory(self, path):
        self.send_error(404)
        return None

    def log_message(self, fmt, *a):
        with (DONNEES / "journal" / "http.log").open("a") as f:
            f.write(f"{horodatage()} {self.client_address[0]} {fmt % a}\n")


def fait_servir(_args) -> int:
    hote, port = config()["ecoute"]
    (DONNEES / "canal").mkdir(parents=True, exist_ok=True)
    (DONNEES / "journal").mkdir(parents=True, exist_ok=True)
    gestionnaire = functools.partial(Miroir, directory=str(DONNEES / "canal"))
    socketserver.ThreadingTCPServer.allow_reuse_address = True
    with http.server.ThreadingHTTPServer((hote, int(port)), gestionnaire) as srv:
        journal("MIROIR_LAB", f"http://{hote}:{port}/lab/", "racine=" + str(DONNEES / "canal"))
        srv.serve_forever()
    return 0


# ---------------------------------------------------------------------------
# BRDP : observer ce qui tourne VRAIMENT
# ---------------------------------------------------------------------------

def interroge(*commandes: str) -> dict:
    """Une session BRDP, les commandes demandees ; {} si la cible ne repond pas."""
    c = config()
    lab = brdp()
    try:
        with lab.ClientBrdp(c["cible"], secret("jeton-brdp"), port=int(c["port_brdp"]),
                            delai=float(c["delais"]["brdp_s"]), source_ip=c.get("source_ip")) as client:
            return {nom: client.commande(nom) for nom in commandes}
    except (lab.ErreurLab, OSError):
        return {}


def capture(dossier: Path, avec_serie: bool = True) -> dict:
    """Instantane complet de la cible dans `dossier` (rien n'est deduit)."""
    dossier.mkdir(parents=True, exist_ok=True)
    vu = interroge("update-status", "status", "services", "memory", "net", "rtl8168", "blackbox", "audit")
    ecrit_json(dossier / "brdp.json", vu)
    if avec_serie and vu:
        c = config()
        lab = brdp()
        try:
            with lab.ClientBrdp(c["cible"], secret("jeton-brdp"), port=int(c["port_brdp"]), delai=30.0,
                                source_ip=c.get("source_ip")) as client:
                lab.capture_serial_snapshot(client, dossier / "serie.log", 512 * 1024)
        except (lab.ErreurLab, OSError) as e:
            (dossier / "serie.erreur").write_text(str(e) + "\n")
    return vu


def lit_serie(dossier: Path) -> str:
    p = dossier / "serie.log"
    return p.read_text(errors="replace") if p.is_file() else ""


# ---------------------------------------------------------------------------
# Jugement : PUR (teste par tools/lab/test_bplab.py)
# ---------------------------------------------------------------------------

def juge_bascule(avant: dict, apres: dict, candidat_commit: str) -> str:
    """Que s'est-il passe entre deux `update status` ? Rien n'est suppose.

    INJOIGNABLE   aucune reponse apres l'attente
    NON_INSTALLE  meme demarrage : l'agent n'a rien installe (refus, reseau...)
    RECOVERY      le chargeur a demarre RECOVERY
    ROLLBACK      nouveau demarrage, mais pas sur le candidat (retour A/B)
    SANS_SANTE    le candidat tourne mais n'a pas confirme sa sante
    CANDIDAT_SAIN le candidat tourne et sa sante est confirmee
    """
    if not apres:
        return "INJOIGNABLE"
    if avant and apres.get("boot_id") == avant.get("boot_id"):
        return "NON_INSTALLE"
    if apres.get("recovery"):
        return "RECOVERY"
    demarre = str(apres.get("build_commit") or "")
    if len(demarre) < 7 or not candidat_commit.startswith(demarre):
        return "ROLLBACK"
    if not apres.get("health_confirmed"):
        return "SANS_SANTE"
    return "CANDIDAT_SAIN"


SIGNES_DE_PANIQUE = ("KERNEL PANIC", "PANIC:", "panicked at", "DOUBLE FAULT", "BOUCHAUD_PANIC")


def controles_materiels(vu: dict, vu_plus_tard: dict, serie: str, candidat_commit: str) -> list[dict]:
    """Les controles de sante MATERIELS d'un candidat. Chaque controle dit ce
    qu'il a observe ; un controle sans donnee est NOT_RUN, jamais PASS."""
    def c(nom, ok, observe):
        return {"controle": nom, "verdict": "NOT_RUN" if ok is None else ("PASS" if ok else "FAIL"),
                "observe": observe}
    u, s = vu.get("update-status", {}), vu.get("status", {})
    u2, s2 = vu_plus_tard.get("update-status", {}), vu_plus_tard.get("status", {})
    mem = vu.get("memory", {})
    sortie = [
        c("sha_demarre", (candidat_commit.startswith(u["build_commit"]) and len(u["build_commit"]) >= 7)
          if u.get("build_commit") else None, u.get("build_commit")),
        c("sante_services_critiques", u.get("health_confirmed") if u else None, u.get("health_confirmed")),
        c("auditeur_noyau_sain", s.get("audit", {}).get("sain") if s else None,
          {"sain": s.get("audit", {}).get("sain"), "dernier_verdict": vu.get("audit", {}).get("dernier")}),
        c("aucune_mort_de_service", (s.get("service_deaths") == 0) if "service_deaths" in s else None,
          {k: s.get(k) for k in ("service_deaths", "process_abnormal_exits", "service_restart_failures")}),
        c("reseau_rtl8168_second_tour", (int(s.get("rx_rendus_tour2", 0)) > 0) if s else None,
          {"rx_packets": s.get("rx_packets"), "rx_rendus_tour2": s.get("rx_rendus_tour2")} if s else None),
        c("memoire_releve", bool(mem) if vu else None,
          {k: v for k, v in mem.items() if k not in ("ok", "cmd")} if mem else None),
        c("journal_sans_panique", (not any(p in serie for p in SIGNES_DE_PANIQUE)) if serie else None,
          f"{len(serie)} octets" if serie else None),
        c("stabilite_meme_demarrage",
          (u2.get("boot_id") == u.get("boot_id") and int(s2.get("t_ns", 0)) > int(s.get("t_ns", 0)))
          if (u and u2) else None,
          {"boot_id": [u.get("boot_id"), u2.get("boot_id")], "t_ns": [s.get("t_ns"), s2.get("t_ns")]}),
    ]
    return sortie


def verdict_qualification(controles: list[dict]) -> str:
    """QUALIFIE_PHYSIQUE seulement si TOUT est PASS ; un NOT_RUN suffit a refuser."""
    if any(x["verdict"] == "FAIL" for x in controles):
        return "ECHEC"
    if any(x["verdict"] != "PASS" for x in controles):
        return "INCOMPLET"
    return "QUALIFIE_PHYSIQUE"


# ---------------------------------------------------------------------------
# Deploiement, qualification, retablissement
# ---------------------------------------------------------------------------

def alimentation(action: str) -> bool:
    """Mecanisme EXTERNE (prise pilotee, relais...). `manuel` : rien n'est fait."""
    a = config()["alimentation"]
    if a.get("type") != "commande":
        journal("ALIMENTATION_MANUELLE_REQUISE", action, "(aucune prise pilotee configuree dans lab.json)")
        return False
    for etape in (("couper", "allumer") if action == "cycle" else (action,)):
        argv = a.get(etape)
        if not isinstance(argv, list) or not argv:
            raise Refus(f"alimentation_{etape}_non_configuree")
        subprocess.run(argv, check=True, timeout=30)
        journal("ALIMENTATION", etape)
        if etape == "couper":
            time.sleep(10)
    return True


def attend_bascule(avant: dict, candidat_commit: str) -> tuple[str, dict, int]:
    """Attend (cote HOTE, sans rien consommer d'autre) la fin de l'installation."""
    d = config()["delais"]
    fin = time.monotonic() + d["installation_s"]
    silence_depuis, cycles, dernier = None, 0, {}
    while time.monotonic() < fin:
        u = interroge("update-status").get("update-status", {})
        if u:
            silence_depuis, dernier = None, u
            if u.get("boot_id") != avant.get("boot_id"):
                # Nouveau demarrage : laisser a la sante le temps de se confirmer.
                fin_sante = time.monotonic() + d["sante_s"]
                while time.monotonic() < fin_sante and not u.get("health_confirmed"):
                    time.sleep(10)
                    u = interroge("update-status").get("update-status", u)
                return juge_bascule(avant, u, candidat_commit), u, cycles
        else:
            silence_depuis = silence_depuis or time.monotonic()
            if time.monotonic() - silence_depuis > d["gel_s"] and cycles < 3:
                # Gel complet ou redemarrage bloque : seul un mecanisme externe
                # peut agir. Chaque essai consomme une tentative du chargeur,
                # donc apres 3, il revient seul au slot sain.
                journal("GEL_PRESUME silence_s=%d" % (time.monotonic() - silence_depuis))
                if not alimentation("cycle"):
                    return "GEL_INTERVENTION_REQUISE", dernier, cycles
                cycles += 1
                silence_depuis = None
        time.sleep(15)
    return juge_bascule(avant, dernier if dernier.get("boot_id") != avant.get("boot_id") else avant,
                        candidat_commit), dernier, cycles


def qualifie(dossier: Path, candidat_commit: str) -> dict:
    vu = capture(dossier / "t0")
    time.sleep(config()["delais"]["stabilite_s"])
    vu2 = capture(dossier / "t1", avec_serie=False)
    controles = controles_materiels(vu, vu2, lit_serie(dossier / "t0"), candidat_commit)
    rapport = {"candidat": candidat_commit, "controles": controles, "verdict": verdict_qualification(controles),
               "niveau": "PHYSICAL", "horodatage": horodatage()}
    ecrit_json(dossier / "qualification.json", rapport)
    return rapport


def juge_reprise(avant: dict, apres: dict, bascule: str) -> dict:
    """BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : un candidat qui panique a chaque
    demarrage doit etre ABANDONNE par le chargeur (essais decomptes) au profit
    du slot qui tournait -- meme SHA, meme slot, sante confirmee, sans
    recovery. C'est un rollback du CHARGEUR avant toute confirmation de
    sante, pas une republication sous une sequence neuve."""
    controles = [
        ("bascule_rollback", bascule == "ROLLBACK", bascule),
        ("sha_restaure", bool(avant.get("build_commit")) and apres.get("build_commit") == avant.get("build_commit"),
         [avant.get("build_commit"), apres.get("build_commit")]),
        ("slot_restaure", apres.get("slot") == avant.get("slot"), [avant.get("slot"), apres.get("slot")]),
        ("sante_confirmee", apres.get("health_confirmed") is True, apres.get("health_confirmed")),
        ("sans_recovery", apres.get("recovery") is False, apres.get("recovery")),
        ("nouveau_demarrage", apres.get("boot_id") not in (None, avant.get("boot_id")), apres.get("boot_id")),
    ]
    c = [{"controle": n, "verdict": "PASS" if ok else "FAIL", "observe": o} for n, ok, o in controles]
    return {"controles": c, "verdict": "REPRISE_DEMONTREE" if all(x["verdict"] == "PASS" for x in c) else "ECHEC"}


def deploie(commit: str, retablir_si_echec: bool = True, deja_publie: bool = False,
            attendu: str = "CANDIDAT_SAIN") -> dict:
    run = DONNEES / "runs" / f"{dt.datetime.now().strftime('%Y%m%d-%H%M%S')}-{commit[:12]}"
    run.mkdir(parents=True)
    rapport = {"commit": commit, "debut": horodatage(), "run": str(run)}
    try:
        avant = interroge("update-status").get("update-status", {})
        rapport["avant"] = avant
        if deja_publie:
            # Construit et publie plus tot (ex. hors de l'espace de noms isole de
            # la repetition QEMU) : il doit etre CE commit, et etre en ligne.
            candidat = lit_json(DONNEES / "etat.json", {}).get("candidat") or {}
            if candidat.get("commit") != commit or not (DONNEES / "canal" / "lab" / "manifest").is_file():
                raise Refus("aucun_candidat_publie_pour_ce_commit")
        else:
            candidat = fait_candidat_commit(commit)
        rapport["candidat"] = candidat
        if not avant:
            rapport["bascule"] = "INJOIGNABLE_AVANT"
            journal("CIBLE_INJOIGNABLE : le candidat est publie ; l'agent OTA le prendra a son prochain cycle")
            return rapport
        interroge("ota-verifier")
        journal("OTA_VERIFIER_DEMANDE", f"boot_id={avant.get('boot_id')}")
        bascule, apres, cycles = attend_bascule(avant, commit)
        rapport.update(bascule=bascule, apres=apres, cycles_alimentation=cycles)
        journal("BASCULE", bascule)
        if attendu == "ROLLBACK":
            capture(run / "apres-reprise")
            r = juge_reprise(avant, apres, bascule)
            rapport["reprise"] = r
            rapport["qualification"] = r["verdict"]
            journal("REPRISE", r["verdict"])
            return rapport
        if bascule == "CANDIDAT_SAIN":
            q = qualifie(run, commit)
            rapport["qualification"] = q["verdict"]
            if q["verdict"] == "QUALIFIE_PHYSIQUE":
                note_etat(dernier_sain={"commit": commit, "sequence": candidat["sequence"], "qualifie": horodatage()})
            elif retablir_si_echec:
                rapport["retablissement"] = retablit()
        else:
            capture(run / "echec")
            if bascule in ("SANS_SANTE",) and retablir_si_echec:
                rapport["retablissement"] = retablit()
        return rapport
    except Refus as e:
        rapport["refus"] = str(e)
        journal("REFUS", e)
        return rapport
    finally:
        rapport["fin"] = horodatage()
        ecrit_json(run / "rapport.json", rapport)
        note_etat(dernier_run={k: rapport.get(k) for k in ("commit", "bascule", "qualification", "refus", "run")})


def retablit() -> dict:
    """Le retour au dernier systeme QUALIFIE, compatible avec l'anti-retour :
    on ne redescend jamais de sequence, on republie son commit sous une
    sequence neuve. (Un candidat qui n'a pas confirme sa sante est deja
    retire par le chargeur A/B seul.)"""
    sain = lit_json(DONNEES / "etat.json", {}).get("dernier_sain")
    if not sain:
        journal("RETABLISSEMENT_IMPOSSIBLE aucun candidat qualifie connu")
        return {"verdict": "AUCUN_SAIN_CONNU"}
    journal("RETABLISSEMENT", sain["commit"][:12])
    return {"vers": sain["commit"], "rapport": deploie(sain["commit"], retablir_si_echec=False).get("run")}


def fait_deployer(args) -> int:
    if getattr(args, "banc_ab_panique", False):
        # Le candidat est construit avec la panique volontaire ; le seul
        # succes est le retour du chargeur au slot qui tournait.
        os.environ["BO_BANC_AB"] = "banc-ab-panique"
        r = deploie(resout_commit(args.commit), retablir_si_echec=False, deja_publie=args.deja_publie, attendu="ROLLBACK")
        print(json.dumps({k: r.get(k) for k in ("bascule", "qualification", "reprise", "refus", "run")}, ensure_ascii=False))
        return 0 if r.get("qualification") == "REPRISE_DEMONTREE" else 1
    r = deploie(resout_commit(args.commit), deja_publie=args.deja_publie)
    print(json.dumps({k: r.get(k) for k in ("bascule", "qualification", "refus", "run")}, ensure_ascii=False))
    return 0 if r.get("qualification") == "QUALIFIE_PHYSIQUE" else 1


def fait_qualifier(args) -> int:
    u = interroge("update-status").get("update-status", {})
    if not u:
        journal("CIBLE_INJOIGNABLE")
        return 2
    run = DONNEES / "runs" / f"{dt.datetime.now().strftime('%Y%m%d-%H%M%S')}-qualif"
    commit = args.commit or u.get("build_commit", "")
    q = qualifie(run, resout_commit(commit) if commit else "")
    print(json.dumps(q, indent=2, ensure_ascii=False))
    return 0 if q["verdict"] == "QUALIFIE_PHYSIQUE" else 1


def fait_retablir(_args) -> int:
    print(json.dumps(retablit(), ensure_ascii=False))
    return 0


# ---------------------------------------------------------------------------
# File : deposer et repartir
# ---------------------------------------------------------------------------

def fait_file(args) -> int:
    file = DONNEES / "file"
    file.mkdir(parents=True, exist_ok=True)
    commit = resout_commit(args.commit)
    p = file / f"{time.time_ns()}-{commit[:12]}.json"
    ecrit_json(p, {"commit": commit, "depose": horodatage()})
    journal("EN_FILE", p.name)
    return 0


def fait_travailleur(args) -> int:
    file, fait = DONNEES / "file", DONNEES / "file" / "fait"
    fait.mkdir(parents=True, exist_ok=True)
    journal("TRAVAILLEUR_PRET", file)
    while True:
        demandes = sorted(p for p in file.glob("*.json"))
        if not demandes:
            if args.une_fois:
                return 0
            time.sleep(30)
            continue
        p = demandes[0]
        d = lit_json(p, {})
        os.replace(p, fait / p.name)
        r = deploie(d["commit"])
        ecrit_json(fait / p.name, {**d, "resultat": {k: r.get(k) for k in ("bascule", "qualification", "refus", "run")}})


# ---------------------------------------------------------------------------
# Radios : actions a distance (BOUCHAUD_RADIO_PILOTAGE_V1)
# ---------------------------------------------------------------------------

ACTIONS_RADIO = ("wifi-demarre", "wifi-diag", "wifi-scan", "wifi-connecte",
                 "wifi-trafic", "bt-demarre", "bt-scan", "bt-diag")


def client_brdp(c: dict):
    return brdp().ClientBrdp(c["cible"], secret("jeton-brdp"), port=int(c["port_brdp"]),
                             delai=float(c["delais"]["brdp_s"]), source_ip=c.get("source_ip"))


def identifiants_wifi() -> tuple[str, str] | None:
    """`wifi.json` ({"ssid": ..., "mot_de_passe": ...}, 0600), hors depot."""
    if not (CONF / "wifi.json").is_file():
        return None
    try:
        d = json.loads(secret("wifi.json"))
        return d["ssid"], d["mot_de_passe"]
    except (ValueError, KeyError):
        raise Refus(f"wifi.json_illisible {CONF / 'wifi.json'}") from None


def action_radio(c: dict, nom: str, delai_s: float = 120.0) -> dict:
    """Lance une action et rend le `radio status` qui la conclut (attente bornee)."""
    n = ACTIONS_RADIO.index(nom) + 1
    with client_brdp(c) as client:
        if nom == "wifi-connecte":
            ids = identifiants_wifi()
            if ids is None:
                return {"nom": nom, "verdict": "NOT_RUN", "rapport": f"{CONF / 'wifi.json'} absent"}
            client.provisionne_wifi(*ids)
        depart = client.commande("radio-action", n)
    if not depart.get("accepted"):
        return {"nom": nom, "verdict": "NOT_RUN", "rapport": "refusee : une autre action est en cours"}
    avant = depart["terminees"]
    fin = time.monotonic() + delai_s
    while time.monotonic() < fin:
        time.sleep(2)
        try:
            with client_brdp(c) as client:
                etat = client.commande("radio-status")
        except (brdp().ErreurLab, OSError):
            continue
        if etat["terminees"] > avant and etat.get("action") == n:
            return {"nom": nom, "verdict": "PASS" if etat["reussie"] else "FAIL", "rapport": etat.get("rapport", "")}
    return {"nom": nom, "verdict": "FAIL", "rapport": f"pas de conclusion en {delai_s:.0f} s"}


def fait_radio(args) -> int:
    c = config()
    try:
        with client_brdp(c) as client:
            etat = client.commande("radio-status")
    except (brdp().ErreurLab, OSError) as e:
        raise Refus(f"cible_injoignable {e}") from None
    etat.pop("rapport", None)
    print(json.dumps(etat, ensure_ascii=False))
    if args.action == "etat":
        return 0
    noms = ACTIONS_RADIO if args.action == "tout" else (args.action,)
    resultats = []
    for nom in noms:
        # Sans connexion, l'essai de trafic ne mesurerait rien.
        if nom == "wifi-trafic" and any(r["nom"] == "wifi-connecte" and r["verdict"] != "PASS" for r in resultats):
            r = {"nom": nom, "verdict": "NOT_RUN", "rapport": "wifi non connecte"}
        else:
            r = action_radio(c, nom)
        resultats.append(r)
        print(f"== {r['nom']} : {r['verdict']}\n{r['rapport']}", flush=True)
    if args.action == "tout":
        dossier = DONNEES / "runs" / f"{time.strftime('%Y%m%d-%H%M%S')}-radio-{etat.get('build', 'inconnu')[:12]}"
        dossier.mkdir(parents=True, exist_ok=True)
        ecrit_json(dossier / "radio.json", {"etat": etat, "resultats": resultats})
        journal("RADIO_RELEVE", dossier / "radio.json")
    return 0 if all(r["verdict"] == "PASS" for r in resultats) else 1


def fait_etat(_args) -> int:
    etat = lit_json(DONNEES / "etat.json", {})
    runs = sorted((DONNEES / "runs").glob("*/rapport.json"))[-5:] if (DONNEES / "runs").exists() else []
    etat["derniers_runs"] = [{k: lit_json(r, {}).get(k) for k in ("commit", "bascule", "qualification", "refus")}
                             for r in runs]
    etat["file"] = len(list((DONNEES / "file").glob("*.json"))) if (DONNEES / "file").exists() else 0
    print(json.dumps(etat, indent=2, ensure_ascii=False))
    return 0


def fait_telemetrie(_args) -> int:
    lab = brdp()
    (DONNEES / "journal").mkdir(parents=True, exist_ok=True)

    def rappel(source, objet, brut):
        with (DONNEES / "journal" / f"telemetrie-{dt.date.today():%Y%m%d}.jsonl").open("a") as f:
            f.write(json.dumps({"recu": horodatage(), "source": source, "evenement": objet}) + "\n")
    lab.ecoute_telemetrie(lab.PORT_TELEMETRIE, None, rappel)
    return 0


def fait_alimentation(args) -> int:
    return 0 if alimentation(args.action) else 3


def parseur() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sp = p.add_subparsers(dest="cmd", required=True)
    sp.add_parser("init").set_defaults(f=fait_init)
    for nom, f in (("image", fait_image), ("candidat", fait_candidat), ("deployer", fait_deployer)):
        x = sp.add_parser(nom)
        x.add_argument("commit", nargs="?", default="HEAD")
        x.set_defaults(f=f)
        if nom == "image":
            x.add_argument("--diag", action="store_true",
                           help="jalons visuels d'amorcage (prechargeur, chargeur, noyau) : image de diagnostic")
        if nom == "deployer":
            x.add_argument("--deja-publie", action="store_true",
                           help="deployer le candidat deja publie pour ce commit (sans reconstruire)")
            x.add_argument("--banc-ab-panique", action="store_true",
                           help="candidat VOLONTAIREMENT defaillant (panique a chaque demarrage) : "
                                "succes = retour du chargeur au slot sain (BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1)")
    sp.add_parser("servir").set_defaults(f=fait_servir)
    x = sp.add_parser("qualifier")
    x.add_argument("--commit")
    x.set_defaults(f=fait_qualifier)
    sp.add_parser("retablir").set_defaults(f=fait_retablir)
    x = sp.add_parser("file")
    x.add_argument("action", choices=["ajoute"])
    x.add_argument("commit", nargs="?", default="HEAD")
    x.set_defaults(f=fait_file)
    x = sp.add_parser("travailleur")
    x.add_argument("--une-fois", action="store_true")
    x.set_defaults(f=fait_travailleur)
    sp.add_parser("etat").set_defaults(f=fait_etat)
    x = sp.add_parser("radio", help="piloter Wi-Fi et Bluetooth a distance")
    x.add_argument("action", choices=("etat", "tout") + ACTIONS_RADIO)
    x.set_defaults(f=fait_radio)
    sp.add_parser("telemetrie").set_defaults(f=fait_telemetrie)
    x = sp.add_parser("alimentation")
    x.add_argument("action", choices=["cycle", "couper", "allumer"])
    x.set_defaults(f=fait_alimentation)
    return p


def main(argv=None) -> int:
    args = parseur().parse_args(argv)
    try:
        return args.f(args)
    except Refus as e:
        print(f"BPLAB_REFUS {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
