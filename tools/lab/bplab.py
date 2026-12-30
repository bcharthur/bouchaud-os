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
    bplab.py outils [--version V]     Claude Code : verifie, essaie en VM, signe et PUBLIE ;
                                      le Trigkey le prend seul, actif au redemarrage suivant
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
import contextlib
import datetime as dt
import functools
import hashlib
import hmac
import http.server
import importlib.util
import io
import json
import os
import secrets
import shutil
import socket
import socketserver
import subprocess
import re
import sys
import tarfile
import tempfile
import threading
import time
import urllib.error
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(RACINE / "tools/release"))
from tar_systeme import en_clair  # noqa: E402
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
    # BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : « auto » = la cible annoncee et
    # verifiee (cible.json, tenu par `bplab telemetrie`), puis l'adresse lien
    # local de secours (cable direct). Une adresse ecrite ici reste un
    # forcage de depannage, pas un prerequis.
    "cible": "auto",
    "cible_secours": "169.254.178.21",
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
    if os.name != "nt" and p.stat().st_mode & 0o077:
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


def profil(c: dict) -> str:
    """BOUCHAUD_LAB_NVME_V1 : `lab` (cle USB, disques internes en lecture seule)
    ou `lab-nvme` (systeme installe sur le disque identifie par `nvme_serie`).
    Un jeu de donnees du labo ne sert qu'UN profil."""
    p = c.get("profil", "lab")
    if p not in ("lab", "lab-nvme"):
        raise Refus(f"profil_inconnu {p}")
    note = lit_json(DONNEES / "etat.json", {}).get("profil")
    if note and note != p:
        raise Refus(f"donnees_d_un_autre_profil etat={note} configuration={p} (BOUCHAUD_LAB_DONNEES)")
    return p


def profil_courant() -> str:
    """Le profil de la configuration, `lab` quand il n'y en a pas."""
    return profil(lit_json(CONFIG) or {})


def sources_ota(c: dict) -> list[str]:
    """Les sources gravees dans l'image. Le profil `lab-nvme` a son propre
    canal : une machine installee et la cle USB ne s'echangent jamais de mise a
    jour."""
    s = c["source_ota"]
    sources = [s] if isinstance(s, str) else list(s)
    if c.get("profil", "lab") != "lab-nvme":
        return sources
    suffixe = "/lab"
    if any(not u.rstrip("/").endswith(suffixe) for u in sources):
        raise Refus("source_ota_sans_suffixe_lab")
    return [u.rstrip("/") + "-nvme" for u in sources]


def cle_publique() -> str:
    pub = (CONF / "lab.pub").read_text(encoding="utf-8").strip()
    if pub != fabrique().publique_de(CONF / "lab-ed25519.pem"):
        raise Refus("lab.pub_ne_correspond_pas_a_la_cle_privee")
    return pub


def cle_pq() -> Path | None:
    """BOUCHAUD_POST_QUANTIQUE_V1 : la moitie ML-DSA-65 de la cle du laboratoire.
    Un OpenSSL qui ne la connait pas (< 3.5) n'en cree pas ; une fois creee, le
    noyau installe l'exige."""
    pem = CONF / "lab-mldsa65.pem"
    return pem if pem.exists() else None


def fait_init(_args) -> int:
    CONF.mkdir(parents=True, exist_ok=True)
    os.chmod(CONF, 0o700)
    ancien = os.umask(0o077)
    try:
        pem = CONF / "lab-ed25519.pem"
        if not pem.exists():
            subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(pem)], check=True)
            journal("CLE_LAB_CREEE", pem)
        if not cle_pq() and fabrique().openssl_sait_mldsa():
            subprocess.run(["openssl", "genpkey", "-algorithm", "ML-DSA-65", "-out", str(CONF / "lab-mldsa65.pem")], check=True)
            journal("CLE_LAB_POST_QUANTIQUE_CREEE", cle_pq())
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
    for nom in ("lab-ed25519.pem", "jeton-brdp", "media-guid", "lab.pub", *(["lab-mldsa65.pem"] if cle_pq() else [])):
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


def volumes_rustrover_requis(p: str, env) -> None:
    """Un candidat `lab-nvme` embarque les index des volumes RustRover et Rust
    (BO_RR_INDEX, BO_RR_RUST_INDEX, BO_RR_LOGO), et celui de Claude Code
    (BO_OUTILS_INDEX, `bplab.py outils`) : sans eux le noyau signe n'a ni
    la carte RustRover de Logiciels ni l'atelier. Le contrat des composants ne
    les voit pas ; un build lance sans `volumes.sh` a donc ete qualifie
    PHYSIQUE sans RustRover (16 decembre 2026). BO_LAB_SANS_RUSTROVER=1 le
    permet explicitement."""
    if p != "lab-nvme" or env.get("BO_LAB_SANS_RUSTROVER") == "1":
        return
    manque = [v for v in ("BO_RR_INDEX", "BO_RR_RUST_INDEX", "BO_OUTILS_INDEX", "BO_RR_LOGO")
              if not env.get(v) or not Path(env[v]).expanduser().is_file()]
    if manque:
        raise Refus("contrat_produit perdu:rustrover " + " ".join(f"{v}_absent" for v in manque)
                    + " (charger volumes.sh, ou BO_LAB_SANS_RUSTROVER=1)")


def construit(commit: str, sequence: int, nom: str, diag: bool = False, produit: bool = True) -> Path:
    """Image A/B de profil lab pour `commit`, avec la sequence anti-retour `sequence`.

    `produit` : candidat d'un deploiement PHYSIQUE, soumis au contrat produit
    (`verifie_contrat_produit`) ; le profil minimal y est interdit."""
    if produit and os.environ.get("BO_LAB_MINIMAL") == "1":
        raise Refus("BO_LAB_MINIMAL_interdit_pour_un_deploiement_physique")
    c = config()
    if produit:
        volumes_rustrover_requis(profil(c), os.environ)
    arbre = arbre_a(commit)
    sortie = DONNEES / "constructions" / nom
    if sortie.exists():
        raise Refus(f"construction_deja_presente {sortie}")
    p = profil(c)
    env = dict(os.environ)
    for v in ("BO_MEDIA_AUTORISE", "BO_NVME_SERIE", "BOUCHAUD_NVME_SERIE"):
        env.pop(v, None)
    if p == "lab":
        env["BO_MEDIA_AUTORISE"] = secret("media-guid")
    elif c.get("nvme_serie"):
        env["BO_NVME_SERIE"] = c["nvme_serie"]
    else:
        raise Refus("nvme_serie_absente (lab.json : le numero de serie du disque autorise)")
    note_etat(profil=p)
    env.update({
        "BO_PROFIL": p,
        "BOUCHAUD_CLE_LAB": cle_publique(),
        "BOUCHAUD_DEBUG_TOKEN": secret("jeton-brdp"),
        "BO_OTA_SOURCE": " ".join(sources_ota(c)),
        "BO_SEQUENCE": str(sequence),
        # Un candidat defaillant le dit dans sa version (jamais confondu).
        "BO_VERSION": f"lab-{commit[:12]}-s{sequence}" + (f"-{os.environ['BO_BANC_AB']}" if os.environ.get("BO_BANC_AB") else ""),
        "BO_DIAG_JALONS": "1" if diag else "0",
    })
    env.pop("BOUCHAUD_CLE_PQ", None)
    if cle_pq():
        env["BOUCHAUD_CLE_PQ"] = fabrique().publique_pq_de(cle_pq()).hex()
    # BOUCHAUD_LAB_COMPOSANTS_V1 : le profil COMPLET (Ladybird compris) ne doit
    # pas dependre de l'environnement du shell qui lance la construction.
    # 2d881ebd (s1796747249) a ete construit sans BO_NATIF_LADYBIRD : candidat
    # sain, mais sans navigateur, la ou 0d1be736 l'avait. `ladybird_natif`
    # (lab.json) designe l'artefact ; BO_LAB_MINIMAL=1 demande le profil rapide.
    natif = os.environ.get("BO_NATIF_LADYBIRD") or c.get("ladybird_natif")
    if produit:
        if not natif:
            raise Refus("artefact_ladybird_non_configure (ladybird_natif dans lab.json)")
        verifie_artefact_ladybird(Path(natif).expanduser(), arbre)
    if natif and os.environ.get("BO_LAB_MINIMAL") != "1":
        env["BO_NATIF_LADYBIRD"] = str(Path(natif).expanduser())
        env["BO_LAB_COMPLET"] = "1"
    for v in ("BOUCHAUD_CLE_VERSION_DEV", "BOUCHAUD_CA_BANC_DEV"):
        env.pop(v, None)
    # Firmwares Wi-Fi/Bluetooth : hors depot, declares dans lab.json.
    firmware = os.environ.get("BO_FIRMWARE_WIFI_BT") or c.get("firmware_wifi_bt")
    if firmware:
        chemin = Path(firmware).expanduser()
        if not (chemin / "lib/firmware").is_dir():
            raise Refus(f"firmware_radio_absent {chemin}")
        env["BO_FIRMWARE_WIFI_BT"] = str(chemin)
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
    if ab.get("profil") != p or ab.get("commit") != commit:
        raise Refus("manifest-ab.json_ne_decrit_pas_cette_construction")
    verifie_brdp_embarque(sortie, env["BOUCHAUD_DEBUG_TOKEN"])
    if produit:
        verifie_contrat_produit(sortie, composants_du_dernier_sain_complet())
    return sortie


