#!/usr/bin/env python3
"""BOUCHAUD_CLE_USB_TEST_V1 : aucune commande de stockage ne contourne la regle.

La regle (`src/drivers/api/stockage_regle.rs`) ne vaut que si TOUTE commande
passe par elle. Ce garde verifie, sur les sources :

  1. ATA : `outb(COMMAND` n'apparait qu'UNE fois dans tout `src/`, dans
     `emet_commande`, apres `ecriture_interne::ata(` ; aucun port de commande
     ATA en dur (`0x1F7`, `0x177`) n'est ECRIT ailleurs ;
     SATA (AHCI) : le registre CI n'est ecrit que dans `Disque::emet`, apres la
     meme regle, et une image de laboratoire n'ouvre jamais ce disque ;
  2. NVMe : l'entree de soumission n'est ecrite (`write_volatile(emplacement`)
     que dans `File::pose`, apres `ecriture_interne::nvme(` ; `admin` y est
     deduit de l'identifiant de la file (`admin: file == 0`), jamais passe a
     part ; `pose` n'est appelee qu'a travers `emet` et `soumet_es` ;
  3. NVMe : un echec de soumission rend l'identifiant (`jamais_pose`) ;
  4. USB : `encode_cbw(` n'apparait qu'aux deux transports (volume et boite
     noire), chacun APRES `ecriture_interne::scsi(` dans la meme fonction ;
     l'identite est etablie AVANT la sonde de vidange du montage ;
  5. `cle-usb-test` et `banc-ecriture-interne` ne sont pas dans `default` ;
     la sonde n'est compilee que derriere `banc-ecriture-interne` et refuse
     de tourner hors d'une VM QEMU ;
  6. le banc QEMU juge de l'exterieur (trace QEMU, empreintes) et a son
     temoin ;
  7. `lab-nvme` : hors de `default`, exclusif de `cle-usb-test` ; un disque non
     reconnu est abandonne AVANT toute file d'entree-sortie ; l'installateur
     refuse avant d'ouvrir le disque ; les metadonnees A/B, preuve d'une
     installation terminee, sont ecrites APRES les systemes ;
  8. BOUCHAUD_CLE_ACCORD_V1 : l'accord d'ecriture sur une cle USB n'existe que
     dans `avec_la_cle`, pose juste avant la commande et retire juste apres,
     sous le jeton du controleur ; il ne vaut que pour un support amovible ;
     seul `src/fs/cle_usb.rs` peut le demander, et jamais avant d'avoir
     verifie que la cle ne porte pas de systeme.

Fail-closed ; chaque regle a son temoin negatif (une mutation des sources
qui doit faire rougir le garde).
"""
from __future__ import annotations

import re
import sys
import tempfile
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
ATA = "src/drivers/block/ata.rs"
AHCI = "src/drivers/block/ahci.rs"
INTERNE = "src/drivers/block/interne.rs"
NVME = "src/drivers/block/nvme.rs"
XHCI = "src/drivers/usb/xhci_active.rs"
BBX = "src/drivers/usb/blackbox_storage.rs"
SONDE = "src/platform/pc/sonde_ecriture_interne.rs"
PCMOD = "src/platform/pc/mod.rs"
CARGO = "Cargo.toml"
BANC = "tools/ci/run_cle_usb_test.sh"
ECRITURE = "src/drivers/api/ecriture_interne.rs"
INSTALL = "src/platform/pc/installation.rs"
CLE = "src/fs/cle_usb.rs"
UPDATE = "src/kernel/update/mod.rs"
FICHIERS = (ATA, AHCI, INTERNE, NVME, XHCI, BBX, SONDE, PCMOD, CARGO, BANC, ECRITURE, INSTALL, CLE, UPDATE)


def sans_commentaires(t: str) -> str:
    return "\n".join(l.split("//", 1)[0] for l in t.splitlines())


def corps(texte: str, signature: str) -> str | None:
    """Le corps de la fonction dont la ligne de signature contient `signature`."""
    i = texte.find(signature)
    if i < 0:
        return None
    j = texte.find("{", i)
    profondeur = 0
    for k in range(j, len(texte)):
        if texte[k] == "{":
            profondeur += 1
        elif texte[k] == "}":
            profondeur -= 1
            if profondeur == 0:
                return texte[j : k + 1]
    return None


