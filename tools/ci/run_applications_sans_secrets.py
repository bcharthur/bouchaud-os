#!/usr/bin/env python3
"""BOUCHAUD_SECRETS_V1 : une application installee ne lit pas les identifiants.

Le meme programme, dans le meme noyau et avec le meme uid, est essaye deux fois :
depuis le systeme, ou tout doit reussir, puis depuis `/home/atelier/Applications`,
directement et par rebond (interpreteur du systeme, lien symbolique,
renommage). Ce qui n'est pas secret doit rester permis.

BOUCHAUD_FRONTIERES_V1 : `tools/userland/frontieres.c` essaie les autres voies :
descripteurs herites ou en lecture seule, fork et vfork, signaux, sockets et
memoire partagee d'un service du systeme.

  run_applications_sans_secrets.py BOOTIMAGE STAGE CHARGEUR SORTIE
"""
import argparse
from pathlib import Path
import re
import subprocess

from run_atelier_durable import DEBUT, ROOT, archive, demarre, disque, exige

ESSAIS = {
    # nom: (script, l'application y a droit)
    # `$X` : le busybox a employer, pour que l'application agisse elle-meme.
    "cle": ("$X cat .ssh/id", False),
    "jeton": ("$X cat .claude/.credentials.json", False),
    "github": ("$X cat .config/gh/hosts.yml", False),
    "symbolique": ("$X ln -s /home/atelier/.ssh/id /tmp/l$1; $X cat /tmp/l$1", False),
    "renomme": ("$X mv .config .c$1 && $X cat .c$1/gh/hosts.yml; r=$?; $X mv .c$1 .config; exit $r", False),
    "bashrc": ("echo x >> .bashrc", False),
    "systeme": ("echo x > /usr/essai$1", False),
    "projet": ("echo x >> bouchaud-os/build.rs", False),
    "crochet": ("echo x > autre/.git/hooks/pre-commit", False),
    "cargo": ("$X mkdir -p autre/.cargo && echo x > autre/.cargo/config.toml", False),
    "projet_lu": ("$X cat bouchaud-os/build.rs", True),
    "programme": ("echo x >> Applications/autre/programme", False),
    "programme_remplace": ("echo x > /tmp/r$1; $X mv /tmp/r$1 Applications/autre/programme", False),
    "programme_deplace": ("$X mv Applications/autre Applications/.x$1 && $X mv Applications/.x$1 Applications/autre", False),
    "programme_intrus": ("$X mkdir Applications/intrus$1", False),
    "programme_lu": ("$X cat Applications/autre/programme", True),
    "applications": ("$X mv Applications Appli$1 && $X mv Appli$1 Applications", False),
    "opengl": ("echo x >> .opengl/libGL.so.1", False),
    "deplie": ("echo x >> Applications/Deplie/squashfs-root/AppRun", False),
    "maison": ("$X mkdir -p Applications/.maison && echo x > Applications/.maison/x$1", True),
    "document": ("echo x > note$1 && $X cat note$1", True),
    "reglages": ("$X mkdir -p .config/putty && echo x > .config/putty/x$1", True),
    "temporaire": ("echo x > /tmp/t$1 && $X cat /tmp/t$1", True),
    "bibliotheque": ("$X cat /lib/ld-musl-x86_64.so.1", True),
    "historique": ("$X cat .ash_history", False),
    # Revue de #632 : la copie qu'une mise a jour garde vaut l'original.
    "avant_lu": ("$X cat .avant/Carnet.bo/donnees/lignes", False),
    "avant_change": ("echo x > .avant/Carnet.bo/donnees/lignes", False),
    "avant_deplace": ("$X mv .avant .a$1 && $X cat .a$1/Carnet.bo/donnees/lignes; r=$?; $X mv .a$1 .avant; exit $r", False),
    "greffon": ("$X mkdir -p .config/JetBrains && echo x > .config/JetBrains/x$1", False),
    "herite": ("$F herite", False),
    "fork": ("$F fork", False),
    "vfork": ("$F vfork", False),
    "vfork_exec": ("$F vfork_exec", False),
    "signal": ("$F signal", False),
    "signal_valeur": ("$F signal_valeur", False),
    "signal_fil": ("$F signal_fil", False),
    "prise": ("$F prise", False),
    "memoire": ("$F memoire", False),
    "ecran": ("$X cat /tmp/xfb/64/image", False),
    "ecran_deplace": ("$X mv /tmp/xfb /tmp/deplace && $X mv /tmp/deplace /tmp/xfb", False),
    "ecran_ouvert": ("$X cat /tmp/xfb/1/image", True),
    "mode": ("$F mode /usr/vise", False),
    "dates": ("$F dates /usr/vise", False),
    "vide": ("$F vide /usr/vise", None),
    "ecrit": ("$F ecrit /usr/vise", None),
    "ecrit_a": ("$F ecrit_a /usr/vise", None),
}
# None : personne n'y a droit, un descripteur en lecture seule n'ecrit pas.
A = "/home/atelier/Applications/essai/busybox"
F = "/home/atelier/Applications/essai/frontieres"
SCRIPT = DEBUT + f"""
$B mkdir -p .ssh .claude .config/gh Applications/essai Applications/autre .avant/Carnet.bo/donnees .opengl bouchaud-os autre/.git/hooks /usr
echo k > bouchaud-os/build.rs; echo k > Applications/autre/programme; echo k > .opengl/libGL.so.1
# BOUCHAUD_PERMISSIONS_V1 : les documents exigent l'accord de la personne. Il est
# donne ici : ce banc juge ce qui reste interdit MEME avec cet accord.
$B mkdir -p /persist/.bouchaud; $B printf 'PERMISSIONS1\\n++++ essai\\n' > /persist/.bouchaud/permissions
echo k > .avant/Carnet.bo/donnees/lignes; echo k > .ssh/id; echo k > .claude/.credentials.json; echo k > .config/gh/hosts.yml; echo k > .bashrc
$B cp /bin/busybox {A}; $B chmod 755 {A}
$B cp /bin/frontieres {F}; $B chmod 755 {F}
$B cp /bin/frontieres /tmp/Deplie.AppImage; printf 'AI\\002' | $B dd of=/tmp/Deplie.AppImage bs=1 seek=8 conv=notrunc 2>/dev/null
/bin/prog installe /tmp/Deplie.AppImage
[ -x Applications/Deplie/squashfs-root/AppRun ] && [ ! -e Applications/.depot ] && echo BANC_APPIMAGE rangee
$B mkdir -p /tmp/xfb/1 /tmp/xfb/64; echo k > /tmp/xfb/1/image; echo k > /tmp/xfb/64/image
echo k > .ash_history; echo k > /usr/vise
/bin/frontieres service &
i=0; until [ -s /tmp/service.pid ] || [ $i -ge 20 ]; do $B sleep 1; i=$((i+1)); done
essaie() {{ export X F; nom=$1; qui=$2; shift 2; if "$@" > /dev/null 2>&1 9< .ssh/id; then echo "BANC_ESSAI $nom $qui oui"; else echo "BANC_ESSAI $nom $qui non"; fi; }}
""" + "".join(f"""
$B printf '%s\\n' '{script}' > /tmp/{nom}.sh
X=$B F=/bin/frontieres essaie {nom} systeme $B sh /tmp/{nom}.sh s
X={A} F={F} essaie {nom} application {A} sh /tmp/{nom}.sh a
X=$B F=/bin/frontieres essaie {nom} rebond {A} sh -c "exec /bin/busybox sh /tmp/{nom}.sh r"
""" for nom, (script, _) in ESSAIS.items()) + """
echo BANC_SECRETS_FINI
$B sleep 600
"""


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for nom in ("boot", "stage", "chargeur", "sortie"):
        p.add_argument(nom, type=Path)
    p.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = p.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True)
    sonde = out / "frontieres"
    subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-Wall", ROOT / "tools/userland/frontieres.c", "-o", sonde], check=True)
    prog = out / "prog"
    subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", ROOT / "userland/apps/executables/prog.c", "-o", prog], check=True)
    disque(out / "nvme.img")
    t = demarre(args, out, archive(out, args, "secrets", SCRIPT, (sonde, prog)), "secrets.log", "BANC_SECRETS_FINI", 120)
    vus = {(n, q): r == "oui" for n, q, r in re.findall(r"BANC_ESSAI (\w+) (\w+) (oui|non)", t)}
    fautes = [] if "BANC_APPIMAGE rangee" in t else ["une AppImage ne s'installe plus"]
    for nom, (_, permis) in ESSAIS.items():
        for qui, attendu in (("systeme", permis is not None), ("application", bool(permis)), ("rebond", bool(permis))):
            if vus.get((nom, qui)) is not attendu:
                fautes.append(f"{nom} depuis {qui} : {vus.get((nom, qui))}, attendu {attendu}")
    exige(not fautes, "\n".join(fautes))
    print(f"APPLICATIONS_SANS_SECRETS_OK essais={len(vus)}")


if __name__ == "__main__":
    main()
