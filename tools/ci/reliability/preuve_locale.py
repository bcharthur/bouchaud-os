"""Verification d'un paquet de preuve LOCALE (BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1).

Le Merge Gate ne se fie pas a un statut de commit : le statut annonce
l'empreinte d'un paquet (tar.gz) publie en asset de release ; le gate le
telecharge et appelle `verifie_paquet`. Est refuse :

  * un paquet dont l'empreinte differe de celle annoncee (statut sans la
    preuve qu'il annonce, ou paquet remplace) ;
  * une preuve d'un autre SHA (ancien SHA, autre branche) ;
  * une image differente de celle construite par la CI pour ce SHA ;
  * un journal absent, tronque (fin de banc absente, passes manquantes) ou
    dont l'empreinte differe de celle de la preuve ;
  * un verdict autre que PASS, un bilan autre que ORDONNANCEUR_ATTRIBUTION_OK,
    une passe NON_QUALIFIANT ou QUALIFIE_ECHEC (jamais requalifiee) ;
  * une preuve qui se dirait independante, ou d'un autre niveau que LOCAL_KVM ;
  * une topologie autre que celle du contexte exige (`smp` du registre : une
    preuve SMP8 ne vaut pas pour SMP2, ni l'inverse) ;
  * des ressources insuffisantes : moins
    de fils hote dedies que de processeurs virtuels, KVM absent, temps vole
    non publie a chaque phase, moins de PASSES_MIN passes.
"""
from __future__ import annotations

import hashlib
import io
import json
import re
import tarfile

PASSES_MIN = 10
TAILLE_MAX = 64 * 1024 * 1024
MEMBRES = ("preuve.json", "serie.log", "banc.txt")


def _membres(octets: bytes) -> dict[str, bytes]:
    lus: dict[str, bytes] = {}
    with tarfile.open(fileobj=io.BytesIO(octets), mode="r:gz") as tar:
        for info in tar.getmembers():
            if not info.isfile() or info.name not in MEMBRES or info.name in lus:
                raise ValueError(f"membre inattendu : {info.name}")
            lus[info.name] = tar.extractfile(info).read()
    manquants = [m for m in MEMBRES if m not in lus]
    if manquants:
        raise ValueError(f"membres absents : {manquants}")
    return lus


def verifie_paquet(octets: bytes, sha: str, empreinte_annoncee: str, image_sha256_ci: str,
                   smp_attendu: int) -> list[str]:
    """Les raisons de refus ; une liste vide = preuve recevable."""
    if len(octets) > TAILLE_MAX:
        return ["paquet trop volumineux"]
    if hashlib.sha256(octets).hexdigest() != empreinte_annoncee:
        return ["empreinte du paquet differente de celle annoncee par le statut"]
    try:
        m = _membres(octets)
        preuve = json.loads(m["preuve.json"])
    except (tarfile.TarError, ValueError, OSError) as erreur:
        return [f"paquet illisible : {erreur}"]
    raisons: list[str] = []
    journal = m["serie.log"].decode("utf-8", "replace")
    propre = re.sub(r"\x1b\[[0-9;]*m", "", journal)
    if preuve.get("sha") != sha:
        raisons.append(f"preuve d'un autre SHA : {preuve.get('sha')}")
    if preuve.get("niveau") != "LOCAL_KVM" or preuve.get("independante") is not False:
        raisons.append("niveau de preuve autre que LOCAL_KVM non independante")
    if not image_sha256_ci or preuve.get("image_sha256") != image_sha256_ci:
        raisons.append("image differente de celle construite par la CI pour ce SHA")
    if preuve.get("journal_sha256") != hashlib.sha256(m["serie.log"]).hexdigest():
        raisons.append("empreinte du journal differente de celle de la preuve")
    if preuve.get("verdict") != "PASS" or not str(preuve.get("bilan", "")).startswith("ORDONNANCEUR_ATTRIBUTION_OK "):
        raisons.append(f"verdict {preuve.get('verdict')} / bilan {preuve.get('bilan')!r}")
    smp = int(preuve.get("smp") or 0)
    passes = int(preuve.get("passes") or 0)
    hote = preuve.get("hote") or {}
    fils = [f for f in str(hote.get("fils_dedies") or "").split(",") if f.strip()]
    if smp != smp_attendu:
        raisons.append(f"SMP{smp} au lieu de SMP{smp_attendu}")
    if passes < PASSES_MIN:
        raisons.append(f"{passes} passes < {PASSES_MIN}")
    if len(set(fils)) < smp:
        raisons.append(f"{len(set(fils))} fils hote dedies pour {smp} processeurs virtuels")
    if hote.get("kvm") is not True or "kvm-steal-time=on" not in str(preuve.get("accel")):
        raisons.append("KVM ou temps vole absent")
    # Le journal lui-meme : complet, une passe par verdict, toutes qualifiees,
    # temps vole publie a chaque phase.
    sortie = [l for l in propre.splitlines() if "ORDO_ATTRIBUTION_FIN" in l and "+ echo" not in l]
    verdicts = re.findall(r"VERDICT_SONDE : ([A-Z_]+)", propre)
    if not sortie:
        raisons.append("journal tronque : fin de banc absente")
    if len(verdicts) != passes:
        raisons.append(f"journal : {len(verdicts)} verdict(s) pour {passes} passe(s)")
    if any(v != "QUALIFIE_OK" for v in verdicts):
        raisons.append(f"journal : passes non qualifiees ou en echec {sorted(set(verdicts) - {'QUALIFIE_OK'})}")
    comptes = re.findall(r"comptes [^:]+ : preuve_hote=(\S+)", propre)
    if not comptes or any(c != "kvm-steal" for c in comptes):
        raisons.append("temps vole de l'hote non publie a chaque phase")
    if re.search(r"KERNEL PANIC|panicked at", propre):
        raisons.append("panique dans le journal")
    return raisons