def avant(corps_fn: str, garde: str, action: str) -> bool:
    g, a = corps_fn.find(garde), corps_fn.find(action)
    return 0 <= g < a


def verifie(racine: Path, tout_src: bool = True) -> list[str]:
    fautes: list[str] = []
    try:
        t = {f: (racine / f).read_text(encoding="utf-8") for f in FICHIERS}
    except OSError as e:
        return [f"lecture impossible : {e}"]
    s = {f: sans_commentaires(v) for f, v in t.items()}

    # 1. ATA
    sources = list((racine / "src").rglob("*.rs")) if tout_src else [racine / f for f in FICHIERS if f.endswith(".rs")]
    commandes = 0
    for f in sources:
        rel = f.relative_to(racine).as_posix()
        texte = sans_commentaires(f.read_text(encoding="utf-8", errors="replace"))
        n = texte.count("outb(COMMAND")
        commandes += n
        if n and rel != ATA:
            fautes.append(f"{rel} : ecrit le registre de commande ATA hors de {ATA}")
        if re.search(r"outb\(\s*0x(1[fF]7|177)\b", texte):
            fautes.append(f"{rel} : ecrit un port de commande ATA en dur")
    if commandes != 1:
        fautes.append(f"`outb(COMMAND` apparait {commandes} fois (attendu : 1, dans emet_commande)")
    emet = corps(s[ATA], "unsafe fn emet_commande(")
    if not emet or not avant(emet, "ecriture_interne::ata(", "outb(COMMAND"):
        fautes.append(f"{ATA} : emet_commande n'interroge pas la regle avant d'ecrire la commande")

    ahci = corps(s[AHCI], "fn emet(")
    if s[AHCI].count("CI, 1") != 1 or not ahci or not avant(ahci, "ecriture_interne::ata(commande, lba)", "CI, 1"):
        fautes.append(f"{AHCI} : une commande SATA part sans interroger la regle")
    if "Politique::Libre) && ahci::bring_up()" not in s[INTERNE] or "ahci::bring_up()" in "".join(s[f] for f in s if f != INTERNE):
        fautes.append(f"{INTERNE} : une image de laboratoire ouvrirait un disque SATA")

    # 2-3. NVMe
    if s[NVME].count("write_volatile(emplacement") != 1:
        fautes.append(f"{NVME} : entree de soumission ecrite hors de File::pose")
    pose = corps(s[NVME], "unsafe fn pose(&mut self, sqe: &Sqe)")
    if not pose or not avant(pose, "ecriture_interne::nvme(self.admin, sqe)", "write_volatile(emplacement"):
        fautes.append(f"{NVME} : File::pose n'interroge pas la regle avant de poser l'entree")
    if "admin: file == 0," not in s[NVME]:
        fautes.append(f"{NVME} : `admin` n'est pas deduit de l'identifiant de la file")
    # `sq.pose(` : les deux appelants ; `soumission.pose()` est l'anneau.
    appels = re.findall(r"\bsq\.pose\(", s[NVME])
    if len(appels) != 2:
        fautes.append(f"{NVME} : File::pose appelee {len(appels)} fois (attendu : emet et soumet_es)")
    emet_es = corps(s[NVME], "fn emet_es(")
    if not emet_es or "jamais_pose(cid)" not in emet_es:
        fautes.append(f"{NVME} : un echec de soumission ne rend pas l'identifiant (jamais_pose)")

    # 4. USB
    cbw = 0
    for f in sources:
        rel = f.relative_to(racine).as_posix()
        n = sans_commentaires(f.read_text(encoding="utf-8", errors="replace")).count("encode_cbw(")
        if n and rel not in (XHCI, BBX, "src/drivers/usb/stockage/decodage.rs"):
            fautes.append(f"{rel} : code un CBW hors des deux transports")
        cbw += n if rel in (XHCI, BBX) else 0
    if cbw != 2:
        fautes.append(f"`encode_cbw(` appele {cbw} fois (attendu : 2)")
    une = corps(s[XHCI], "fn bot_commande_une_fois(")
    if not une or not avant(une, "ecriture_interne::scsi(", "encode_cbw("):
        fautes.append(f"{XHCI} : bot_commande_une_fois code le CBW sans interroger la regle")
    bb = corps(s[BBX], "fn blackbox_bot_en_place(")
    if not bb or not avant(bb, "ecriture_interne::scsi(", "encode_cbw("):
        fautes.append(f"{BBX} : la boite noire code le CBW sans interroger la regle")
    dem = corps(s[XHCI], "fn demarre_stockage(")
    if not dem or not avant(dem, "etablit_identite_stockage(", "stockage_vidange("):
        fautes.append(f"{XHCI} : l'identite n'est pas etablie avant la sonde de vidange")
    part = corps(s[BBX], "fn blackbox_find_partition(")
    if not part or "etablit_identite(" not in part:
        fautes.append(f"{BBX} : la boite noire n'etablit pas l'identite du support")

    # 5. Options et sonde
    m = re.search(r"^default\s*=\s*\[([^\]]*)\]", s[CARGO], re.M)
    if not m or re.search(r"cle-usb-test|banc-ecriture-interne", m.group(1)):
        fautes.append(f"{CARGO} : cle-usb-test ou banc-ecriture-interne dans default")
    for option in ("cle-usb-test = []", "banc-ecriture-interne = []"):
        if option not in s[CARGO]:
            fautes.append(f"{CARGO} : option `{option}` absente")
    if not re.search(r'#\[cfg\(feature = "banc-ecriture-interne"\)\]\s*pub mod sonde_ecriture_interne;', s[PCMOD]):
        fautes.append(f"{PCMOD} : la sonde n'est pas derriere banc-ecriture-interne")
    cmd = corps(s[SONDE], "pub fn commande()")
    if not cmd or not avant(cmd, "if !sous_qemu()", "ata::write("):
        fautes.append(f"{SONDE} : la sonde ne refuse pas de tourner hors d'une VM QEMU")
    for f, fn in ((ATA, "pub fn sonde_brute("), (NVME, "pub fn sonde_brute("), (XHCI, "pub fn sonde_scsi(")):
        i = s[f].find(fn)
        if i < 0 or '#[cfg(feature = "banc-ecriture-interne")]' not in s[f][max(0, i - 120) : i]:
            fautes.append(f"{f} : `{fn}` n'est pas derriere banc-ecriture-interne")

    # 6. Banc
    for motif in ("-trace events=", "ide_bus_exec_cmd", "pci_nvme_io_cmd", "scsi_req_parsed",
                  "BOOT_TEMOIN", "le banc est aveugle", "sha256sum"):
        if motif not in t[BANC]:
            fautes.append(f"{BANC} : `{motif}` absent (juge exterieur ou temoin)")

    # 7. LAB NVMe
    if m and "lab-nvme" in m.group(1):
        fautes.append(f"{CARGO} : lab-nvme dans default")
    if not re.search(r'#\[cfg\(all\(feature = "cle-usb-test", feature = "lab-nvme"\)\)\]\s*compile_error!', s[ECRITURE]):
        fautes.append(f"{ECRITURE} : cle-usb-test et lab-nvme ne sont plus exclusifs")
    init = corps(s[NVME], "fn initialise(dev: PciDevice)")
    if not init or not avant(init, 'return Err("disque-non-autorise")', "commande_nombre_de_files("):
        fautes.append(f"{NVME} : un disque non autorise n'est pas abandonne avant les files d'E/S")
    if not init or "!= crate::drivers::ecriture_interne::Identite::Autorisee" not in init:
        fautes.append(f"{NVME} : l'identite du disque n'est plus exigee")
    inst = corps(s[INSTALL], "pub fn installe(")
    if not inst or not avant(inst, "if !crate::drivers::ecriture_interne::disque_interne_inscriptible()", "DisqueInterne::ouvre()"):
        fautes.append(f"{INSTALL} : l'installateur ouvre le disque sans verifier qu'il est inscriptible")
    if not inst or not avant(inst, "Etape::Recovery", "ecrit_meta("):
        fautes.append(f"{INSTALL} : les metadonnees A/B sont ecrites avant la fin de l'installation")

    # 8. L'accord de la personne sur une cle USB
    cle = corps(s[XHCI], "fn avec_la_cle(") or ""
    if not re.search(r"\.accord = ecrit;\s*let ok = action\([^)]*\);\s*c\.stockages\[i\]\.accord = false;", cle):
        fautes.append(f"{XHCI} : l'accord n'est pas pose et retire autour de la seule commande demandee")
    if len(re.findall(r"\.accord = ", s[XHCI])) != 2 or len(re.findall(r"accord: true", s[XHCI])):
        fautes.append(f"{XHCI} : l'accord est pose ailleurs que dans avec_la_cle")
    if "avec_accord(st.accord && st.amovible)" not in s[XHCI]:
        fautes.append(f"{XHCI} : l'accord vaut pour un support non amovible")
    for f in sources:
        rel = f.relative_to(racine).as_posix()
        texte = sans_commentaires(f.read_text(encoding="utf-8", errors="replace"))
        if rel not in (XHCI, CLE) and re.search(r"\bcle_(ecrit|vidange)\(", texte):
            fautes.append(f"{rel} : ecrit sur une cle USB hors de {CLE}")
        if rel != "src/drivers/api/stockage_regle.rs" and "Identite::Accordee" in texte:
            fautes.append(f"{rel} : fabrique un accord d'ecriture")
    inscriptible = corps(s[CLE], "fn inscriptible(") or ""
    if "amovible" not in inscriptible or "systeme" not in inscriptible or "SystemeBouchaud" not in inscriptible:
        fautes.append(f"{CLE} : `inscriptible` n'ecarte plus un disque fixe ou une cle systeme")
    if ("if effacer && autre_systeme(&mut cle) => Ok(())" not in inscriptible
            or s[CLE].count("inscriptible(numero, true)") != 1 or s[CLE].count(", true)?;\n    let mut cle = Cle::pour_ecrire") != 1
            or "inscriptible(m.numero, false)?" not in s[CLE]):
        fautes.append(f"{CLE} : un systeme Bouchaud cede ailleurs que devant un formatage demande")
    autre = corps(s[CLE], "fn autre_systeme(") or ""
    interne = corps(s[UPDATE], "fn meta_du_disque_interne(") or ""
    if "meta_du_disque_interne()" not in autre or "== Some(false)" not in autre or "volume == Volume(2)" not in interne:
        fautes.append(f"{CLE} : rien ne prouve plus que la cle n'est pas celle du demarrage")
    for fn in ("fn formate_la_cle(", "fn modifie("):
        c = corps(s[CLE], fn)
        if not c or not avant(c, "inscriptible(", "Cle::pour_ecrire("):
            fautes.append(f"{CLE} : `{fn}` ouvre la cle en ecriture sans `inscriptible`")
    if len(re.findall(r"\bCle::pour_ecrire\(", s[CLE])) != 2:
        fautes.append(f"{CLE} : la cle est ouverte en ecriture ailleurs que dans formate_la_cle et modifie")
    return fautes


