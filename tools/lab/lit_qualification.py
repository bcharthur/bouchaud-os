#!/usr/bin/env python3
"""BOUCHAUD_QUALIFICATION_PHYSIQUE_V1 -- lit le resultat de /etc/bouchaud/qualification-physique.sh.

    lit_qualification.py TEXTE            texte copie de l'ecran du Trigkey, ou journal de telemetrie
    lit_qualification.py --autotest       verifie le lecteur lui-meme

Chaque controle vaut PASS, FAIL ou NOT_RUN. NOT_RUN n'est JAMAIS PASS : une etape dont on ne trouve
pas la trace reste NOT_RUN. Code de sortie : 0 si aucun FAIL et aucun NOT_RUN, 1 si un FAIL,
2 si incomplet (au moins un NOT_RUN, aucun FAIL).
"""
import re
import sys

def controles(t: str):
    def a(rx):
        return re.search(rx, t) is not None
    r = []
    def ajoute(nom, pass_, fail, niveau="PHYSICAL"):
        r.append((nom, "PASS" if pass_ else ("FAIL" if fail else "NOT_RUN"), niveau))

    ajoute("script termine", a(r"QUAL_FIN"), False)
    # Wi-Fi : etape atteinte par le pilote iwx.
    ajoute("Wi-Fi : carte AX200 detectee", a(r"AX200 present"), a(r"AX200 absent"))
    ajoute("Wi-Fi : firmware lu et analyse", a(r"firmware ok : \d+ octets"), a(r"wifi: firmware (absent|invalide)"))
    ajoute("Wi-Fi : firmware execute (ALIVE)", a(r"etape=(Alive|Pret)\b"), a(r"ECHEC=.*(ALIVE|firmware|demarrage|nic_init|lancement)"))
    ajoute("Wi-Fi : init complete et adresse MAC lue", a(r"etape=Pret"), a(r"etape=Alive.*ECHEC="))
    ajoute("Wi-Fi : balayage (au moins un reseau)", a(r"\b[1-9]\d* reseau\(x\)"), a(r"wifi: scan"))
    ajoute("Wi-Fi : connexion (wifi connecte SSID mot-de-passe)", a(r"connecte a .+ canal \d+"), a(r"wifi: connexion"))
    ajoute("Wi-Fi : adresse IP obtenue (netetat)", a(r"\b(inet|ip)\S*[: =]+\d+\.\d+\.\d+\.\d+") and a(r"iwx-wifi"), False)
    # Bluetooth.
    ajoute("Bluetooth : controleur USB detecte", a(r"etape=(Detecte|VersionLue|FirmwareCharge|Operationnel|Amorce)\b"), a(r"aucun controleur Bluetooth"))
    ajoute("Bluetooth : firmware charge, controleur operationnel", a(r"etape=(Operationnel|Amorce)\b"), a(r"ECHEC=.*(firmware|reenumere|envoi)"))
    ajoute("Bluetooth : amorce HCI (adresse lue)", a(r"etape=Amorce"), a(r"amorce HCI"))
    ajoute("Bluetooth : scan LE", a(r"\d+ peripherique\(s\)"), a(r"bluetooth: scan"))
    # CPU.
    m = re.search(r"CPU_PARTAGE_(OK|ECHEC|NON_JUGE)", t)
    ajoute("CPU : partage proportionnel (nice 0/5/10)", bool(m and m.group(1) == "OK"), bool(m and m.group(1) == "ECHEC"))
    if m and m.group(1) == "NON_JUGE":
        r[-1] = ("CPU : partage proportionnel (nice 0/5/10) -- multi-coeur, conformite non jugee", "NOT_RUN", "PHYSICAL")
    return r

def rapport(t: str):
    r = controles(t)
    for nom, etat, niveau in r:
        print(f"  {etat:8} {nom}")
    fails = sum(1 for _, e, _ in r if e == "FAIL")
    nr = sum(1 for _, e, _ in r if e == "NOT_RUN")
    print(f"QUALIFICATION_PHYSIQUE pass={sum(1 for _, e, _ in r if e == 'PASS')} fail={fails} not_run={nr}")
    return 1 if fails else (2 if nr else 0)

def autotest() -> int:
    ok = ("QUAL_DEBUT\nAX200 present : pci 02:00.0\nfirmware ok : 1368096 octets\netape=Pret mac=00:11:22\n"
          "connecte a Maison (aa:bb:cc:dd:ee:ff, canal 6, -50 dBm)\niwx-wifi inet 192.168.1.5\netape=Amorce hci=11\n4 reseau(x)\n3 peripherique(s)\nCPU_PARTAGE_OK\nQUAL_FIN\n")
    assert rapport(ok) == 0
    assert rapport(ok.replace("etape=Pret", "etape=Alive ECHEC=INIT_COMPLETE")) == 1
    assert rapport("QUAL_DEBUT\n") == 2, "sans trace, NOT_RUN et jamais PASS"
    assert rapport(ok.replace("CPU_PARTAGE_OK", "CPU_PARTAGE_NON_JUGE")) == 2
    print("LIT_QUALIFICATION_AUTOTEST_OK")
    return 0

if __name__ == "__main__":
    if sys.argv[1:] == ["--autotest"]:
        sys.exit(autotest())
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(rapport(open(sys.argv[1], errors="replace").read()))
