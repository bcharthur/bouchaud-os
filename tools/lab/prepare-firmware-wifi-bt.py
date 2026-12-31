#!/usr/bin/env python3
"""BOUCHAUD_FIRMWARE_WIFI_BT_V1 -- prepare les microcodes de l'AX200 et du GPU.

    prepare-firmware-wifi-bt.py SOURCE SORTIE

SOURCE : un arbre `linux-firmware` (par ex. `/lib/firmware`, ou le contenu d'un
paquet `linux-firmware-intel-wireless` : `dpkg-deb -x ... DIR`, d'ou
`DIR/lib/firmware`). Les fichiers sont decompresses (`.zst`) et ranges dans
SORTIE/lib/firmware, que `BO_FIRMWARE_WIFI_BT=SORTIE` fait inclure dans le
systeme par `tools/release/assemble_systeme.sh` :

    lib/firmware/iwlwifi-cc-a0-77.ucode      Wi-Fi (pilote iwx)
    lib/firmware/intel/ibt-20-1-3.sfi        Bluetooth (AX200, boot loader Intel)
    lib/firmware/intel/ibt-0040-0041.ddc     parametres de configuration BT
    lib/firmware/iwlwifi-Qu{Z-a0,-b0,-c0}-{hr,jf}-b0-77.ucode, intel/ibt-1[789]-*
                                             portables Intel (facultatif)
    lib/firmware/LICENCE.iwlwifi_firmware    licence Intel, a redistribuer avec
    lib/firmware/amdgpu/green_sardine_sdma.bin   moteur de copie du GPU (facultatif)
    lib/firmware/amdgpu/green_sardine_{ce,pfp,me,mec,rlc}.bin   moteur graphique (facultatif)
    lib/firmware/amdgpu/LICENSE.amdgpu       licence AMD, a redistribuer avec

Aucun de ces fichiers n'entre dans le depot (licences Intel et AMD « Redistributable » :
redistribuables avec leur texte de licence, pas versionnes ici).
Prerequis : `pip install zstandard`.
"""
import shutil, sys
from pathlib import Path

FICHIERS = [
    ("iwlwifi-cc-a0-77.ucode", "iwlwifi-cc-a0-77.ucode"),
    ("intel/ibt-20-1-3.sfi", "intel/ibt-20-1-3.sfi"),
    ("intel/ibt-0040-0041.ddc", "intel/ibt-0040-0041.ddc"),
]
# Les portables Intel : Wi-Fi AX201 et 9000 (choisi par `iwx/carte.rs`), Bluetooth
# (nomme par la puce). Facultatifs : le Trigkey n'en a pas besoin.
PORTABLES = [f"iwlwifi-{puce}-{radio}-b0-77.ucode" for puce in ("QuZ-a0", "Qu-b0", "Qu-c0") for radio in ("hr", "jf")]
PORTABLES_BT = "intel/ibt-1[789]-*"
# Sans `sdma`, le bureau copie au processeur ; sans les autres, le moteur
# graphique reste eteint. Jamais livres sans leur licence.
AMD = [f"amdgpu/green_sardine_{bloc}.bin" for bloc in ("sdma", "ce", "pfp", "me", "mec", "rlc")]
LICENCE_AMD = "amdgpu/LICENSE.amdgpu"
LICENCES = ["LICENCE.iwlwifi_firmware", "LICENCE.ibt_firmware"]


def lit(src: Path) -> bytes:
    zst = src.with_name(src.name + ".zst")
    if src.exists():
        return src.read_bytes()
    if zst.exists():
        import zstandard
        with zst.open("rb") as f:
            return zstandard.ZstdDecompressor().stream_reader(f).read()
    raise FileNotFoundError(src)


def main():
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    source, sortie = Path(sys.argv[1]), Path(sys.argv[2]) / "lib" / "firmware"
    for rel, dst in FICHIERS:
        try:
            donnees = lit(source / rel)
        except FileNotFoundError:
            try:
                donnees = lit(source / "intel" / "iwlwifi" / rel)
            except FileNotFoundError:
                print(f"ABSENT {rel}", file=sys.stderr)
                sys.exit(1)
        cible = sortie / dst
        cible.parent.mkdir(parents=True, exist_ok=True)
        cible.write_bytes(donnees)
        print(f"OK {dst} {len(donnees)} octets")
    noms = PORTABLES + sorted({str(p.relative_to(source)).removesuffix(".zst") for p in source.glob(PORTABLES_BT)})
    for rel in noms:
        donnees = None
        for ou in (source / rel, source / "intel" / "iwlwifi" / rel):
            try:
                donnees = lit(ou)
                break
            except FileNotFoundError:
                pass
        if donnees is None:
            print(f"FACULTATIF_ABSENT {rel}")
            continue
        (sortie / rel).write_bytes(donnees)
        print(f"OK {rel} {len(donnees)} octets")
    licence = next((source / n for n in ("LICENSES/LICENSE.amdgpu", "LICENSE.amdgpu", LICENCE_AMD)
                    if (source / n).exists()), None)
    for rel in AMD:
        try:
            donnees = lit(source / rel) if licence else None
        except FileNotFoundError:
            donnees = None
        if not donnees:
            print(f"FACULTATIF_ABSENT {rel}")
            continue
        (sortie / "amdgpu").mkdir(parents=True, exist_ok=True)
        (sortie / rel).write_bytes(donnees)
        shutil.copy(licence, sortie / LICENCE_AMD)
        print(f"OK {rel} {len(donnees)} octets")
    for nom in LICENCES:
        for cand in (source / nom, source / "usr" / "share" / "doc" / "linux-firmware-intel-wireless" / "copyright"):
            if cand.exists():
                shutil.copy(cand, sortie / nom)
                print(f"OK {nom}")
                break


if __name__ == "__main__":
    main()
