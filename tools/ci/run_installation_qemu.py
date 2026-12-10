#!/usr/bin/env python3
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import uuid
import zlib
import struct
import time
from pathlib import Path

OVMF = Path(os.environ.get("BO_OVMF_DIR", "/usr/share/OVMF"))
CODE = OVMF / "OVMF_CODE_4M.fd"
VARS = OVMF / "OVMF_VARS_4M.fd"
NVME_GIO = int(os.environ.get("BO_INSTALL_NVME_GIO", "8"))
ATTENTE = int(os.environ.get("BO_INSTALL_ATTENTE_S", "600"))


def gpt_etrangere(chemin: Path, gio: int) -> None:
    secteurs = (gio << 30) // 512
    with open(chemin, "r+b") as f:
        mbr = bytearray(512)
        mbr[446 + 4] = 0xEE
        struct.pack_into("<II", mbr, 446 + 8, 1, min(secteurs - 1, 0xFFFFFFFF))
        mbr[510:512] = b"\x55\xaa"
        f.write(mbr)
        entree = bytearray(128)
        entree[0:16] = uuid.UUID("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7").bytes_le
        entree[16:32] = uuid.uuid4().bytes_le
        struct.pack_into("<QQQ", entree, 32, 2048, 2048 + (1 << 21) - 1, 0)
        entree[56:56 + 2 * 7] = "Windows".encode("utf-16-le")
        table = bytes(entree) + bytes(128 * 127)
        crc_table = zlib.crc32(table) & 0xFFFFFFFF
        premier_utilisable, dernier_utilisable = 34, secteurs - 34

        def entete(lba, autre, table_lba):
            h = bytearray(92)
            h[0:8] = b"EFI PART"
            struct.pack_into("<IIIIQQQQ", h, 8, 0x10000, 92, 0, 0, lba, autre,
                             premier_utilisable, dernier_utilisable)
            h[56:72] = uuid.uuid4().bytes_le if False else bytes(range(16))
            struct.pack_into("<QIII", h, 72, table_lba, 128, 128, crc_table)
            struct.pack_into("<I", h, 16, zlib.crc32(bytes(h)) & 0xFFFFFFFF)
            return bytes(h) + bytes(512 - 92)

        f.seek(512)
        f.write(entete(1, secteurs - 1, 2))
        f.write(table)
        f.seek((secteurs - 33) * 512)
        f.write(table)
        f.seek((secteurs - 1) * 512)
        f.write(entete(secteurs - 1, 1, secteurs - 33))


