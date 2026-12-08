#!/usr/bin/env python3
"""Preuve LOCALE de la precision des reveils sous KVM, sur le SHA exact.

BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 (decision d'Arthur du 2026-12-03).

Sur runner GitHub heberge, l'endurance SMP8 juge la stabilite et publie la
precision des reveils NON_JOUEE : huit coeurs TCG sur quatre fils logiques,
sans temps vole publie, ne savent pas la mesurer. Elle se prouve ICI, sur le
PC de developpement, sous KVM, avec :

  * l'image construite par la CI pour ce SHA (artefact `endurance-bootimage`,
    revision et empreinte verifiees) -- la meme que celle des tranches ;
  * la sonde compilee depuis un arbre propre a ce SHA ;
  * le banc existant `run_ordonnanceur_attribution.sh` sous KVM
    (`BO_QEMU_KVM=1` : temps vole publie par l'hote, exige a chaque phase),
    criteres et seuils INCHANGES ; succes = `ORDONNANCEUR_ATTRIBUTION_OK`
    (toutes les passes QUALIFIE_OK). Un NON_QUALIFIANT n'est pas un succes ;
  * les processeurs virtuels epingles sur des fils dedies (`--cpus-hote`).

La preuve (journal, bilan, caracteristiques materielles et conditions) est
gardee dans `~/.local/share/bouchaud-lab/preuves-locales/`. `--publie`
depose le statut de commit `bouchaud-local/reveils-smp8-kvm` -- succes OU
echec, jamais retouche -- que le Merge Gate exige comme preuve LOCALE,
distincte d'une certification GitHub.

    preuve_reveils_locale.py SHA [--smp 8] [--passes 10] [--cpus-hote 0,2,4,...] [--publie]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
import tarfile
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[3]
DEPOT = "bcharthur/bouchaud-os"
CONTEXTE = "bouchaud-local/reveils-smp8-kvm"
PREFIXE = "PREUVE_LOCALE "
PREUVES = Path.home() / ".local/share/bouchaud-lab/preuves-locales"


def sortie(*cmd: str, **kw) -> str:
    return subprocess.check_output(cmd, text=True, **kw).strip()


def arbre_au_sha(sha: str) -> None:
    tete = sortie("git", "-C", str(RACINE), "rev-parse", "HEAD")
    if tete != sha:
        raise SystemExit(f"ARBRE_PAS_AU_SHA tete={tete} attendu={sha} (la sonde se compile depuis cet arbre)")
    modifies = sortie("git", "-C", str(RACINE), "status", "--porcelain", "--untracked-files=no")
    if modifies:
        raise SystemExit("ARBRE_SALE : fichiers suivis modifies\n" + modifies)


def image_ci(sha: str, dossier: Path) -> Path:
    """L'image `endurance-bootimage` de la CI pour ce SHA, verifiee."""
    runs = json.loads(sortie("gh", "api", f"repos/{DEPOT}/actions/workflows/endurance.yml/runs?head_sha={sha}&per_page=20"))
    for run in sorted(runs.get("workflow_runs", []), key=lambda r: r["run_number"], reverse=True):
        arts = json.loads(sortie("gh", "api", f"repos/{DEPOT}/actions/runs/{run['id']}/artifacts"))
        art = [a for a in arts.get("artifacts", []) if a["name"] == "endurance-bootimage" and not a["expired"]]
        if not art:
            continue
        zip_ = dossier / "endurance-bootimage.zip"
        zip_.write_bytes(subprocess.check_output(["gh", "api", f"repos/{DEPOT}/actions/artifacts/{art[0]['id']}/zip"]))
        if art[0].get("digest") and art[0]["digest"] != "sha256:" + hashlib.sha256(zip_.read_bytes()).hexdigest():
            raise SystemExit("IMAGE_CI_EMPREINTE_INVALIDE")
        subprocess.check_call(["unzip", "-o", "-q", str(zip_), "-d", str(dossier / "image")])
        image = dossier / "image"
        if (image / "endurance-revision.txt").read_text().strip() != sha:
            raise SystemExit("IMAGE_CI_REVISION_DIFFERENTE")
        subprocess.check_call(["sha256sum", "-c", "endurance-bootimage.sha256"], cwd=image, stdout=subprocess.DEVNULL)
        return image / "bootimage-bouchaud-os.bin"
    raise SystemExit(f"IMAGE_CI_ABSENTE : aucun artefact endurance-bootimage pour {sha}")


