#!/usr/bin/env python3
import hashlib
import json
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
        if os.environ.get("BO_QEMU_KVM") == "1":
            cmd[cmd.index("-cpu"):cmd.index("-cpu") + 2] = ["-enable-kvm", "-cpu", "host"]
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


def empreinte(chemin: Path) -> str:
    h = hashlib.sha256()
    with open(chemin, "rb") as f:
        for bloc in iter(lambda: f.read(1 << 20), b""):
            h.update(bloc)
    return h.hexdigest()


def nvme_qemu(nom: str, chemin: Path, serie: str, adresse: int, amorce: int | None = None) -> list[str]:
    boot = "" if amorce is None else f",bootindex={amorce}"
    return ["-drive", f"if=none,id={nom},format=raw,file={chemin}",
            "-device", f"nvme,drive={nom},serial={serie},addr={adresse:#x}{boot}"]


def lab_nvme(image: Path) -> int:
    """BOUCHAUD_LAB_NVME_V1 : l'image `lab-nvme` n'ecrit que sur le disque dont
    le numero de serie est grave. Un disque TEMOIN, place AVANT lui sur le bus,
    doit rester identique octet pour octet d'un bout a l'autre."""
    serie = os.environ.get("BO_NVME_SERIE", "BO_INTERNE")
    travail = Path(tempfile.mkdtemp(prefix="bo-lab-nvme-"))
    usb = travail / "cle.img"
    shutil.copyfile(image, usb)
    cible = travail / "interne.img"
    with open(cible, "wb") as f:
        f.truncate(NVME_GIO << 30)
    temoin = travail / "temoin.img"
    with open(temoin, "wb") as f:
        f.truncate(1 << 30)
    gpt_etrangere(temoin, 1)
    with open(temoin, "r+b") as f:
        f.seek(1 << 20)
        f.write(os.urandom(4 << 20))
    avant = empreinte(temoin)
    cle = ["-drive", f"if=none,id=cle,format=raw,file={usb}",
           "-device", "usb-storage,bus=xhci.0,drive=cle,bootindex=0"]

    def machine(nom: str, disques: list[str]) -> Machine:
        v = travail / f"{nom}.vars"
        shutil.copyfile(VARS, v)
        return Machine(travail, nom, disques, v)

    def temoin_intact(etape: str) -> None:
        if empreinte(temoin) != avant:
            echec(f"LE DISQUE TEMOIN A CHANGE ({etape})")

    # 1. Temoin seul : l'image ne reconnait aucun disque, elle n'ecrit rien.
    m = machine("sans-cible", cle + nvme_qemu("temoin", temoin, "BO_TEMOIN", 4, 1))
    if not m.attend("BOUCHAUD_NVME_IGNORE", 300):
        echec("le disque etranger n'a pas ete ecarte", m)
    time.sleep(20)
    if "BOUCHAUD_INSTALL_TABLE_OK" in m.contenu():
        echec("installation sur un disque non autorise", m)
    m.arrete()
    temoin_intact("sans cible")
    print("LAB_NVME_REFUS_OK disque_non_autorise=ignore temoin=intact")

    # 1 bis. Coupure de courant au milieu de l'installation : la table est
    # ecrite, les systemes ne le sont pas encore. L'etape 2 doit reinstaller
    # par-dessus ce disque a moitie ecrit.
    m = machine("coupure", cle + nvme_qemu("temoin", temoin, "BO_TEMOIN", 4)
                + nvme_qemu("interne", cible, serie, 5, 1))
    if not m.attend("BOUCHAUD_INSTALLATEUR_ECRAN affiche=1"):
        echec("coupure : ecran d'installation jamais affiche", m)
    time.sleep(3)
    m.touche("i")
    time.sleep(1)
    m.texte("installer")
    m.touche("ret")
    fin = time.time() + 120
    while "BOUCHAUD_INSTALL_TABLE_OK" not in m.contenu() and time.time() < fin:
        time.sleep(0.05)
    if "BOUCHAUD_INSTALL_TABLE_OK" not in m.contenu():
        echec("coupure : la table n'a pas ete ecrite", m)
    m.proc.kill()
    m.proc.wait()
    if "BOUCHAUD_INSTALL_GREEN" in m.contenu():
        echec("coupure : l'installation s'etait deja terminee, essai non probant", m)
    temoin_intact("coupure pendant l'installation")
    print("LAB_NVME_COUPURE_OK installation_interrompue=1 temoin=intact")

    # 2. Installation, le temoin passant en premier sur le bus.
    apres_coupure = empreinte(cible)
    m = machine("installation", cle + nvme_qemu("temoin", temoin, "BO_TEMOIN", 4)
                + nvme_qemu("interne", cible, serie, 5, 1))
    if not m.attend("BOUCHAUD_INSTALLATEUR_ECRAN affiche=1"):
        echec("ecran d'installation jamais affiche", m)
    time.sleep(3)
    m.touche("i")
    time.sleep(1)
    m.texte("installer")
    m.touche("ret")
    time.sleep(2)
    if "BOUCHAUD_INSTALL_TABLE_OK" in m.contenu() or empreinte(cible) != apres_coupure:
        echec("la GPT incomplete a ete remplacee sans EFFACER", m)
    m.texte("effacer")
    m.touche("ret")
    if not m.attend("BOUCHAUD_INSTALL_GREEN"):
        echec("installation non terminee", m)
    if "BOUCHAUD_NVME_IGNORE" not in m.contenu():
        echec("le temoin n'a pas ete ecarte pendant l'installation", m)
    if not m.attend("BOUCHAUD_INSTALLATEUR_FIN ok=1", 30):
        echec("fin d'installation non annoncee", m)
    m.arrete()
    temoin_intact("installation")
    print("LAB_NVME_INSTALLATION_OK temoin=intact")

    # 3. Sans la cle, trois demarrages coupes net ; le dernier sans carte video.
    for n, extra in ((1, []), (2, []), (3, ["-vga", "none"])):
        m = machine(f"demarrage{n}", nvme_qemu("temoin", temoin, "BO_TEMOIN", 4)
                    + nvme_qemu("interne", cible, serie, 5, 0) + extra)
        for marque in ("BOUCHAUD_DISQUES_INTERNES lecture_seule=0 image=lab-nvme",
                       "BOUCHAUD_AB_BOOT slot=A", "BOUCHAUD_INSTALL_SYSTEME_MONTE",
                       "SERVICED_HEALTH_COMMIT", f"BOUCHAUD_PERSIST_DEMARRAGES n={n} "):
            if not m.attend(marque, 300):
                echec(f"demarrage {n} sans cle : {marque} absent", m)
        if extra and "BOUCHAUD_ECRAN_ABSENT" not in m.contenu():
            echec("demarrage sans ecran : la machine avait un ecran, essai non probant", m)
        if "BOUCHAUD_BLACKBOX_NVME " not in m.contenu():
            echec(f"demarrage {n} : boite noire du disque interne absente", m)
        # Le deuxieme demarrage vit assez longtemps pour un point de controle
        # periodique (45 s) : c'est lui qu'on doit relire apres la coupure.
        time.sleep(60 if n == 2 else 8)
        texte = m.contenu()
        if "KERNEL PANIC" in texte or "BOUCHAUD_INSTALLATEUR_ECRAN" in texte:
            echec(f"demarrage {n} sans cle : panique ou installateur", m)
        m.arrete()  # coupure, pas extinction
        temoin_intact(f"demarrage {n}")
        print(f"LAB_NVME_DEMARRAGE_OK n={n} sans_cle=1 sans_ecran={int(bool(extra))} temoin=intact")

    # 4. La boite noire, relue de l'exterieur apres trois coupures.
    sortie = travail / "boite-noire"
    extracteur = Path(__file__).resolve().parent.parent / "reference" / "extract-blackbox.py"
    r = subprocess.run([sys.executable, str(extracteur), "--image", str(cible), "--output", str(sortie)],
                       capture_output=True, text=True)
    bilan = r.stdout.strip()
    if r.returncode != 0 or "OK: " not in bilan:
        echec("boite noire illisible : " + (bilan + r.stderr)[-600:])
    sessions = json.loads((sortie / "manifest.json").read_text())["sessions"]
    controles = max(int(x.get("checkpoints") or 0) for x in sessions)
    if controles < 1:
        echec("boite noire : aucun point de controle relu\n" + bilan[-600:])
    print(f"LAB_NVME_BOITE_NOIRE_OK sessions={len(sessions)} points_de_controle={controles}")

    print("LAB_NVME_QEMU_OK demarrages=3 temoin=intact PHYSICAL=NOT_RUN")
    print("journaux:", travail)
    return 0