def verifie_brdp_embarque(construction: Path, jeton: str) -> None:
    """Une image LAB sans le jeton dans son noyau n'a pas de BRDP : une fois
    flashee, elle n'est plus pilotable. Le jeton n'est jamais affiche."""
    noyau = construction / "kernel-slot.elf"
    if not noyau.is_file() or jeton.encode() not in noyau.read_bytes():
        raise Refus(f"image_sans_brdp jeton_absent_de {noyau}")


# ---------------------------------------------------------------------------
# BOUCHAUD_LAB_CONTRAT_PRODUIT_V1 -- ce qu'un deploiement PHYSIQUE doit livrer.
#
# `dernier_sain` dit la sante TECHNIQUE (demarre, sante confirmee, qualifie) ;
# `dernier_sain_complet` y ajoute le produit (Ladybird, Cranelift, bureau).
# 2d881ebd a ete qualifie sans navigateur : comparer au seul `dernier_sain`
# aurait accepte le candidat suivant sans navigateur. Tout manque est un REFUS :
# reference absente, artefact invalide, fichier absent de l'image construite.

COMPOSANTS_OBLIGATOIRES = {"ladybird": "present", "composited": "present"}
SERVICES_OBLIGATOIRES = ("serviced", "healthd", "updated", "logd", "ota", "graphismed")
# Executables reels (fichier, ou lien physique vers un fichier), non vides, 0755.
EXECUTABLES_OBLIGATOIRES = (
    "bin/serviced", "bin/healthd", "bin/updated", "bin/logd", "bin/bo-ota", "bin/graphismed", "bin/composited",
    "bo-navigateur",
    "usr/libexec/ladybird/BouchaudBrowserHost", "usr/libexec/ladybird/BouchaudServices",
    "usr/libexec/ladybird/Compositor", "usr/libexec/ladybird/ImageDecoder",
    "usr/libexec/ladybird/RequestServer", "usr/libexec/ladybird/WebContent",
    "usr/libexec/ladybird/WebWorker", "usr/libexec/ladybird/webcontent-bootstrap",
    "usr/libexec/ladybird/cranelift-compiler",
)
DONNEES_OBLIGATOIRES = (
    "etc/bouchaud/composants", "etc/bouchaud/version", "etc/bouchaud/ladybird-provenance",
    "etc/ssl/certs/ca-certificates.crt", "usr/share/ladybird/fontconfig/fonts.conf",
)
ARTEFACT_OBLIGATOIRE = ("BouchaudBrowserHost", "WebContent", "RequestServer", "ImageDecoder",
                        "WebWorker", "Compositor", "BouchaudServices", "webcontent-bootstrap",
                        "cranelift-compiler")


def verifie_artefact_ladybird(dossier: Path, arbre: Path) -> dict:
    """L'artefact natif : manifeste lisible, fichiers obligatoires presents a la
    taille et a l'empreinte annoncees, amont = SHA epingle de l'arbre construit."""
    m = lit_json(dossier / "BOUCHAUD_ARTIFACT_MANIFEST.json")
    if not isinstance(m, dict) or m.get("kind") != "bouchaud-ladybird-native-browser":
        raise Refus(f"artefact_ladybird_invalide manifeste_absent_ou_inattendu {dossier}")
    fichiers = {f.get("path"): f for f in m.get("files", []) if isinstance(f, dict)}
    manquants = [n for n in ARTEFACT_OBLIGATOIRE if n not in fichiers]
    if manquants:
        raise Refus("artefact_ladybird_invalide fichiers_absents_du_manifeste " + ",".join(manquants))
    for nom, f in fichiers.items():
        chemin = dossier / str(nom)
        if not chemin.is_file() or chemin.stat().st_size != f.get("bytes"):
            raise Refus(f"artefact_ladybird_invalide taille {nom}")
        h = hashlib.sha256()
        with chemin.open("rb") as flux:
            for bloc in iter(lambda: flux.read(1 << 20), b""):
                h.update(bloc)
        if h.hexdigest() != f.get("sha256"):
            raise Refus(f"artefact_ladybird_invalide empreinte {nom}")
    epingle = sha_ladybird_epingle(arbre)
    amont = (m.get("ladybird_upstream") or {}).get("sha")
    if not epingle or amont != epingle:
        raise Refus(f"artefact_ladybird_invalide amont={amont} epingle={epingle}")
    return m


def sha_ladybird_epingle(arbre: Path) -> str:
    f = arbre / "third_party/UPSTREAM.md"
    if not f.is_file():
        return ""
    l = re.search(r"^\s+sha\s+([0-9a-f]{40})", f.read_text(), re.M)
    return l.group(1) if l else ""


def composants(construction: Path) -> dict:
    """`composants.txt` d'une construction (`cle=valeur`), {} s'il manque."""
    f = construction / "composants.txt"
    if not f.is_file():
        return {}
    return dict(l.split("=", 1) for l in f.read_text().splitlines() if "=" in l)


def composants_du_dernier_sain_complet() -> dict:
    """La reference produit. Absente ou illisible : REFUS (jamais {})."""
    sain = lit_json(DONNEES / "etat.json", {}).get("dernier_sain_complet") or {}
    if not sain.get("sequence") or not sain.get("commit"):
        raise Refus("reference_produit_absente dernier_sain_complet non defini")
    ref = composants(DONNEES / "constructions" / f"s{sain['sequence']}-{sain['commit'][:12]}")
    if not ref:
        raise Refus(f"reference_produit_illisible composants de {sain['commit'][:12]} s{sain['sequence']}")
    return ref


def composants_perdus(candidat: dict, sain: dict) -> list[str]:
    """Les composants `present` de la reference que le candidat n'a plus."""
    return sorted(k for k, v in sain.items() if v == "present" and candidat.get(k) != "present")


def contenu_ramdisk(construction: Path) -> tuple[dict, bytes]:
    """Le ramdisk REELLEMENT embarque : celui de `slot-a`, exige octet pour octet
    dans `system-slot.img` (l'image publiee), puis ses membres."""
    brut = (construction / "slot-a" / "ramdisk").read_bytes()
    with (construction / "system-slot.img").open("rb") as f:
        import mmap
        image = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        i = image.find(brut[:65536])
        if i < 0 or image[i:i + len(brut)] != brut:
            raise Refus("contrat_produit ramdisk_absent_de_system-slot.img")
    donnees = en_clair(brut)
    with tarfile.open(fileobj=io.BytesIO(donnees)) as t:
        membres = {m.name: m for m in t.getmembers()}
        composants_image = t.extractfile(membres["etc/bouchaud/composants"]).read().decode() \
            if "etc/bouchaud/composants" in membres and membres["etc/bouchaud/composants"].isfile() else ""
    return membres, composants_image.encode()