class Machine:
    def __init__(self, travail: Path, nom: str, disques: list[str], vars_fd: Path):
        self.log = travail / f"{nom}.log"
        self.sock = str(travail / f"{nom}.mon")
        self.log.write_bytes(b"")
        cmd = [
            "qemu-system-x86_64", "-machine", "q35", "-m", "3072", "-smp", "2", "-cpu", "max",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
            "-drive", f"if=pflash,format=raw,unit=1,file={vars_fd}",
            "-device", "qemu-xhci,id=xhci", "-device", "usb-kbd,bus=xhci.0",
            "-display", "none", "-no-reboot", "-serial", f"file:{self.log}",
            "-monitor", f"unix:{self.sock},server,nowait",
        ] + disques
        self.proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = None
        for _ in range(100):
            if os.path.exists(self.sock):
                break
            time.sleep(0.1)
        self.mon = socket.socket(socket.AF_UNIX)
        self.mon.connect(self.sock)
        self.mon.settimeout(2)
        try:
            self.mon.recv(4096)
        except OSError:
            pass

    def touche(self, k: str):
        self.mon.sendall(f"sendkey {k}\n".encode())
        time.sleep(0.15)
        try:
            self.mon.recv(4096)
        except OSError:
            pass

    def capture(self, chemin: str):
        self.mon.sendall(f"screendump {chemin}\n".encode())
        time.sleep(1.5)

    def texte(self, s: str):
        azerty = {"a": "q", "q": "a", "z": "w", "w": "z", "m": "semicolon"}
        for c in s.lower():
            self.touche(azerty.get(c, c))

    def contenu(self) -> str:
        return self.log.read_text(errors="replace")

    def attend(self, marque: str, delai: int = ATTENTE, mort_ok: bool = False) -> bool:
        fin = time.time() + delai
        while time.time() < fin:
            if marque in self.contenu():
                return True
            if self.proc.poll() is not None:
                return marque in self.contenu() if mort_ok else marque in self.contenu()
            time.sleep(1)
        return False

    def arrete(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()


def echec(msg: str, *machines: Machine) -> None:
    print("INSTALLATION_QEMU_ECHEC " + msg)
    for m in machines:
        print("---- fin du journal", m.log.name)
        print("\n".join(m.contenu().splitlines()[-40:]))
        m.arrete()
    sys.exit(1)


def main() -> int:
    image = Path(sys.argv[1]) / "disque-ab.img"
    if not image.is_file():
        print("INSTALLATION_QEMU_REFUSE image absente")
        return 2
    travail = Path(tempfile.mkdtemp(prefix="bo-install-"))
    usb = travail / "cle.img"
    shutil.copyfile(image, usb)
    nvme = travail / "interne.img"
    with open(nvme, "wb") as f:
        f.truncate(NVME_GIO << 30)
    etranger = "--etranger" in sys.argv
    if etranger:
        gpt_etrangere(nvme, NVME_GIO)
    vars1 = travail / "vars1.fd"
    shutil.copyfile(VARS, vars1)
    m1 = Machine(travail, "installation", [
        "-drive", f"if=none,id=cle,format=raw,file={usb}",
        "-device", "usb-storage,bus=xhci.0,drive=cle,bootindex=0",
        "-drive", f"if=none,id=interne,format=raw,file={nvme}",
        "-device", "nvme,drive=interne,serial=BO_INTERNE,bootindex=1",
    ], vars1)
    if not m1.attend("BOUCHAUD_INSTALLATEUR_ECRAN affiche=1"):
        echec("ecran d'installation jamais affiche", m1)
    time.sleep(3)
    m1.capture(str(travail / "accueil.ppm"))
    m1.touche("i")
    time.sleep(1)
    m1.capture(str(travail / "confirmation.ppm"))
    if etranger:
        m1.texte("installer")
        m1.touche("ret")
        time.sleep(2)
        if "BOUCHAUD_INSTALL_TABLE_OK" in m1.contenu():
            echec("un disque etranger a ete ecrase sans la phrase EFFACER", m1)
        m1.texte("effacer")
    else:
        m1.texte("installer")
    m1.capture(str(travail / "saisie.ppm"))
    m1.touche("ret")
    time.sleep(2)
    m1.capture(str(travail / "travail.ppm"))
    if not m1.attend("BOUCHAUD_INSTALL_GREEN"):
        echec("installation non terminee", m1)
    if not m1.attend("BOUCHAUD_INSTALLATEUR_FIN ok=1", 30):
        echec("fin d'installation non annoncee", m1)
    time.sleep(2)
    m1.touche("ret")
    if not m1.attend("BOUCHAUD_INSTALLATEUR_REDEMARRAGE", 30):
        echec("redemarrage non demande", m1)
    for _ in range(60):
        if m1.proc.poll() is not None:
            break
        time.sleep(1)
    m1.arrete()
    print("INSTALLATION_QEMU_ECRITURE_OK")

    vars2 = travail / "vars2.fd"
    shutil.copyfile(VARS, vars2)
    m2 = Machine(travail, "sans-cle", [
        "-drive", f"if=none,id=interne,format=raw,file={nvme}",
        "-device", "nvme,drive=interne,serial=BO_INTERNE,bootindex=0",
    ], vars2)
    ok = True
    for marque in ("BOUCHAUD_AB_BOOT slot=A", "SERVICED_HEALTH_COMMIT"):
        if not m2.attend(marque, 300):
            ok = False
            break
    time.sleep(8)
    texte = m2.contenu()
    verdict = ok and "BOUCHAUD_INSTALLATEUR_ECRAN" not in texte and "KERNEL PANIC" not in texte
    if verdict and "BOUCHAUD_INSTALL_SYSTEME_MONTE" not in texte:
        print("INSTALLATION_QEMU_NOTE partition d'etat non montee dans la fenetre observee")
    if not verdict:
        echec("demarrage sans la cle", m2)
    m2.arrete()
    print("INSTALLATION_QEMU_OK demarrage_sans_cle=1 etranger=%d PHYSICAL=NOT_RUN" % etranger)
    print("journaux:", travail)
    return 0


sys.exit(main())
