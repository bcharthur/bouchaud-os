#!/usr/bin/env python3
"""BOUCHAUD_SECRETS_V1 : une application installee ne lit pas les identifiants.

Le meme programme, dans le meme noyau et avec le meme uid, est essaye deux fois :
depuis le systeme, ou tout doit reussir, puis depuis `/home/atelier/Applications`,
directement et par rebond (interpreteur du systeme, lien symbolique,
renommage). Ce qui n'est pas secret doit rester permis.

  run_applications_sans_secrets.py BOOTIMAGE STAGE CHARGEUR SORTIE
"""
import argparse
from pathlib import Path
import re

from run_atelier_durable import DEBUT, archive, demarre, disque, exige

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
    "document": ("echo x > note$1 && $X cat note$1", True),
    "reglages": ("$X mkdir -p .config/putty && echo x > .config/putty/x$1", True),
    "temporaire": ("echo x > /tmp/t$1 && $X cat /tmp/t$1", True),
    "bibliotheque": ("$X cat /lib/ld-musl-x86_64.so.1", True),
}
A = "/home/atelier/Applications/essai/busybox"
SCRIPT = DEBUT + f"""
$B mkdir -p .ssh .claude .config/gh Applications/essai bouchaud-os autre/.git/hooks /usr
echo k > bouchaud-os/build.rs
echo k > .ssh/id; echo k > .claude/.credentials.json; echo k > .config/gh/hosts.yml; echo k > .bashrc
$B cp /bin/busybox {A}; $B chmod 755 {A}
essaie() {{ export X; nom=$1; qui=$2; shift 2; if "$@" > /dev/null 2>&1; then echo "BANC_ESSAI $nom $qui oui"; else echo "BANC_ESSAI $nom $qui non"; fi; }}
""" + "".join(f"""
$B printf '%s\\n' '{script}' > /tmp/{nom}.sh
X=$B essaie {nom} systeme $B sh /tmp/{nom}.sh s
X={A} essaie {nom} application {A} sh /tmp/{nom}.sh a
X=$B essaie {nom} rebond {A} sh -c "exec /bin/busybox sh /tmp/{nom}.sh r"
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
    disque(out / "nvme.img")
    t = demarre(args, out, archive(out, args, "secrets", SCRIPT), "secrets.log", "BANC_SECRETS_FINI", 120)
    vus = {(n, q): r == "oui" for n, q, r in re.findall(r"BANC_ESSAI (\w+) (\w+) (oui|non)", t)}
    for nom, (_, permis) in ESSAIS.items():
        for qui, attendu in (("systeme", True), ("application", permis), ("rebond", permis)):
            exige(vus.get((nom, qui)) is attendu, f"{nom} depuis {qui} : {vus.get((nom, qui))}, attendu {attendu}")
    print(f"APPLICATIONS_SANS_SECRETS_OK essais={len(vus)}")


if __name__ == "__main__":
    main()