def verifie_contrat_produit(construction: Path, reference: dict) -> None:
    """Refuse toute construction qui ne livre pas le produit complet."""
    declares = composants(construction)
    fautes = [f"{k}!={v}" for k, v in COMPOSANTS_OBLIGATOIRES.items() if declares.get(k) != v]
    services = set(declares.get("services", "").split(","))
    fautes += [f"service:{s}" for s in SERVICES_OBLIGATOIRES if s not in services]
    fautes += [f"perdu:{k}" for k in composants_perdus(declares, reference)]
    try:
        membres, composants_image = contenu_ramdisk(construction)
    except (OSError, ValueError, KeyError, tarfile.TarError) as e:
        raise Refus(f"contrat_produit image_illisible {e}")
    if composants_image.decode().strip() != (construction / "composants.txt").read_text().strip():
        fautes.append("composants.txt!=etc/bouchaud/composants")
    for n in EXECUTABLES_OBLIGATOIRES:
        m = membres.get(n)
        cible = membres.get(m.linkname) if m is not None and m.islnk() else m
        if cible is None or not cible.isfile() or cible.size == 0 or not (m.mode & 0o111):
            fautes.append(f"executable:{n}")
    for n in DONNEES_OBLIGATOIRES:
        m = membres.get(n)
        if m is None or not m.isfile() or m.size == 0:
            fautes.append(f"fichier:{n}")
    if not any(n.startswith("usr/share/ladybird/fonts/") and m.isfile() and m.size for n, m in membres.items()):
        fautes.append("fichier:usr/share/ladybird/fonts/*")
    if fautes:
        raise Refus("contrat_produit_non_satisfait " + " ".join(fautes))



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
    sortie = construit(commit, seq, f"image-s{seq}-{commit[:12]}{'-diag' if diag else ''}", diag=diag,
                       produit=os.environ.get("BO_LAB_MINIMAL") != "1")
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
    nom = profil_courant()
    tmp = canal / f".{nom}.tmp"
    if tmp.is_symlink() or tmp.exists():
        tmp.unlink()
    # Chemins resolus : le dossier du canal peut etre un lien vers celui que le
    # miroir sert deja.
    tmp.symlink_to(os.path.relpath(release.resolve(), canal.resolve()))
    os.replace(tmp, canal / nom)


def sert_dernier_sain() -> str:
    """Remet le canal lab sur la release du dernier systeme QUALIFIE.

    Un candidat ne reste en ligne que le temps d'un deploiement SURVEILLE :
    l'agent OTA de la cible verifie seul (retour du reseau, puis toutes les
    6 h) et installerait tout manifeste de sequence superieure, sans que
    personne ne le qualifie. La release du dernier sain porte une sequence
    deja atteinte par la cible : `Decision::AJour`, aucune installation."""
    sain = lit_json(DONNEES / "etat.json", {}).get("dernier_sain") or {}
    release = DONNEES / "releases" / str(sain.get("sequence", ""))
    if not sain.get("sequence") or not (release / "manifest").is_file():
        journal("CANAL_SANS_DERNIER_SAIN : canal laisse en l'etat")
        return "INCHANGE"
    publie(release)
    journal("CANAL_DERNIER_SAIN", f"{str(sain.get('commit'))[:12]} sequence={sain['sequence']}")
    return "DERNIER_SAIN"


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
                        *(["--cle-pq", str(cle_pq())] if cle_pq() else []),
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


def verifie_candidat_deja_publie(candidat: dict) -> None:
    """Un candidat publie plus tot (eventuellement par un outil anterieur au
    contrat produit) repasse le contrat, et le canal sert bien CETTE sequence."""
    seq, commit = candidat.get("sequence"), candidat.get("commit") or ""
    servi = dict(l.split("=", 1) for l in (DONNEES / "canal" / profil_courant() / "manifest").read_text().splitlines() if "=" in l)
    if str(servi.get("sequence")) != str(seq):
        raise Refus(f"canal_sert_une_autre_sequence servie={servi.get('sequence')} candidat={seq}")
    verifie_contrat_produit(DONNEES / "constructions" / f"s{seq}-{commit[:12]}", composants_du_dernier_sain_complet())


def fait_candidat(args) -> int:
    fait_candidat_commit(resout_commit(args.commit))
    return 0


def fait_outils(args) -> int:
    """BOUCHAUD_VOLUME_OUTILS_V1 : une version officielle de Claude Code, sans
    refaire l'image. Rien n'est publie si la provenance, l'essai en VM ou la
    signature echoue ; l'index n'apparait qu'une fois tous ses blocs en place."""
    sys.path.insert(0, str(RACINE / "tools/paquets"))
    from volume_rustrover import construit_outils
    travail = DONNEES / "outils"
    travail.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=travail) as d:
        stage = Path(d) / "stage"
        (stage / "usr/bin").mkdir(parents=True)
        for commande in ([sys.executable, str(RACINE / "tools/paquets/claude_officiel.py"), str(stage), "--version", args.version],
                         ["musl-gcc", "-static-pie", "-fPIE", "-O2", "-Wall", "-Wextra", "-Werror",
                          str(RACINE / "tools/userland/claude.c"), "-o", str(stage / "usr/bin/claude")]):
            if subprocess.run(commande).returncode:
                raise Refus("preparation_refusee " + Path(commande[1]).name)
        version = json.loads((stage / "usr/lib/claude-code/manifest.json").read_text())["version"]
        if args.sans_essai:
            journal("OUTILS_ESSAI", version, "NOT_RUN (--sans-essai)")
        else:
            if args.base is None:
                raise Refus("base_absente : --base STAGE (musl, bash, git, rg) ou --sans-essai")
            banc = Path(d) / "banc"
            shutil.copytree(args.base, banc, ignore=shutil.ignore_patterns("claude", "claude-code"))
            shutil.copytree(stage, banc, dirs_exist_ok=True)
            if subprocess.run([str(RACINE / "tools/ci/run_claude_natif.sh"), str(banc), version, str(Path(d) / "essai")],
                              cwd=RACINE).returncode:
                raise Refus(f"essai_en_vm_refuse {version} : rien n'est publie")
        if args.complement:
            # Les outils du terminal (prepare_outils_terminal.sh).
            shutil.copytree(args.complement, stage, dirs_exist_ok=True)
        sequence = int(time.time())
        index = travail / f"claude-{version}-{sequence}.index"
        rr = DONNEES / "canal" / "rr"
        construit_outils(stage, rr, index, CONF / "lab-ed25519.pem", sequence)
    if args.sans_publier:
        journal("OUTILS_PRETS", version, f"BO_OUTILS_INDEX={index}")
        return 0
    tmp = rr / ".outils.index.tmp"
    shutil.copy(index, tmp)
    os.replace(tmp, rr / "outils.index")
    journal("OUTILS_PUBLIES", version, f"sequence={sequence} index={index}")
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

# ---------------------------------------------------------------------------
# BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : trouver le Trigkey, et s'assurer que c'est
# lui. Les fonctions marquees PURE sont testees (tools/lab/test_bplab.py).
# ---------------------------------------------------------------------------

PISTE = DONNEES / "cible.json"
#: Une annonce plus vieille ne designe plus une adresse fiable.
FRAICHEUR_PISTE_S = 120