def hote(cpus_hote: str) -> dict:
    lscpu = sortie("lscpu")
    modele = re.search(r"Model name:\s*(.+)", lscpu)
    return {
        "processeur": modele.group(1).strip() if modele else None,
        "fils_logiques": os.cpu_count(),
        "fils_dedies": cpus_hote,
        "noyau": platform.release(),
        "wsl": "microsoft" in platform.release().lower(),
        "qemu": sortie("qemu-system-x86_64", "--version").splitlines()[0],
        "memoire_kio": int(re.search(r"MemTotal:\s*(\d+)", Path("/proc/meminfo").read_text()).group(1)),
        "charge_avant": Path("/proc/loadavg").read_text().strip(),
        "kvm": os.access("/dev/kvm", os.W_OK),
    }


def demarre_temoin(dossier: Path) -> subprocess.Popen:
    """BOUCHAUD_TEMOIN_HOTE_SMP8_V1 : un fil dormeur par CPU hote. Diagnostic
    seulement : ni la preuve, ni le paquet, ni le verdict ne le lisent."""
    binaire = dossier / "temoin_hote"
    subprocess.check_call(["gcc", "-O2", "-pthread", "-o", str(binaire),
                           str(RACINE / "tools/ci/reliability/temoin_hote.c")])
    cpus = [str(c) for c in sorted(os.sched_getaffinity(0))]
    return subprocess.Popen([str(binaire), *cpus], stdout=(dossier / "temoin.txt").open("w"))


def arrete_temoin(p: subprocess.Popen, dossier: Path) -> None:
    p.terminate()
    p.wait(timeout=30)
    lignes = (dossier / "temoin.txt").read_text().splitlines()
    pires = {l.split()[1]: float(l.rsplit("=", 1)[1]) for l in lignes if l.startswith("TEMOIN ")}
    if pires:
        cpu, pire = max(pires.items(), key=lambda kv: kv[1])
        print(f"TEMOIN_HOTE pire_ms={pire:.2f} {cpu} retards_gt3ms={sum(l.startswith('RETARD ') for l in lignes)}"
              f" (diagnostic, hors verdict : {dossier / 'temoin.txt'})")


