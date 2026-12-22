#!/usr/bin/env python3
"""Vérification statique fail-closed des quatre services A/B et de provenance.

Ne prouve pas qu'une machine physique démarre. Sans édition des META ni flash.
"""
from __future__ import annotations

import hashlib
import io
import json
import os
import re
import struct
import sys
import tarfile
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from tar_systeme import en_clair  # noqa: E402

SERVICES = ("serviced", "healthd", "updated", "logd", "graphismed")

def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()

def check_tar(path: Path) -> dict[str, str]:
    """BOUCHAUD_LIVRAISON_V1 : le ramdisk est le systeme complet ; les quatre
    services critiques y sont EXIGES (le reste est decrit par composants)."""
    # BOUCHAUD_RAMDISK_ZSTD_V1 : le LAB complet compresse son ramdisk ; une
    # image de production reste en clair (refus explicite ci-dessous).
    brut = path.read_bytes()
    clair = en_clair(brut)
    if clair is not brut and os.environ.get("BO_PROFIL", "production") not in ("lab", "lab-nvme"):
        raise ValueError(f"{path}: ramdisk compresse hors profil lab")
    with tarfile.open(fileobj=io.BytesIO(clair), mode="r:") as archive:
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


def verifie_retour(out: Path) -> None:
    """Le disque permet le retour au slot B : A actif, A et B Bons, et leurs
    empreintes sont celles du contenu reellement pose. Decodeur independant de
    system/update-core/src/ab.rs."""
    places = {n: (int(l) * 512, int(o)) for n, l, o in re.findall(
        r"nom=(\S+) premier_lba=(\d+) octets=(\d+)", (out / "disposition.txt").read_text())}
    with (out / "disque-ab.img").open("rb") as f:
        f.seek(places["BOUCHAUD-META"][0])
        o = f.read(96)
        if o[:8] != b"BOAB0001" or struct.unpack("<I", o[92:])[0] != zlib.crc32(o[:92]):
            raise ValueError("META illisible")
        if o[16] != 0 or o[18:22] != b"\x02\0\x02\0":
            raise ValueError("META : A actif, A et B Bons attendus")
        for nom, attendu in (("BOUCHAUD-SYS-A", o[24:56]), ("BOUCHAUD-SYS-B", o[56:88])):
            debut, reste = places[nom]
            f.seek(debut)
            somme = hashlib.sha256()
            while reste:
                bloc = f.read(min(reste, 1 << 20))
                if not bloc:
                    raise ValueError(f"{nom} tronque")
                somme.update(bloc)
                reste -= len(bloc)
            if somme.digest() != attendu:
                raise ValueError(f"{nom} : empreinte differente de META")


def verify(out: Path, commit: str) -> dict:
    if len(commit) != 40 or any(c not in "0123456789abcdef" for c in commit):
        raise ValueError("SHA commit invalide")
    for name in ("disque-ab.img", "kernel.elf", "meta.img"):
        if not (out / name).is_file() or (out / name).stat().st_size == 0:
            raise ValueError(f"{name} absent ou vide")
    profil = os.environ.get("BO_PROFIL", "production")
    if profil not in ("production", "lab", "lab-nvme"):
        raise ValueError(f"profil inconnu {profil}")
    a = check_tar(out / "slot-a" / "ramdisk")
    b = check_tar(out / "slot-b" / "ramdisk")
    if a != b:
        raise ValueError("slots A/B : services différents")
    verifie_retour(out)
    return {
        "schema": "trigkey-ab-build/1",
        "commit": commit,
        # BOUCHAUD_LAB_PHYSIQUE_V1 : une image lab n'est jamais une release
        # (verifie_artefacts_release.py refuse tout profil autre que production).
        "profil": profil,
        "diag_jalons": os.environ.get("BO_DIAG_JALONS", "0") == "1",
        "proof_level": "BUILD_ONLY",
        "physical": "NOT_RUN",
        "update_key": "NOT_CONFIGURED" if profil == "production" else "LAB",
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