def verifie_annonce(objet: dict, jeton: str) -> dict | None:
    """PURE. L'annonce signee du Trigkey, ou None si elle n'est pas prouvee.

    `canon` = annonce|id|ip_bail|ip_lab|brdp|build|boot|t_ms ;
    `preuve` = HMAC-SHA256(jeton, canon). Un faux Trigkey ne connait pas le
    jeton : il ne peut ni forger ni modifier une annonce. Le rejeu d'une
    annonce authentique est borne par `t_ms`/`boot` (voir `accepte_piste`)."""
    canon, preuve = objet.get("canon"), objet.get("preuve")
    if objet.get("bouchaud_annonce") != 1 or not isinstance(canon, str) or not isinstance(preuve, str):
        return None
    attendu = hmac.new(jeton.encode(), canon.encode(), hashlib.sha256).hexdigest()
    if not hmac.compare_digest(attendu, preuve.lower()):
        return None
    champs = canon.split("|")
    if len(champs) != 8 or champs[0] != "annonce":
        return None
    try:
        return {"id": champs[1], "ip_bail": champs[2], "ip_lab": champs[3], "brdp": int(champs[4]),
                "build": champs[5], "boot": int(champs[6]), "t_ms": int(champs[7])}
    except ValueError:
        return None


def accepte_piste(ancienne: dict | None, nouvelle: dict) -> bool:
    """PURE. Une annonce verifiee remplace la piste sauf si c'est un REJEU :
    meme demarrage et horodatage noyau qui n'avance pas."""
    if not ancienne:
        return True
    if ancienne.get("id") and ancienne.get("id") != nouvelle.get("id"):
        # Une autre machine qui connait le jeton : refuse, jamais de bascule
        # silencieuse d'identite.
        return False
    return not (ancienne.get("boot") == nouvelle.get("boot") and nouvelle.get("t_ms", 0) <= ancienne.get("t_ms", 0))


def adresses_candidates(c: dict, piste: dict | None, maintenant: float) -> list[tuple[str, str]]:
    """PURE. Les adresses a essayer, dans l'ordre, avec leur origine."""
    if c.get("cible") not in (None, "", "auto"):
        return [(c["cible"], "lab.json")]
    rendu: list[tuple[str, str]] = []
    if piste and maintenant - piste.get("vu_epoch", 0) <= FRAICHEUR_PISTE_S:
        for cle in ("ip_bail", "ip_lab"):
            ip = piste.get(cle, "")
            if ip and ip != "0.0.0.0" and (ip, "annonce") not in rendu:
                rendu.append((ip, "annonce"))
    secours = c.get("cible_secours")
    if secours and all(secours != a for a, _ in rendu):
        rendu.append((secours, "secours-lien-local"))
    return rendu


def preuve_identite_valide(reponse: dict, nonce_hex: str, jeton: str) -> bool:
    """PURE. `lab prouve` : HMAC(jeton, prouve|nonce|id|build)."""
    texte = f"prouve|{nonce_hex}|{reponse.get('id', '')}|{reponse.get('build', '')}"
    attendu = hmac.new(jeton.encode(), texte.encode(), hashlib.sha256).hexdigest()
    return isinstance(reponse.get("preuve"), str) and hmac.compare_digest(attendu, reponse["preuve"].lower())


class CibleIntrouvable(Exception):
    def __init__(self, message: str, echecs: list | None = None):
        super().__init__(message)
        #: [(adresse, origine, classe)] : de quoi distinguer les pannes.
        self.echecs = echecs or []


def classe_echec(exc: BaseException, lab) -> str:
    """PURE (sauf types). La nature d'un echec de connexion BRDP."""
    if isinstance(exc, CibleIntrouvable):
        return "identite_non_prouvee"
    if isinstance(exc, lab.ErreurAuth):
        return "auth_refusee"
    if isinstance(exc, lab.ErreurProtocole):
        return "protocole"
    if isinstance(exc, ConnectionRefusedError):
        return "port_ferme"
    if isinstance(exc, (socket.timeout, TimeoutError)):
        return "delai"
    if isinstance(exc, OSError) and exc.errno in (101, 51):  # ENETUNREACH : CE PC n'a pas de route
        return "pas_de_route"
    if isinstance(exc, OSError) and exc.errno in (113, 65):  # EHOSTUNREACH : la cible ne repond pas a l'ARP
        return "hote_muet"
    return "autre"


#: Les etats distingues par `diagnostique` (aucun « gel » par defaut).
ETATS_RESEAU = {
    "JOIGNABLE": "BRDP authentifie et identite prouvee",
    "PC_SANS_RESEAU": "ce PC n'a aucune route vers la cible (Wi-Fi/Ethernet coupe ?)",
    "COLLECTEUR_ARRETE": "le collecteur (bplab telemetrie) ne tourne pas : rien ne permet de distinguer",
    "JAMAIS_ANNONCE": "aucune annonce recue : Trigkey eteint, ailleurs, ou image sans annonce",
    "ANNONCE_RECENTE_BRDP_MUET": "le noyau annonce (vivant) mais BRDP ne repond pas : PAS un gel",
    "BRDP_OCCUPE": "BRDP ne sert qu'UNE session, et un processus de ce PC la tient (voir `detenteurs`) : ni panne, ni image en cause",
    "AUTH_REFUSEE": "jeton different (image d'un autre labo ?)",
    "IDENTITE_NON_PROUVEE": "une machine repond a l'adresse mais ne prouve pas l'identite",
    "ANNONCES_TUES": "plus aucune annonce depuis plus de 60 s alors que le collecteur tourne : arret, redemarrage ou gel",
}


def sessions_etablies(table: str, adresse: str, port: int) -> set[str]:
    """PURE. Les inodes des connexions ETABLIES vers `adresse:port` dans un
    `/proc/net/tcp` (adresses en hexadecimal petit-boutiste)."""
    distant = f"{socket.inet_aton(adresse)[::-1].hex().upper()}:{port:04X}"
    champs = (ligne.split() for ligne in table.splitlines()[1:])
    return {c[9] for c in champs if len(c) > 9 and c[2] == distant and c[3] == "01"}


def detenteurs_brdp(adresses: list[str], port: int) -> list[dict]:
    """Qui, sur CE PC, tient deja une session BRDP vers ces adresses.

    Le serveur n'a qu'une chaussette : pendant une session, plus rien
    n'ecoute et toute autre connexion est REFUSEE (RST), exactement comme si
    le service etait absent. Linux seulement ; ailleurs, liste vide."""
    try:
        table = Path("/proc/net/tcp").read_text()
    except OSError:
        return []
    inodes = set()
    for a in adresses:
        try:
            inodes |= sessions_etablies(table, a, port)
        except OSError:  # pas une adresse IPv4
            continue
    vus = {}
    for fd in Path("/proc").glob("[0-9]*/fd/*") if inodes else ():
        try:
            lien = os.readlink(fd)
            if lien.startswith("socket:[") and lien[8:-1] in inodes:
                proc = fd.parents[1]
                # Le programme et son script, pas les arguments : `--token` y passe.
                argv = (proc / "cmdline").read_bytes().decode(errors="replace").split("\0")
                vus[int(proc.name)] = " ".join(argv[:2]).strip()
        except OSError:  # processus fini, ou d'un autre utilisateur
            continue
    return [{"pid": p, "commande": c} for p, c in sorted(vus.items())]


def diagnostique(piste: dict | None, maintenant: float, echecs: list, collecteur_actif: bool,
                 detenteurs: list | None = None) -> str:
    """PURE. Un etat de ETATS_RESEAU, a partir de ce qu'on SAIT.

    Le « gel » n'est plus deduit d'un silence BRDP : un noyau qui annonce
    est vivant, quoi que dise BRDP."""
    classes = {c for _, _, c in echecs}
    if not echecs:
        return "JOIGNABLE"
    if "auth_refusee" in classes:
        return "AUTH_REFUSEE"
    if "identite_non_prouvee" in classes:
        return "IDENTITE_NON_PROUVEE"
    if "port_ferme" in classes and detenteurs:
        return "BRDP_OCCUPE"
    age = maintenant - piste.get("vu_epoch", 0) if piste else None
    if age is not None and age <= 60:
        return "ANNONCE_RECENTE_BRDP_MUET"
    if classes == {"pas_de_route"}:
        return "PC_SANS_RESEAU"
    if not collecteur_actif:
        return "COLLECTEUR_ARRETE"
    if piste is None:
        return "JAMAIS_ANNONCE"
    return "ANNONCES_TUES"


