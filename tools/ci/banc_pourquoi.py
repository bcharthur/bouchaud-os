#!/usr/bin/env python3
"""« Pourquoi ce fichier a change ? », « qui a utilise Internet ? » (BOUCHAUD_POURQUOI_V1).

  1. un programme ecrit un document, un autre parle a un serveur : `pourquoi` nomme
     chacun, avec ce qu'il a ecrit ou echange ;
  2. un fichier enregistre par renommage, comme le font les editeurs, est suivi ;
  3. une liste trop longue pour rester en memoire se relit entiere ;
  4. ni les fichiers caches, ni ce qui n'est pas a la personne n'y sont ;
  5. QEMU est tue : au demarrage suivant, les reponses sont les memes, et la page
     Historique des Reglages s'ouvre dessus (01-reglages.png).

Niveau de preuve : QEMU, jamais PHYSICAL.
Sortie : BANC_POURQUOI_OK, ou BANC_POURQUOI_ECHEC (code 1).
"""
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_effacement as eff  # noqa: E402
from banc_assistant import RACINE  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from run_atelier_durable import disque  # noqa: E402

DOCS = "/home/atelier/Documents"
PROGRAMME = r"""
#include <arpa/inet.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>
static int ecrit(const char *c) { FILE *f = fopen(c, "w"); if (!f) return 1; fputs("bonjour\n", f); return fclose(f); }
int main(int n, char **a) {
    if (strstr(a[0], "Plume")) {
        mkdir("/home/atelier", 0755); mkdir("DOCS", 0755);
        int r = ecrit("DOCS/lettre.txt") | ecrit("DOCS/.brouillon") | ecrit("/tmp/essai.txt") | ecrit("DOCS/rapport.txt.tmp");
        return r | rename("DOCS/rapport.txt.tmp", "DOCS/rapport final.txt");
    }
    if (strstr(a[0], "Copiste")) {
        /* Assez de documents pour que la liste depasse 64 Kio, ou elle reste sur le disque. */
        char c[256];
        for (int i = 0; i < 900; i++) {
            snprintf(c, sizeof c, "DOCS/un document au nom assez long pour remplir la liste, numero %d.txt", i);
            if (ecrit(c)) return 1;
            if (i % 100 == 99) sleep(3);
        }
        return 0;
    }
    if (strstr(a[0], "Attente")) {
        for (int i = 0; i < 200 && access("DOCS/lettre.txt", F_OK); i++) usleep(100000);
        return access("DOCS/lettre.txt", F_OK);
    }
    int s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in d = { .sin_family = AF_INET, .sin_port = htons(atoi(a[1])) };
    inet_pton(AF_INET, "10.0.2.2", &d.sin_addr);
    if (connect(s, (void *)&d, sizeof d)) return 1;
    char t[4096]; long recus = 0, k;
    write(s, "donne", 5);
    while ((k = read(s, t, sizeof t)) > 0) recus += k;
    printf("PIGEON recus=%ld\n", recus);
    return 0;
}
""".replace("DOCS", DOCS)


class Banc(eff.Banc):
    PERIPHERIQUES = ("-netdev", "user,id=r", "-device", "e1000,netdev=r")

    def construit(self):
        self.serveur = socket.create_server(("127.0.0.1", 0))

        def sert():
            while True:
                try:
                    c, _ = self.serveur.accept()
                except OSError:
                    return
                with c:
                    c.recv(64)
                    c.sendall(b"x" * 25_000)

        threading.Thread(target=sert, daemon=True).start()
        port = self.serveur.getsockname()[1]
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        source = self.sortie / "essai.c"
        source.write_text(PROGRAMME)
        for nom in ("Plume", "Pigeon", "Attente", "Copiste"):
            subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin" / nom), str(source)], check=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        self.nvme = self.sortie / "nvme.img"
        self.nvme.unlink(missing_ok=True)
        disque(self.nvme)
        self.disque = self.sortie / "disque.img"
        self.scene(f"/bin/Plume\n/bin/Pigeon {port}\n", "/bin/Copiste\n")

    def scene(self, avant: str, apres: str = ""):
        questions = "".join(f"echo Q{i}\npourquoi {q}\n" for i, q in enumerate((f"{DOCS}/lettre.txt", f"{DOCS}/rapport final.txt", "", "internet", "internet hier", "/bin/Plume")))
        (self.sortie / "scen/autorun").write_text(f"{avant}/bin/Attente\n{questions}echo Q9\n{apres}export BO_ATELIER_OUVRE=8\nexport VISUELS_PAGE=historique\ndesktop\n")
        subprocess.run(["./mkdisk.sh", str(self.sortie / "scen")], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def reponse(self, i: int) -> str:
        """Ce que le terminal a dit entre deux questions."""
        t = self.texte()
        m = re.search(rf"^Q{i}\s*$(.*?)^Q\d\s*$", re.sub(r"\x1b\[[0-9;]*m", "", t), re.S | re.M)
        return m.group(1) if m else ""

    def juge(self, quand: str, dernier: str):
        self.exige(self.attend(r"(?m)^Q9\s*$", self.o.attente_boot) is not None, f"{quand}, les questions ont leur reponse")
        self.exige("Plume l'a modifié" in self.reponse(0), "Plume a ecrit la lettre")
        self.exige("Plume l'a modifié" in self.reponse(1), "et le rapport, enregistre par renommage")
        recents = self.reponse(2)
        self.exige(dernier in recents, "les derniers documents sont la")
        self.exige(".brouillon" not in recents and "/tmp/" not in recents and ".tmp" not in recents, "pas ce qui est cache, ni hors du dossier personnel")
        self.exige(re.search(r"Pigeon : 2[56] Ko reçus, \d+ o envoyés\s+votre réseau local", self.reponse(3)) is not None, "Pigeon a parle au reseau, et combien")
        self.exige("aucun programme" in self.reponse(4), "hier, personne")
        self.exige("pas un de vos documents" in self.reponse(5), "un fichier du systeme n'est pas un document")

    def joue(self):
        self.juge("au premier demarrage", "rapport final.txt : Plume")
        self.exige(self.attend(r"PROCESS_EXIT .*image=/bin/Copiste code=0", 120) is not None, "Copiste ecrit 900 documents")
        # Range par le bureau, puis ecrit par le journal du dossier personnel.
        time.sleep(35)
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()) and "POURQUOI_NON_ECRIT" not in self.texte(), "aucune panique, tout est ecrit")
        self.arrete()
        self.scene("echo Q7\npourquoi\necho Q8\n")
        self.demarre()
        self.juge("apres l'arret brutal", "numero 899.txt : Copiste")
        tot = self.reponse(7)
        self.exige("n'est pas ouvert" in tot or "numero 899.txt : Copiste" in tot, "avant la relecture du disque, il le dit au lieu de repondre « rien »")
        self.exige(self.attend(r"BOUCHAUD_POURQUOI_LU fichiers=902 internet=1", 5) is not None, "relu du disque, rien de plus")
        self.exige(self.attend(r"REGLAGES_PAGE id=historique", 60) is not None, "la page Historique des Reglages s'ouvre")
        time.sleep(3)
        self.capture("01-reglages")
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        self.serveur.close()
        print(f"BANC_POURQUOI controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_POURQUOI_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_POURQUOI_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    eff.__doc__, eff.Banc = __doc__, Banc
    sys.exit(eff.main())