def main() -> int:
    image = Path(sys.argv[1]) / "disque-ab.img"
    if not image.is_file():
        print("INSTALLATION_QEMU_REFUSE image absente")
        return 2
    if "--lab-nvme" in sys.argv:
        return lab_nvme(image)
    travail = Path(tempfile.mkdtemp(prefix="bo-install-"))
    usb = travail / "cle.img"
    shutil.copyfile(image, usb)
    nvme = travail / "interne.img"
    with open(nvme, "wb") as f:
        f.truncate(NVME_GIO << 30)
    # --sata : le meme parcours, le disque interne derriere un controleur AHCI.
    controleur = "ide-hd,drive=interne,bus=ide.0" if "--sata" in sys.argv else "nvme,drive=interne"
    # --mbr : un vieux Windows, dont le disque n'a pas de table GPT.
    mbr = "--mbr" in sys.argv
    milieu = "--donnees-milieu" in sys.argv
    etranger = "--etranger" in sys.argv or mbr or milieu
    if milieu:
        with nvme.open("r+b") as f:
            f.seek(nvme.stat().st_size // 2)
            f.write(b"donnees a conserver")
        avant = empreinte(nvme)
    elif mbr:
        secteur = bytearray(512)
        struct.pack_into("<BBBBBBBBII", secteur, 446, 0x80, 32, 33, 0, 7, 254, 255, 255, 2048, (NVME_GIO << 21) - 4096)
        secteur[510:512] = b"\x55\xaa"
        with open(nvme, "r+b") as f:
            f.write(secteur)
    elif etranger:
        gpt_etrangere(nvme, NVME_GIO)
    vars1 = travail / "vars1.fd"
    shutil.copyfile(VARS, vars1)
    m1 = Machine(travail, "installation", [
        "-drive", f"if=none,id=cle,format=raw,file={usb}",
        "-device", "usb-storage,bus=xhci.0,drive=cle,bootindex=0",
        "-drive", f"if=none,id=interne,format=raw,file={nvme}",
        "-device", controleur + ",serial=BO_INTERNE,bootindex=1",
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
        if milieu and empreinte(nvme) != avant:
            echec("disque modifie avant EFFACER", m1)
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
        "-device", controleur + ",serial=BO_INTERNE,bootindex=0",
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
        verdict = False
    if not verdict:
        echec("demarrage sans la cle", m2)
    if not m2.attend("BOUCHAUD_PERSIST_DEMARRAGES n=1 ", 60):
        echec("les donnees ne sont pas ecrites sur le disque", m2)
    m2.proc.kill()
    m2.proc.wait()
    # La meme machine, apres une coupure : elle se souvient.
    m3 = Machine(travail, "retour", [
        "-drive", f"if=none,id=interne,format=raw,file={nvme}",
        "-device", controleur + ",serial=BO_INTERNE,bootindex=0",
    ], vars2)
    if not m3.attend("BOUCHAUD_PERSIST_DEMARRAGES n=2 ", 300) or "KERNEL PANIC" in m3.contenu():
        echec("les donnees n'ont pas survecu a une coupure", m3)
    m3.arrete()
    print("INSTALLATION_QEMU_OK demarrage_sans_cle=1 donnees_gardees=1 sata=%d etranger=%d PHYSICAL=NOT_RUN" % ("--sata" in sys.argv, etranger))
    print("journaux:", travail)
    return 0


sys.exit(main())