COLLECTEUR = DONNEES / "collecteur.pid"


def collecteur_actif() -> bool:
    try:
        pid = int(COLLECTEUR.read_text().strip())
        os.kill(pid, 0)
        return True
    except (OSError, ValueError):
        return False


@contextlib.contextmanager
def client_brdp(delai: float | None = None):
    """Une session BRDP AUTHENTIFIEE avec le Trigkey, ou CibleIntrouvable.

    Chaque connexion est authentifiee (nonce + HMAC) ; une cible trouvee par
    annonce doit en plus PROUVER son identite (`lab prouve`) : une adresse
    usurpee qui accepterait n'importe quel hello est refusee. Le lien local
    de secours (cable direct) tolere une image anterieure sans `lab prouve`."""
    c = config()
    lab = brdp()
    jeton = secret("jeton-brdp")
    delai = float(c["delais"]["brdp_s"]) if delai is None else delai
    erreurs, echecs = [], []
    for adresse, origine in adresses_candidates(c, lit_json(PISTE), time.time()):
        try:
            # `source_ip` ne sert qu'au lien local (WSL choisirait sinon une
            # autre adresse de la meme carte) ; vers le LAN, le systeme choisit.
            client = lab.ClientBrdp(adresse, jeton, port=int(c["port_brdp"]), delai=delai,
                                    source_ip=c.get("source_ip") if adresse.startswith("169.254.") else None)
            client.__enter__()
        except (lab.ErreurLab, OSError) as e:
            erreurs.append(f"{adresse}({origine}): {e}")
            echecs.append((adresse, origine, classe_echec(e, lab)))
            continue
        try:
            nonce = os.urandom(32).hex()
            prouvee = False
            try:
                prouvee = preuve_identite_valide(client.commande("lab-prouve", nonce), nonce, jeton)
            except lab.ErreurCommande:
                # Image anterieure a la preuve : admise seulement la ou
                # l'operateur l'a designee (lab.json) ou en cable direct.
                prouvee = origine in ("secours-lien-local", "lab.json")
            if not prouvee:
                erreurs.append(f"{adresse}({origine}): identite non prouvee (cible usurpee ?)")
                echecs.append((adresse, origine, "identite_non_prouvee"))
                continue
            yield client
            return
        finally:
            client.__exit__(None, None, None)
    raise CibleIntrouvable("aucune cible joignable : " + " ; ".join(erreurs or ["aucune adresse candidate"]),
                           echecs)


def adresse_vers(cible: str) -> str:
    """L'adresse de CE PC sur la route vers `cible` (Wi-Fi, Ethernet... : le
    noyau de l'hote choisit). Aucun paquet n'est envoye (UDP connect)."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect((cible, 9))
        return s.getsockname()[0]


def url_miroir(adresse_pc: str, port: int, canal: str = "lab") -> str:
    """PURE. Le miroir de CE PC tel que le Trigkey le joint, sur le canal de
    SON profil."""
    return f"http://{adresse_pc}:{port}/{canal}"


def demande_ota() -> None:
    """Pousse au Trigkey l'adresse ACTUELLE du miroir (le PC change d'adresse
    entre Wi-Fi, Ethernet, cable direct), puis demande la verification.
    La source ne decide de rien : signature, materiel et anti-retour
    restent verifies par l'image. Une image anterieure (ota-source inconnue)
    garde ses sources gravees."""
    lab = brdp()
    try:
        with client_brdp() as client:
            url = url_miroir(adresse_vers(client.hote), int(config()["ecoute"][1]), profil(config()))
            try:
                client.commande("ota-source", url)
                journal("OTA_SOURCE_POUSSEE", url)
            except lab.ErreurCommande as e:
                journal("OTA_SOURCE_NON_POUSSEE", str(e), "(image anterieure : sources gravees)")
            client.commande("ota-verifier")
    except (lab.ErreurLab, OSError, CibleIntrouvable) as e:
        journal("BRDP_INJOIGNABLE", str(e)[:200])


def interroge(*commandes: str) -> dict:
    """Une session BRDP, les commandes demandees ; {} si la cible ne repond pas."""
    lab = brdp()
    try:
        with client_brdp() as client:
            return {nom: client.commande(nom) for nom in commandes}
    except (lab.ErreurLab, OSError, CibleIntrouvable) as e:
        journal("BRDP_INJOIGNABLE", str(e)[:200])
        return {}


def capture(dossier: Path, avec_serie: bool = True) -> dict:
    """Instantane complet de la cible dans `dossier` (rien n'est deduit)."""
    dossier.mkdir(parents=True, exist_ok=True)
    vu = interroge("update-status", "status", "services", "memory", "net", "rtl8168", "blackbox", "audit")
    ecrit_json(dossier / "brdp.json", vu)
    if avec_serie and vu:
        lab = brdp()
        try:
            with client_brdp(30.0) as client:
                lab.capture_serial_snapshot(client, dossier / "serie.log", 512 * 1024)
        except (lab.ErreurLab, OSError, CibleIntrouvable) as e:
            (dossier / "serie.erreur").write_text(str(e) + "\n")
    return vu


def lit_serie(dossier: Path) -> str:
    p = dossier / "serie.log"
    return p.read_text(errors="replace") if p.is_file() else ""


# ---------------------------------------------------------------------------
# Jugement : PUR (teste par tools/lab/test_bplab.py)
# ---------------------------------------------------------------------------

# `Raison::texte` de system/update-core/src/passage.rs.
RAISONS_DE_REPLI = ("rollback_candidat_epuise", "rollback_non_persiste", "persistance_essai_impossible_repli_actif")


def juge_bascule(avant: dict, apres: dict, candidat_commit: str) -> str:
    """Que s'est-il passe entre deux `update status` ? Rien n'est suppose.

    INJOIGNABLE   aucune reponse apres l'attente
    NON_INSTALLE  meme demarrage : l'agent n'a rien installe (refus, reseau...)
    RECOVERY      le chargeur a demarre RECOVERY
    ROLLBACK      nouveau demarrage, mais pas sur le candidat (retour A/B) :
                  autre SHA, ou le chargeur dit lui-meme avoir renonce au
                  candidat (le seul indice si les deux ont le meme SHA)
    SANS_SANTE    le candidat tourne mais n'a pas confirme sa sante
    CANDIDAT_SAIN le candidat tourne et sa sante est confirmee
    """
    if not apres:
        return "INJOIGNABLE"
    if avant and apres.get("boot_id") == avant.get("boot_id"):
        return "NON_INSTALLE"
    if apres.get("recovery"):
        return "RECOVERY"
    if apres.get("boot_reason") in RAISONS_DE_REPLI:
        return "ROLLBACK"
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
    sr = s2 if "rx_rendus_tour2" in s2 else s
    sortie = [
        c("sha_demarre", (candidat_commit.startswith(u["build_commit"]) and len(u["build_commit"]) >= 7)
          if u.get("build_commit") else None, u.get("build_commit")),
        c("sante_services_critiques", u.get("health_confirmed") if u else None, u.get("health_confirmed")),
        c("auditeur_noyau_sain", s.get("audit", {}).get("sain") if s else None,
          {"sain": s.get("audit", {}).get("sain"), "dernier_verdict": vu.get("audit", {}).get("dernier")}),
        c("aucune_mort_de_service", (s.get("service_deaths") == 0) if "service_deaths" in s else None,
          {k: s.get(k) for k in ("service_deaths", "process_abnormal_exits", "service_restart_failures")}),
        # Le second tour d'anneau se prouve sur le DERNIER releve : juste apres
        # le demarrage, un reseau calme (LAN domestique) n'a pas encore rempli
        # les 64 descripteurs. Meme exigence : au moins une trame rendue au
        # second tour, sinon FAIL.
        c("reseau_rtl8168_second_tour", (int(sr.get("rx_rendus_tour2", 0)) > 0) if sr else None,
          {"releve": "t1" if sr is s2 else "t0", "rx_packets": sr.get("rx_packets"),
           "rx_rendus_tour2": sr.get("rx_rendus_tour2")} if sr else None),
        c("memoire_releve", bool(mem) if vu else None,
          {k: v for k, v in mem.items() if k not in ("ok", "cmd")} if mem else None),
        c("journal_sans_panique", (not any(p in serie for p in SIGNES_DE_PANIQUE)) if serie else None,
          f"{len(serie)} octets" if serie else None),
        c("stabilite_meme_demarrage",
          (u2.get("boot_id") == u.get("boot_id") and int(s2.get("t_ns", 0)) > int(s.get("t_ns", 0)))
          if (u and u2) else None,
          {"boot_id": [u.get("boot_id"), u2.get("boot_id")], "t_ns": [s.get("t_ns"), s2.get("t_ns")]}),
    ]
    # BOUCHAUD_HORLOGE_MURALE_OBSERVABLE_V1 : une cible qui publie son heure
    # murale (`mural_s`) la voit comparee a celle du PC. Les builds anterieurs
    # ne la publient pas : le controle n'existe pas pour eux (jamais PASS).
    if "mural_s" in u:
        ecart = int(u["mural_s"]) - int(time.time())
        sortie.append(c("horloge_murale", abs(ecart) <= ECART_HORLOGE_MAX_S,
                        {"mural_s": u["mural_s"], "ecart_s": ecart}))
    return sortie


# Au-dela, l'historique OTA, les certificats TLS et l'affichage sont faux.
ECART_HORLOGE_MAX_S = 300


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
            etat_reseau = diagnostique(lit_json(PISTE), time.time(), [("?", "?", "delai")], collecteur_actif())
            if etat_reseau == "ANNONCE_RECENTE_BRDP_MUET":
                # BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : le noyau vit (il annonce).
                # Couper l'alimentation d'une machine vivante serait faux.
                silence_depuis = time.monotonic()
            elif time.monotonic() - silence_depuis > d["gel_s"] and cycles < 3:
                # Gel complet ou redemarrage bloque : seul un mecanisme externe
                # peut agir. Chaque essai consomme une tentative du chargeur,
                # donc apres 3, il revient seul au slot sain.
                journal("GEL_PRESUME silence_s=%d etat_reseau=%s" % (time.monotonic() - silence_depuis, etat_reseau))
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
        # Joignable AVANT de construire ou de publier : un candidat publie pour
        # une cible muette s'installerait plus tard, sans surveillance.
        avant = {}
        for essai in range(3):
            avant = interroge("update-status").get("update-status", {})
            if avant:
                break
            time.sleep(10)
        rapport["avant"] = avant
        if not avant:
            rapport["bascule"] = "INJOIGNABLE_AVANT"
            journal("CIBLE_INJOIGNABLE : rien n'est publie")
            return rapport
        if deja_publie:
            # Construit et publie plus tot (ex. hors de l'espace de noms isole de
            # la repetition QEMU) : il doit etre CE commit, et etre en ligne.
            candidat = lit_json(DONNEES / "etat.json", {}).get("candidat") or {}
            if candidat.get("commit") != commit or not (DONNEES / "canal" / profil_courant() / "manifest").is_file():
                raise Refus("aucun_candidat_publie_pour_ce_commit")
            verifie_candidat_deja_publie(candidat)
        else:
            candidat = fait_candidat_commit(commit)
        rapport["candidat"] = candidat
        demande_ota()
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
                sain = {"commit": commit, "sequence": candidat["sequence"], "qualifie": horodatage()}
                # Un candidat physique a satisfait le contrat produit a sa
                # construction (`construit(produit=True)`) : il est aussi complet.
                note_etat(dernier_sain=sain, dernier_sain_complet=sain)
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
        # Hors d'un candidat QUALIFIE (ou d'un retablissement, qui republie
        # lui-meme le dernier sain), rien d'experimental ne reste en ligne.
        if rapport.get("qualification") != "QUALIFIE_PHYSIQUE" and "retablissement" not in rapport:
            rapport["canal"] = sert_dernier_sain()
        rapport["fin"] = horodatage()
        ecrit_json(run / "rapport.json", rapport)
        note_etat(dernier_run={k: rapport.get(k) for k in ("commit", "bascule", "qualification", "refus", "run")})


def retablit() -> dict:
    """Le retour au dernier systeme QUALIFIE, compatible avec l'anti-retour :
    on ne redescend jamais de sequence, on republie son commit sous une
    sequence neuve. (Un candidat qui n'a pas confirme sa sante est deja
    retire par le chargeur A/B seul.)"""
    etat = lit_json(DONNEES / "etat.json", {})
    # Le retour vise le dernier systeme COMPLET : republier un sain technique
    # sans navigateur ne retablit pas le produit.
    sain = etat.get("dernier_sain_complet") or etat.get("dernier_sain")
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
                 "wifi-trafic", "bt-demarre", "bt-scan", "bt-diag",
                 "wifi-internet", "ethernet-internet", "wifi-coupe")
