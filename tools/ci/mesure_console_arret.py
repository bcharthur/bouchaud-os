"""Mesure le délai hôte entre l’observation du marqueur d’arrêt et la sortie QEMU."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

MARQUEUR = rb"BOUCHAUD_SYSTEM_EXIT raison=commande_shell code=16 "
RAFALE = re.compile(rb"CONSOLE_RAFALE (\d+)/600 ={48}\r?$", re.M)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("qemu")
    p.add_argument("accel", choices=("tcg", "kvm"))
    p.add_argument("smp", type=int, choices=(1, 4))
    p.add_argument("bios", type=Path)
    p.add_argument("image", type=Path)
    p.add_argument("preuves", type=Path)
    o = p.parse_args()
    o.preuves.mkdir()
    serial = o.preuves / "serial.log"
    serial.touch()
    args = ["-enable-kvm", "-cpu", "host"] if o.accel == "kvm" else ["-cpu", "max"]
    signature = b"KVMKVMKVM" if o.accel == "kvm" else b"TCGTCGTCGTCG"
    t_arret = None
    with tempfile.TemporaryDirectory() as rep, (o.preuves / "qemu.log").open("w") as journal:
        bios = Path(rep) / "bios.bin"
        disque = Path(rep) / "arret.img"
        # Le périphérique IDE attend un nœud inscriptible. Les entrées
        # attestées restent intactes et QEMU ne reçoit que des copies.
        shutil.copyfile(o.bios, bios)
        shutil.copyfile(o.image, disque)
        commande = [o.qemu, *args, "-drive", f"format=raw,file={bios}",
                    "-drive", f"format=raw,file={disque}", "-m", "2048", "-smp", str(o.smp),
                    "-display", "none", "-no-reboot", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                    "-serial", f"file:{serial}"]
        debut = time.monotonic()
        with subprocess.Popen(commande, stdout=journal, stderr=journal) as vm:
            with serial.open("rb") as f:
                reste = b""
                while vm.poll() is None and time.monotonic() - debut < 120:
                    if t_arret is None:
                        reste += f.read()
                        if MARQUEUR in reste:
                            t_arret = time.monotonic()
                        reste = reste[-128:]
                    time.sleep(0.02)
            fin = time.monotonic()
            arret_force = vm.poll() is None
            if arret_force:
                vm.kill()
            code = vm.wait()
    texte = re.sub(rb"\x1b\[[0-9;]*m", b"", serial.read_bytes())
    trames = [int(m) for m in RAFALE.findall(texte)]
    intact = trames == list(range(1, 601))
    propre = (not arret_force and code == 33 and MARQUEUR in texte
              and b"BOUCHAUD_CPU_ISA hyperviseur=" + signature in texte
              and b"KERNEL PANIC" not in texte and b"panicked at" not in texte and intact)
    resume = {
        "code_qemu": code, "arret_force": arret_force, "arret_propre": propre,
        "rafale_intacte": intact, "lignes_rafale": len(trames), "octets_serie": serial.stat().st_size,
        "duree_totale_ms": round(1000 * (fin - debut), 1),
        "marqueur_vers_sortie_ms": round(1000 * (fin - t_arret), 1) if t_arret is not None else None,
    }
    (o.preuves / "arret.json").write_text(json.dumps(resume, indent=2) + "\n")
    print(f"{o.preuves.name} {json.dumps(resume)}")
    return 0 if propre else 1


if __name__ == "__main__":
    raise SystemExit(main())
