#!/usr/bin/env python3
"""Vérification statique fail-closed des quatre services A/B et de provenance.

Ne prouve pas qu'une machine physique démarre. Sans édition des META ni flash.
"""
from __future__ import annotations

import hashlib
import json
import os
import sys
import tarfile
from pathlib import Path

SERVICES = ("serviced", "healthd", "updated", "logd")

def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()

def check_tar(path: Path) -> dict[str, str]:
    """BOUCHAUD_LIVRAISON_V1 : le ramdisk est le systeme complet ; les quatre
    services critiques y sont EXIGES (le reste est decrit par composants)."""
    # BOUCHAUD_RAMDISK_GZIP_V1 : le LAB complet compresse son ramdisk ; une
    # image de production reste en clair (refus explicite ci-dessous).
    with path.open("rb") as brut:
        gz = brut.read(2) == b"\x1f\x8b"
    if gz and os.environ.get("BO_PROFIL", "production") != "lab":
        raise ValueError(f"{path}: ramdisk compresse hors profil lab")
    with tarfile.open(path, "r:gz" if gz else "r:") as archive:
        found = set(archive.getnames())
        expected = {f"bin/{name}" for name in SERVICES}
        if not expected <= found:
            raise ValueError(f"{path}: services critiques manquants {sorted(expected - found)}")
        if any(n.startswith("/") or ".." in n.split("/") for n in found):
            raise ValueError(f"{path}: chemin hors de la racine")
        digests: dict[str, str] = {}
        for name in SERVICES:
            member = archive.getmember(f"bin/{name}")
            if not member.isfile() or not member.mode & 0o111 or member.size < 1:
                raise ValueError(f"{path}: {name} absent, non exécutable ou vide")
            source = archive.extractfile(member)
            if source is None:
                raise ValueError(f"{path}: {name} illisible")
            digests[name] = hashlib.sha256(source.read()).hexdigest()
        return digests

def composants(out: Path) -> dict[str, str]:
    p = out / "composants.txt"
    if not p.is_file():
        raise ValueError("composants.txt absent (assemble_systeme.sh)")
    return dict(l.split("=", 1) for l in p.read_text().splitlines() if "=" in l)


def verify(out: Path, commit: str) -> dict:
    if len(commit) != 40 or any(c not in "0123456789abcdef" for c in commit):
        raise ValueError("SHA commit invalide")
    for name in ("disque-ab.img", "kernel.elf", "meta.img"):
        if not (out / name).is_file() or (out / name).stat().st_size == 0:
            raise ValueError(f"{name} absent ou vide")
    profil = os.environ.get("BO_PROFIL", "production")
    if profil not in ("production", "lab", "ssd"):
        raise ValueError(f"profil inconnu {profil}")
    # BOUCHAUD_DISQUE_DEMARRAGE_V1 : une image ssd porte sa regle d'ecriture.
    if profil == "ssd" and b"image=disque-demarrage media_autorise=passage-meta" not in (out / "kernel.elf").read_bytes():
        raise ValueError("profil ssd sans regle disque-demarrage dans le noyau")
    a = check_tar(out / "slot-a" / "ramdisk")
    b = check_tar(out / "slot-b" / "ramdisk")
    if a != b:
        raise ValueError("slots A/B : services différents")
    return {
        "schema": "trigkey-ab-build/1",
        "commit": commit,
        # BOUCHAUD_LAB_PHYSIQUE_V1 : une image lab n'est jamais une release
        # (verifie_artefacts_release.py refuse tout profil autre que production).
        "profil": profil,
        "diag_jalons": os.environ.get("BO_DIAG_JALONS", "0") == "1",
        "proof_level": "BUILD_ONLY",
        "physical": "NOT_RUN",
        "update_key": "LAB" if profil == "lab" else "NOT_CONFIGURED",
        "boot_health": "NOT_TESTED",
        "image": {"sha256": sha256(out / "disque-ab.img"),
                  "bytes": (out / "disque-ab.img").stat().st_size},
        "kernel_elf": {"sha256": sha256(out / "kernel.elf")},
        "services_sha256": a,
        "composants": composants(out),
        "ramdisk_sha256": sha256(out / "slot-a" / "ramdisk"),
    }

def main() -> int:
    if len(sys.argv) != 3:
        raise SystemExit("usage: verify_trigkey_ab_image.py OUT_DIR COMMIT_SHA")
    out, commit = Path(sys.argv[1]), sys.argv[2]
    try:
        manifest = verify(out, commit)
    except (OSError, ValueError, tarfile.TarError) as exc:
        print(f"TRIGKEY_AB_PRECHECK_FAIL {exc}", file=sys.stderr)
        return 2
    (out / "manifest-ab.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"TRIGKEY_AB_PRECHECK_OK commit={commit[:12]} services={len(SERVICES)} niveau=BUILD_ONLY")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