# `tout` s'arrete avant la bascule : elle change la voie d'Internet 15 minutes.
ACTIONS_TOUT = ACTIONS_RADIO[:8]


def identifiants_wifi() -> tuple[str, str] | None:
    """`wifi.json` ({"ssid": ..., "mot_de_passe": ...}, 0600), hors depot."""
    if not (CONF / "wifi.json").is_file():
        return None
    try:
        d = json.loads(secret("wifi.json"))
        return d["ssid"], d["mot_de_passe"]
    except (ValueError, KeyError):
        raise Refus(f"wifi.json_illisible {CONF / 'wifi.json'}") from None


def action_radio(nom: str, delai_s: float = 120.0) -> dict:
    """Lance une action et rend le `radio status` qui la conclut (attente bornee)."""
    n = ACTIONS_RADIO.index(nom) + 1
    with client_brdp() as client:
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
            with client_brdp() as client:
                etat = client.commande("radio-status")
        except (brdp().ErreurLab, OSError, CibleIntrouvable):
            continue
        if etat["terminees"] > avant and etat.get("action") == n:
            return {"nom": nom, "verdict": "PASS" if etat["reussie"] else "FAIL", "rapport": etat.get("rapport", "")}
    return {"nom": nom, "verdict": "FAIL", "rapport": f"pas de conclusion en {delai_s:.0f} s"}


def fait_radio(args) -> int:
    try:
        with client_brdp() as client:
            etat = client.commande("radio-status")
    except (brdp().ErreurLab, OSError, CibleIntrouvable) as e:
        raise Refus(f"cible_injoignable {e}") from None
    etat.pop("rapport", None)
    print(json.dumps(etat, ensure_ascii=False))
    if args.action == "etat":
        return 0
    noms = ACTIONS_TOUT if args.action == "tout" else (args.action,)
    resultats = []
    for nom in noms:
        # Sans connexion, l'essai de trafic ne mesurerait rien.
        if nom == "wifi-trafic" and any(r["nom"] == "wifi-connecte" and r["verdict"] != "PASS" for r in resultats):
            r = {"nom": nom, "verdict": "NOT_RUN", "rapport": "wifi non connecte"}
        else:
            try:
                r = action_radio(nom)
            except (brdp().ErreurLab, OSError, CibleIntrouvable) as e:
                r = {"nom": nom, "verdict": "FAIL", "rapport": f"BRDP : {e}"}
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
    etat["reseau"] = etat_reseau_courant()
    print(json.dumps(etat, indent=2, ensure_ascii=False))
    return 0