NEGATIFS = [
    # 8. Accord
    (XHCI, "            c.stockages[i].accord = false;\n", ""),
    (XHCI, "avec_accord(st.accord && st.amovible)", "avec_accord(st.accord)"),
    (CLE, "    inscriptible(numero, true)?;\n", ""),
    (CLE, "    inscriptible(m.numero, false)?;", "    inscriptible(m.numero, true)?;"),
    (CLE, "if effacer && autre_systeme(&mut cle) => Ok(())", "if effacer => Ok(())"),
    (CLE, "== Some(false))", "!= Some(true))"),
    (UPDATE, "(m.support.volume == Volume(2)).then_some(", "Some("),
    (SONDE, "fn sous_qemu() -> bool {", "fn e() { crate::drivers::xhci_active::cle_ecrit(1, 512, 0, &[0; 512]); }\nfn sous_qemu() -> bool {"),
    # 1. ATA
    (ATA, "    if !crate::drivers::ecriture_interne::ata(commande, lba) {\n        return false;\n    }\n", ""),
    (ATA, "fn flush(drive: Drive) -> bool {", "fn flush_contourne(drive: Drive) { unsafe { outb(COMMAND, 0xE7) } }\nfn flush(drive: Drive) -> bool {"),
    (SONDE, "fn sous_qemu() -> bool {", "fn port() { unsafe { crate::arch::x86_64::ports::outb(0x1F7, 0x30) } }\nfn sous_qemu() -> bool {"),
    (AHCI, "        if !crate::drivers::ecriture_interne::ata(commande, lba) {\n            return false;\n        }\n", ""),
    (INTERNE, "Politique::Libre) && ahci", "Politique::Libre) || ahci"),
    # 2-3. NVMe
    (NVME, "        if !crate::drivers::ecriture_interne::nvme(self.admin, sqe) {\n            return Err(\"refus-cle-usb-test\");\n        }\n", ""),
    (NVME, "        admin: file == 0,", "        admin: true,"),
    (NVME, "        cid_jamais_pose(cid);\n        return Err(raison);", "        return Err(raison);"),
    (NVME, "/// Pose une commande d'entree-sortie et sonne.", "fn contourne(sq: &mut File, s: &Sqe) { unsafe { let _ = sq.pose(s); } }\n/// Pose une commande d'entree-sortie et sonne."),
    # 4. USB
    (XHCI, "    if !crate::drivers::ecriture_interne::scsi(st.identite.avec_accord(st.accord && st.amovible), cdb) {\n        return Err(REFUS_CLE_USB_TEST);\n    }\n", ""),
    (BBX, "    if !crate::drivers::ecriture_interne::scsi(storage.identite, cdb) {\n        return Err(REFUS_CLE_USB_TEST);\n    }\n", ""),
    (XHCI, "    etablit_identite_stockage(controller, device, index);\n    let sonde = stockage_vidange(", "    let sonde = stockage_vidange("),
    (SONDE, "fn sous_qemu() -> bool {", "fn cbw(c: &mut [u8; 31]) { crate::drivers::xhci_active::stockage::encode_cbw(c, 0, 0, false, 0, &[0x2A]); }\nfn sous_qemu() -> bool {"),
    # 5. Options et sonde
    (CARGO, 'default = ["legacy-boot"]', 'default = ["legacy-boot", "cle-usb-test"]'),
    (PCMOD, '#[cfg(feature = "banc-ecriture-interne")]\npub mod sonde_ecriture_interne;', "pub mod sonde_ecriture_interne;"),
    (SONDE, "    if !sous_qemu() {", "    if false && !sous_qemu() {"),
    # 6. Banc
    (BANC, "-trace events=", "-no-trace="),
    (BANC, "le banc est aveugle", "rien"),
    # 7. LAB NVMe
    (CARGO, 'default = ["legacy-boot"]', 'default = ["legacy-boot", "lab-nvme"]'),
    (ECRITURE, "compile_error!(\"cle-usb-test et lab-nvme", "const _: &str = (\"cle-usb-test et lab-nvme"),
    (NVME, '        return Err("disque-non-autorise");\n', ""),
    (NVME, "!= crate::drivers::ecriture_interne::Identite::Autorisee", "== crate::drivers::ecriture_interne::Identite::Autorisee"),
    (INSTALL, "    if !crate::drivers::ecriture_interne::disque_interne_inscriptible() {", "    if false {"),
    (INSTALL, "    progres(Etape::SlotA);", "    ecrit_meta(&mut disque, pose.meta.0, taille_bloc, &meta)?;\n    progres(Etape::SlotA);"),
]


def temoins() -> str | None:
    for n, (f, a, b) in enumerate(NEGATIFS, 1):
        with tempfile.TemporaryDirectory() as d:
            racine = Path(d)
            for rel in FICHIERS:
                (racine / rel).parent.mkdir(parents=True, exist_ok=True)
                (racine / rel).write_text((RACINE / rel).read_text(encoding="utf-8"), encoding="utf-8")
            texte = (racine / f).read_text(encoding="utf-8")
            if a not in texte:
                return f"temoin {n} : motif introuvable dans {f}"
            (racine / f).write_text(texte.replace(a, b, 1), encoding="utf-8")
            if not verifie(racine, tout_src=False):
                return f"temoin negatif {n} ne rougit pas -- garde inoperant"
    return None


def main() -> int:
    fautes = verifie(RACINE)
    for f in fautes:
        print("ecriture interne :", f)
    if fautes:
        return 1
    t = temoins()
    if t:
        print("ecriture interne :", t)
        return 1
    print(f"ECRITURE_INTERNE_OK negatifs={len(NEGATIFS)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