def main() -> int:
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("sha")
    a.add_argument("--smp", type=int, default=8)
    a.add_argument("--passes", type=int, default=10)
    a.add_argument("--cpus-hote", default="0,2,4,6,8,10,12,14",
                   help="fils hote dedies (un par coeur physique par defaut)")
    a.add_argument("--publie", action="store_true", help="deposer le statut de commit (succes OU echec)")
    a.add_argument("--temoin-hote", action="store_true",
                   help="diagnostic : retards de reveil des CPU hote pendant le banc (temoin.txt, hors verdict)")
    o = a.parse_args()
    sha = sortie("git", "-C", str(RACINE), "rev-parse", o.sha)
    arbre_au_sha(sha)
    if len(o.cpus_hote.split(",")) < o.smp:
        raise SystemExit(f"FILS_INSUFFISANTS {o.cpus_hote} pour SMP{o.smp}")
    if not os.access("/dev/kvm", os.W_OK):
        raise SystemExit("KVM_INACCESSIBLE")
    dossier = PREUVES / f"reveils-smp{o.smp}-{sha[:12]}-{time.strftime('%Y%m%d-%H%M%S')}"
    dossier.mkdir(parents=True)
    image = image_ci(sha, dossier)
    conditions = hote(o.cpus_hote)
    temoin = demarre_temoin(dossier) if o.temoin_hote else None
    debut = time.time()
    banc = subprocess.run(
        ["taskset", "-c", o.cpus_hote, str(RACINE / "tools/ci/run_ordonnanceur_attribution.sh"),
         str(image), str(o.passes), str(o.smp)],
        cwd=RACINE, env=dict(os.environ, BO_QEMU_KVM="1", ORDO_SORTIE=str(dossier / "banc")),
        capture_output=True, text=True)
    (dossier / "banc.txt").write_text(banc.stdout + banc.stderr)
    if temoin:
        arrete_temoin(temoin, dossier)
    bilan = next((l for l in reversed(banc.stdout.splitlines()) if l.startswith("ORDONNANCEUR_ATTRIBUTION_")), "")
    ok = banc.returncode == 0 and bilan.startswith("ORDONNANCEUR_ATTRIBUTION_OK ")
    conditions["charge_apres"] = Path("/proc/loadavg").read_text().strip()
    journal = dossier / "banc" / "serie.log"
    preuve = {
        "sha": sha, "propriete": "precision des reveils (ordonnanceur-probe 8, criteres inchanges)",
        "niveau": "LOCAL_KVM", "independante": False, "smp": o.smp, "passes": o.passes,
        "accel": "kvm, -cpu host,kvm-steal-time=on", "image": str(image),
        "image_sha256": hashlib.sha256(image.read_bytes()).hexdigest(),
        "journal_sha256": hashlib.sha256(journal.read_bytes()).hexdigest() if journal.is_file() else None,
        "duree_s": round(time.time() - debut), "code_banc": banc.returncode, "bilan": bilan,
        "verdict": "PASS" if ok else "FAIL", "hote": conditions,
    }
    (dossier / "preuve.json").write_text(json.dumps(preuve, ensure_ascii=False, indent=2) + "\n")
    empreinte = hashlib.sha256((dossier / "preuve.json").read_bytes()).hexdigest()
    print(json.dumps(preuve, ensure_ascii=False, indent=2))
    print(f"PREUVE {dossier} sha256={empreinte}")
    # Le paquet que le Merge Gate telechargera et reverifiera
    # (`preuve_locale.verifie_paquet`) : preuve, journal brut, sortie du banc.
    paquet = dossier / "paquet.tar.gz"
    with tarfile.open(paquet, "w:gz") as tar:
        tar.add(dossier / "preuve.json", arcname="preuve.json")
        tar.add(journal, arcname="serie.log")
        tar.add(dossier / "banc.txt", arcname="banc.txt")
    empreinte_paquet = hashlib.sha256(paquet.read_bytes()).hexdigest()
    print(f"PAQUET {paquet} sha256={empreinte_paquet}")
    if o.publie:
        # Asset d'une pre-release dediee au SHA, puis statut qui en annonce
        # l'empreinte. Un echec est publie aussi : jamais retouche.
        etiquette = f"preuve-locale/reveils-smp{o.smp}/{sha}"
        if subprocess.run(["gh", "release", "view", etiquette, "-R", DEPOT],
                          capture_output=True).returncode != 0:
            subprocess.check_call(["gh", "release", "create", etiquette, "-R", DEPOT, "--target", sha,
                                   "--prerelease", "--title", f"Preuve LOCALE KVM SMP{o.smp} {sha[:12]}",
                                   "--notes", "Preuve LOCALE (PC de developpement, KVM) -- PAS une "
                                   "certification GitHub independante. BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1."],
                                  stdout=subprocess.DEVNULL)
        nom = f"preuve-{empreinte_paquet[:16]}.tar.gz"
        copie = dossier / nom
        copie.write_bytes(paquet.read_bytes())
        subprocess.check_call(["gh", "release", "upload", etiquette, str(copie), "-R", DEPOT], stdout=subprocess.DEVNULL)
        assets = json.loads(sortie("gh", "release", "view", etiquette, "-R", DEPOT, "--json", "assets"))["assets"]
        url = next(a["apiUrl"] for a in assets if a["name"] == nom)
        compte = re.search(r"qualifie_ok=(\d+)", bilan)
        description = (f"{PREFIXE}KVM SMP{o.smp} {compte.group(1) if compte else 0}/{o.passes} "
                       f"paquet={empreinte_paquet}")[:140]
        subprocess.check_call(["gh", "api", "-X", "POST", f"repos/{DEPOT}/statuses/{sha}",
                               "-f", f"state={'success' if ok else 'failure'}", "-f", f"context={CONTEXTE}",
                               "-f", f"description={description}", "-f", f"target_url={url}"],
                              stdout=subprocess.DEVNULL)
        print(f"STATUT_PUBLIE {CONTEXTE} {'success' if ok else 'failure'} : {description}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