def etat_reseau_courant() -> dict:
    """Ce que l'on sait MAINTENANT du chemin vers le Trigkey."""
    piste = lit_json(PISTE)
    lab = brdp()
    rendu = {"piste": piste, "collecteur": collecteur_actif()}
    try:
        with client_brdp() as client:
            rendu["adresse"] = client.hote
            u = client.commande("update-status")
            rendu["build"] = u.get("build_commit") or u.get("commit")
            echecs = []
    except CibleIntrouvable as e:
        echecs = e.echecs or [("?", "?", "autre")]
        rendu["echecs"] = echecs
    except (lab.ErreurLab, OSError) as e:
        echecs = [("?", "?", classe_echec(e, lab))]
        rendu["echecs"] = echecs
    refusees = [a for a, _, classe in echecs if classe == "port_ferme"]
    detenteurs = detenteurs_brdp(refusees, int(config()["port_brdp"])) if refusees else []
    if detenteurs:
        rendu["detenteurs"] = detenteurs
    rendu["etat"] = diagnostique(piste, time.time(), echecs, rendu["collecteur"], detenteurs)
    rendu["explication"] = ETATS_RESEAU[rendu["etat"]]
    if rendu.get("adresse"):
        try:
            rendu["adresse_pc"] = adresse_vers(rendu["adresse"])
        except OSError:
            pass
    return rendu


def fait_cible(_args) -> int:
    """L'adresse VERIFIEE du Trigkey (pour bouchaud-lab.py --host ...)."""
    r = etat_reseau_courant()
    if r["etat"] != "JOIGNABLE":
        print(json.dumps(r, indent=2, ensure_ascii=False), file=sys.stderr)
        return 3
    print(r["adresse"])
    return 0


def fait_ouvre(args) -> int:
    """BOUCHAUD_NAVIGATEUR_URL_DISTANTE_V1 : relance le navigateur du Trigkey
    sur une URL, puis (--attend) lit le journal serie jusqu'a la ligne voulue,
    au plus --delai secondes. Ex. qualification Cranelift :
      bplab ouvre http://<pc>:8765/essais/wasm.html --attend WASM_PALIERS"""
    motif = re.compile(args.attend) if args.attend else None
    with client_brdp() as c:
        curseur = int(c.commande("serial-status").get("end", 0))
        r = c.commande("browser-open", args.url, **({"remplace": 1} if args.remplace else {}))
        print(json.dumps({"browser_open": r}, ensure_ascii=False))
        if not r.get("accepted"):
            print("SESSION_EN_COURS : ajouter --remplace pour remplacer la session ouverte", file=sys.stderr)
            return 5
        if not motif:
            return 0
        fin = time.monotonic() + args.delai
        reste = ""
        while time.monotonic() < fin:
            bout = int(c.commande("serial-status").get("end", 0))
            while curseur < bout:
                rep, donnees = c.serial_read(curseur, min(1536, bout - curseur))  # SERIAL_READ_MAX
                curseur = max(int(rep["next"]), curseur + 1)
                reste += donnees.decode(errors="replace")
            *lignes, reste = reste.split("\n")
            for l in lignes:
                if motif.search(l) or "WASM_ECHEC" in l or "PROCESS_FAULT" in l:
                    print(l.strip())
                if motif.search(l):
                    return 0
            time.sleep(2)
    print(f"MOTIF_ABSENT {args.attend} apres {args.delai} s", file=sys.stderr)
    return 4


# ---------------------------------------------------------------------------
# BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : autonomie du Trigkey PC eteint
# ---------------------------------------------------------------------------

VEILLE = DONNEES / "veille.jsonl"


def fait_veille(_args) -> int:
    """Un releve (timer systemd, toutes les 5 min, et au demarrage du PC)."""
    r = {"pc_epoch": time.time(), "pc": horodatage()}
    u = interroge("update-status", "status")
    if u:
        us, st = u.get("update-status", {}), u.get("status", {})
        r.update(boot_id=us.get("boot_id"), build=us.get("build_commit"), slot=us.get("slot"),
                 sante=us.get("health_confirmed"), t_ns=st.get("t_ns"))
    else:
        r["injoignable"] = True
    VEILLE.parent.mkdir(parents=True, exist_ok=True)
    with VEILLE.open("a") as f:
        f.write(json.dumps(r) + "\n")
    return 0


def juge_autonomie(releves: list[dict], trou_min_s: float = 600) -> list[dict]:
    """PURE. Chaque absence du PC (deux releves joignables espaces de plus de
    `trou_min_s`) : le Trigkey a-t-il tenu SEUL ? Meme demarrage, horloge
    noyau avancee d'au moins 90 % du temps ecoule, sante confirmee apres."""
    vus = [r for r in releves if not r.get("injoignable") and r.get("boot_id") is not None]
    rendu = []
    for a, b in zip(vus, vus[1:]):
        trou = b["pc_epoch"] - a["pc_epoch"]
        if trou < trou_min_s:
            continue
        avance = ((b.get("t_ns") or 0) - (a.get("t_ns") or 0)) / 1e9
        if a["boot_id"] != b["boot_id"]:
            verdict = "REDEMARRE_PENDANT_L_ABSENCE"
        elif not b.get("sante"):
            verdict = "SANTE_PERDUE"
        elif avance < 0.9 * trou:
            verdict = "HORLOGE_INCOHERENTE"
        else:
            verdict = "AUTONOME"
        rendu.append({"de": a["pc"], "a": b["pc"], "absence_s": round(trou), "avance_noyau_s": round(avance),
                      "boot_id": b["boot_id"], "build": b.get("build"), "verdict": verdict})
    return rendu


def fait_autonomie(_args) -> int:
    releves = [json.loads(l) for l in VEILLE.read_text().splitlines() if l.strip()] if VEILLE.exists() else []
    absences = juge_autonomie(releves)
    print(json.dumps({"releves": len(releves), "absences": absences}, indent=2, ensure_ascii=False))
    return 0 if absences and all(a["verdict"] == "AUTONOME" for a in absences) else 1


def fait_telemetrie(_args) -> int:
    lab = brdp()
    (DONNEES / "journal").mkdir(parents=True, exist_ok=True)

    jeton = secret("jeton-brdp")
    COLLECTEUR.parent.mkdir(parents=True, exist_ok=True)
    COLLECTEUR.write_text(f"{os.getpid()}\n")

    def rappel(source, objet, brut):
        if isinstance(objet, dict) and "bouchaud_annonce" in objet:
            # BOUCHAUD_LAB_RESEAU_AUTONOME_V1 : une annonce n'est retenue que
            # prouvee ; un rejeu ou une autre identite est ignore et journalise.
            a = verifie_annonce(objet, jeton)
            if a is None:
                journal("ANNONCE_REFUSEE", source, "(preuve absente ou fausse)")
                return
            ancienne = lit_json(PISTE)
            if not accepte_piste(ancienne, a):
                journal("ANNONCE_IGNOREE", source, f"(rejeu ou autre identite : {a['id']})")
                return
            change = not ancienne or ancienne.get("ip_bail") != a["ip_bail"] or ancienne.get("boot") != a["boot"]
            ecrit_json(PISTE, {**a, "source_paquet": source, "vu": horodatage(), "vu_epoch": time.time()})
            if change:
                journal("CIBLE_VUE", f"id={a['id']} bail={a['ip_bail']} lab={a['ip_lab']} build={a['build']} boot={a['boot']}")
            return
        with (DONNEES / "journal" / f"telemetrie-{dt.date.today():%Y%m%d}.jsonl").open("a") as f:
            f.write(json.dumps({"recu": horodatage(), "source": source, "evenement": objet}) + "\n")
    lab.ecoute_telemetrie(lab.PORT_TELEMETRIE, None, rappel)
    return 0


