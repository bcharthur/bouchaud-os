#!/usr/bin/env python3
"""Une cle demarrable branchee ne prend plus la place du disque interne
(BOUCHAUD_DISQUE_D_ABORD_V1), sous OVMF.

    run_disque_d_abord.py REPERTOIRE_IMAGE [SORTIE]

REPERTOIRE_IMAGE : la sortie de `build_trigkey_ab_image.sh` (disque-ab.img,
disposition.txt). Deux demarrages, memes variables UEFI : le disque seul, puis
le disque et une cle que le micrologiciel PREFERE (`bootindex=0`). Le second
doit rester sur le disque. Le TEMOIN rejoue la meme chose sans l'etage : il doit
demarrer sur la cle, sinon le banc ne prouve rien. Niveau : QEMU.
"""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
OVMF = [Path("/usr/share/OVMF") / n for n in ("OVMF_CODE_4M.fd", "OVMF_VARS_4M.fd")]
DISQUE, CLE = "BOUCHAUD_AB_BOOT slot=", "resultat=amovible"


def fait(*args, **k):
    return subprocess.run([str(a) for a in args], check=True, stdout=subprocess.PIPE, **k).stdout


def etage(suite: Path, sortie: Path) -> Path:
    fait("cargo", "build", "-q", "--release", "--manifest-path", RACINE / "tools/reference/uefi-preboot-probe/Cargo.toml",
         "--target", "x86_64-unknown-uefi", "--features", "etage-disque", "--bin", "bouchaud-etage-disque",
         "--target-dir", sortie / "etage", cwd=RACINE, env=dict(os.environ, BOUCHAUD_SUITE=str(suite)))
    return sortie / "etage/x86_64-unknown-uefi/release/bouchaud-etage-disque.efi"


def demarre(d: Path, nom: str, avec_cle: bool) -> str:
    log = d / f"{nom}.log"
    cmd = ["qemu-system-x86_64", "-machine", "q35", "-m", "2048", "-smp", "2", "-display", "none", "-no-reboot", "-net", "none",
           "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF[0]}", "-drive", f"if=pflash,format=raw,file={d / 'vars.fd'}",
           "-drive", f"if=none,id=d,format=raw,file={d / 'disque.img'}", "-device", "nvme,serial=banc,drive=d,bootindex=1",
           "-serial", f"file:{log}"]
    if os.access("/dev/kvm", os.R_OK | os.W_OK) and not os.environ.get("BANC_TCG"):
        cmd += ["-enable-kvm", "-cpu", "host"]
    if avec_cle:
        cmd += ["-device", "qemu-xhci", "-drive", f"if=none,id=c,format=raw,file={d.parent / 'cle.img'}",
                "-device", "usb-storage,drive=c,removable=on,bootindex=0"]
    q = subprocess.Popen(cmd, stderr=subprocess.PIPE, text=True)
    fin, vu = time.time() + 300, "rien"
    while time.time() < fin and vu == "rien" and q.poll() is None:
        time.sleep(0.5)
        t = log.read_text(errors="replace") if log.exists() else ""
        # Le disque ne compte que si le noyau du slot demarre vraiment.
        if CLE in t:
            vu = "cle"
        elif DISQUE in t and re.search(r"BOUCHAUD_BOOT_POINT|\[kernel\]", t):
            vu = "disque"
    time.sleep(1)
    if q.poll() is not None:
        print(f"{nom} : QEMU s'est arrete ({q.returncode}) {q.stderr.read()[:400]}")
    q.kill()
    q.wait()
    return vu


def main() -> int:
    source = Path(sys.argv[1]).resolve()
    sortie = Path(sys.argv[2] if len(sys.argv) > 2 else "target/disque-d-abord").resolve()
    shutil.rmtree(sortie, ignore_errors=True)
    sortie.mkdir(parents=True)
    slots = [int(m) * 512 for m in re.findall(r"nom=BOUCHAUD-SYS-[AB] premier_lba=(\d+)", (source / "disposition.txt").read_text())]
    # La cle : un EFI/BOOT/BOOTX64.EFI qui se nomme et n'a rien a lancer.
    vide = sortie / "vide"
    vide.write_bytes(b"rien")
    app = sortie / "cle.efi"
    shutil.copy(etage(vide, sortie), app)
    cle = sortie / "cle.img"
    with cle.open("wb") as f:
        f.truncate(64 << 20)
    fait("mkfs.fat", "-F", "32", cle)
    fait("mmd", "-i", cle, "::/EFI", "::/EFI/BOOT")
    fait("mcopy", "-i", cle, app, "::/EFI/BOOT/BOOTX64.EFI")
    # Le chargeur du noyau, tel que `bootloader` l'a construit.
    chargeur = sortie / "chargeur.efi"
    fait("cp", source / "chargeur.efi", chargeur)
    resultats = {}
    for nom, second in (("avec", etage(chargeur, sortie)), ("temoin", chargeur)):
        d = sortie / nom
        d.mkdir()
        fait("cp", "--sparse=always", source / "disque-ab.img", d / "disque.img")
        shutil.copy(OVMF[1], d / "vars.fd")
        for o in slots:
            fait("mcopy", "-o", "-i", f"{d / 'disque.img'}@@{o}", second, "::/EFI/BOOT/BOUCHAUD-LOADER.EFI")
        resultats[nom] = [demarre(d, "1-disque-seul", False), demarre(d, "2-avec-cle", True), demarre(d, "3-avec-cle", True)]
        (d / "disque.img").unlink()
    ok = resultats == {"avec": ["disque"] * 3, "temoin": ["disque", "cle", "cle"]}
    print(f"DISQUE_D_ABORD_{'OK' if ok else 'ECHEC'} {resultats}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