def fait_pilotage(args) -> int:
    """Voir et manipuler le Trigkey (BOUCHAUD_LAB_OBSERVATION_V1)."""
    obs = module(Path(__file__).with_name("observation.py"), "observation")
    relais = direct().Relais()
    en_direct = args.cmd != "audio" and relais.present()
    with contextlib.nullcontext(relais) if en_direct else client_brdp(30.0) as client:
        try:
            if args.cmd == "ecran" and en_direct:
                # L'image courante du flux, une fois le bureau calme.
                sortie = Path(args.sortie or DONNEES / "captures" / "direct.png")
                l, h, rvb = relais.image(args.zone, args.calme)
                obs.ecrit_png(sortie, l, h, rvb)
                print(json.dumps({"fichier": str(sortie), "largeur": l, "hauteur": h, "direct": True}))
            elif args.cmd == "ecran":
                sortie = Path(args.sortie or DONNEES / "captures" / f"ecran-{dt.datetime.now():%Y%m%d-%H%M%S}.png")
                print(json.dumps(obs.capture(client, sortie, args.echelle), ensure_ascii=False))
            elif args.cmd == "clic":
                obs.clic(client, args.x, args.y, 2 if args.droit else 1, 2 if args.double else 1)
            elif args.cmd == "glisse":
                obs.glisse(client, args.x1, args.y1, args.x2, args.y2)
            elif args.cmd == "touche":
                obs.combinaison(client, args.noms)
            elif args.cmd == "texte":
                obs.texte(client, args.chaine, args.fenetre)
            else:
                print(json.dumps(obs.ordre(client, "audio etat"), indent=2, ensure_ascii=False))
        except (obs.UtilisateurActif, obs.MauvaiseFenetre) as e:
            print(f"PILOTAGE_REFUSE : {e}")
            return 4
    return 0


def direct():
    return module(Path(__file__).with_name("direct.py"), "direct")


def fait_suivi(args) -> int:
    """Regarder et agir par le direct, en texte (BOUCHAUD_LAB_LECTURE_V1)."""
    relais = direct().Relais()
    try:
        if args.cmd == "agit":
            corps = json.dumps({"gestes": args.gestes, "attend": args.attend, "delai": args.delai}).encode()
            r = json.loads(relais.demande("/agit", corps, args.delai + 120))
            print("\n".join(r["changements"]) or "(aucun texte n'a change)")
            if r["attendu"] is False:
                print(f"PAS_VU {args.attend}")
                return 3
            return 0
        r = json.loads(relais.demande("/texte"))
        print("\n".join(r["lignes"]), flush=True)
        while args.suivre:
            r = json.loads(relais.demande(f"/changements?depuis={r['numero']}"))
            if r["lignes"]:
                print("\n".join(r["lignes"]), flush=True)
    except urllib.error.HTTPError as e:
        print(f"DIRECT_REFUSE {e.read().decode(errors='replace')}", file=sys.stderr)
        return 4
    except OSError as e:
        print(f"DIRECT_ABSENT {e} ; lancer : bplab.py direct", file=sys.stderr)
        return 4
    except KeyboardInterrupt:
        pass
    return 0


def fait_direct(args) -> int:
    """Le bureau en direct sur http://127.0.0.1 (BOUCHAUD_LAB_VUE_DIRECTE_V1)."""
    vue, lab = direct(), brdp()
    obs = module(Path(__file__).with_name("observation.py"), "observation")

    def connecte():
        # L'adresse est celle d'une cible qui vient de PROUVER son identite.
        with client_brdp() as c:
            hote, source = c.hote, c.source_ip
        client = lab.ClientBrdp(hote, secret("jeton-brdp"), port=vue.PORT_VUE, delai=5.0, source_ip=source)
        client.ouvre()
        return client

    bureau = vue.Bureau()
    lecteur = module(Path(__file__).with_name("lecture.py"), "lecture").Lecteur(bureau, obs)
    serveur = vue.page(bureau, obs, args.port, lecteur)
    threading.Thread(target=lecteur.suit, daemon=True).start()
    threading.Thread(target=vue.suit, args=(connecte, bureau), daemon=True).start()
    print(f"DIRECT http://127.0.0.1:{args.port}/", flush=True)
    try:
        serveur.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


def fait_alimentation(args) -> int:
    return 0 if alimentation(args.action) else 3


def parseur() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sp = p.add_subparsers(dest="cmd", required=True)
    sp.add_parser("init").set_defaults(f=fait_init)
    sp.add_parser("cible", help="adresse verifiee du Trigkey (decouverte + preuve d'identite)").set_defaults(f=fait_cible)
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
    x = sp.add_parser("outils", help="mettre a jour Claude Code sur le Trigkey, sans nouvelle image")
    x.add_argument("--version", default="stable", help="stable, latest ou X.Y.Z")
    x.add_argument("--base", type=Path, default=os.environ.get("BO_OUTILS_BASE"), help="stage de l'essai en VM")
    x.add_argument("--complement", type=Path, default=os.environ.get("BO_OUTILS_COMPLEMENT"),
                   help="outils du terminal (prepare_outils_terminal.sh), joints a Claude Code")
    x.add_argument("--sans-essai", action="store_true", help="publier sans essai en VM (consigne NOT_RUN)")
    x.add_argument("--sans-publier", action="store_true", help="index signe pour BO_OUTILS_INDEX seulement")
    x.set_defaults(f=fait_outils)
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
    o = sp.add_parser("ouvre", help="relancer le navigateur du Trigkey sur une URL (BRDP browser open)")
    o.add_argument("url")
    o.add_argument("--attend", help="expression a guetter dans le journal serie")
    o.add_argument("--delai", type=int, default=120)
    o.add_argument("--remplace", action="store_true", help="remplacer explicitement une session navigateur ouverte")
    o.set_defaults(f=fait_ouvre)
    sp.add_parser("veille", help="un releve d'autonomie (timer systemd)").set_defaults(f=fait_veille)
    sp.add_parser("autonomie", help="le Trigkey a-t-il tenu seul pendant les absences du PC ?").set_defaults(f=fait_autonomie)
    x = sp.add_parser("ecran", help="capturer le bureau du Trigkey en PNG")
    x.add_argument("sortie", nargs="?")
    x.add_argument("--echelle", type=int, default=2, choices=(1, 2, 4))
    x.add_argument("--zone", type=lambda v: tuple(map(int, v.split(","))), help="x,y,largeur,hauteur (direct)")
    x.add_argument("--calme", type=float, default=0.4, help="secondes sans changement avant de rendre l'image (direct)")
    x.set_defaults(f=fait_pilotage)
    x = sp.add_parser("direct", help="le bureau en direct, pilotable, dans le navigateur de ce PC")
    x.add_argument("--port", type=int, default=8770)
    x.set_defaults(f=fait_direct)
    x = sp.add_parser("voir", help="ce qui est affiche, en texte avec positions (direct)")
    x.add_argument("--suivre", action="store_true", help="puis chaque changement, en continu")
    x.set_defaults(f=fait_suivi)
    x = sp.add_parser("agit", help="gestes par le direct, et ce qu'ils ont change a l'ecran",
                      epilog="gestes : clic:X,Y ou clic:LIBELLE, double:, droit:, molette:X,Y,CRANS, "
                             "glisse:X1,Y1,X2,Y2, touche:ctrl+s, texte:..., pause:S")
    x.add_argument("gestes", nargs="+")
    x.add_argument("--attend", default="", help="expression reguliere a voir apparaitre")
    x.add_argument("--delai", type=float, default=10)
    x.set_defaults(f=fait_suivi)
    x = sp.add_parser("clic", help="clic synthetique en pixels ecran")
    x.add_argument("x", type=int)
    x.add_argument("y", type=int)
    x.add_argument("--droit", action="store_true")
    x.add_argument("--double", action="store_true")
    x.set_defaults(f=fait_pilotage)
    x = sp.add_parser("glisse", help="glisser-deposer synthetique")
    for nom in ("x1", "y1", "x2", "y2"):
        x.add_argument(nom, type=int)
    x.set_defaults(f=fait_pilotage)
    x = sp.add_parser("touche", help="touche ou combinaison (ctrl+espace)")
    x.add_argument("noms")
    x.set_defaults(f=fait_pilotage)
    x = sp.add_parser("texte", help="saisir du texte (AZERTY)")
    x.add_argument("chaine")
    x.add_argument("--fenetre", required=True, help="titre (ou partie) de la fenetre qui doit etre active")
    x.set_defaults(f=fait_pilotage)
    sp.add_parser("audio", help="etat reel de la sortie son").set_defaults(f=fait_pilotage)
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
