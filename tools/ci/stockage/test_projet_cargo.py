#!/usr/bin/env python3
"""Projet Cargo et historique Git sur trois démarrages de Bouchaud OS, sans réseau ni compilateur Rust hôte."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from test_barrieres import ROOT

sys.path.insert(0, str(ROOT / "tools/userland"))
from actualise_disque import actualise

ENV = """console-async off
export RUSTC=/usr/lib/rust/bin/rustc
export HOME=/persist
export GIT_AUTHOR_NAME=Bouchaud
export GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=Bouchaud
export GIT_COMMITTER_EMAIL=test@example.invalid
export CARGO_HOME=/tmp/cargo
export CARGO_TARGET_DIR=/tmp/target
export RUSTFLAGS="-C linker-flavor=ld -C linker=/usr/bin/ld -C link-self-contained=yes"
"""
INITIALISE = """mkdir /persist/projet
mkdir /persist/projet/src
cp /modele.toml /persist/projet/Cargo.toml
cp /modele.rs /persist/projet/src/main.rs
"""
MANIFESTE = """[package]
name = "bouchaud"
version = "0.1.0"
edition = "2021"
[dependencies]
bouchaud-update-core = { path = "system/update-core" }
[[test]]
name = "ab"
path = "tools/update/test_ab.rs"
[workspace]
"""
# Le binaire issu du projet est isolé dans /tmp. Seul l'éditeur (ici le
# shell de l'invité) modifie le projet, jamais le programme qu'il exécute.
SOURCE = '''use bouchaud_update_core::{Enregistrement, Slot};
fn main() {
    let a = Enregistrement::initial(Slot::A, [1; 32]);
    let candidat = a.marque_candidat(Slot::B, [2; 32], [2; 32], 1).unwrap();
    let (choix, apres) = candidat.choisit_boot();
    assert_eq!(choix, Slot::B);
    assert_eq!(apres.choisit_boot().0, Slot::A);
    let borne = 100;
    println!("PROJET_OK borne={} somme={}", borne, (1..=borne).sum::<i32>());
}
'''


def demarre(boot, image, accel, phase, attendu):
    serie = image.parent / f"{phase}.serial"
    with (image.parent / f"{phase}.qemu").open("wb") as log:
        subprocess.run(["qemu-system-x86_64", "-accel", accel, "-cpu", "host" if accel == "kvm" else "max",
                        "-smp", "2", "-m", "3072", "-display", "none", "-nic", "none", "-no-reboot",
                        "-serial", f"file:{serie}", "-drive", f"format=raw,snapshot=on,file={boot}",
                        "-drive", f"format=raw,file={image},werror=report,rerror=report"],
                       check=True, timeout=180 if accel == "kvm" else 1500, stdout=log, stderr=log)
    trace = re.sub(r"\x1b\[[0-9;]*m", "", serie.read_text(errors="replace"))
    if re.search(r"failed to garbage collect|SECURITY-DENY|KERNEL PANIC|panicked at|PROCESS_FAULT pid=|^.*PROCESS_EXIT .* code=(?!0 )", trace, re.M):
        raise RuntimeError(f"échec dans {serie}")
    if phase == "verification":
        bilan = re.search(r"test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;", trace)
        if not bilan or int(bilan[1]) < 8:
            raise RuntimeError(f"tests A/B incomplets dans {serie}")
        print(bilan[0], flush=True)
    for marqueur in ("image=/usr/bin/git code=0 ", "image=/usr/lib/rust/bin/rustc code=0 ", "image=/usr/bin/ld code=0 ",
                     attendu + "\n", "image=/tmp/target/debug/bouchaud code=0 ", "=== AUTORUN FIN === statut=0\n"):
        if marqueur not in trace:
            raise RuntimeError(f"{marqueur!r} absent de {serie}")
    commits = re.findall(r"(?m) ([0-9a-f]{40}) (initial|modifie)$", trace)
    noms = ["initial"] if phase == "creation" else ["modifie", "initial"]
    if [nom for _, nom in commits] != noms:
        raise RuntimeError(f"historique inattendu dans {serie}: {commits}")
    print(phase, attendu, commits, flush=True)
    return commits


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("boot", type=Path)
    parser.add_argument("stage", type=Path, help="répertoire produit par prepare_tout.sh")
    parser.add_argument("git", type=Path, help="racine Alpine avec git et pcre2 installés par bopkg")
    parser.add_argument("sortie", type=Path)
    parser.add_argument("--accel", choices=["tcg", "kvm"], default="tcg")
    args = parser.parse_args()
    out = args.sortie.resolve()
    stage = args.stage.resolve(strict=True)
    if stage in out.parents:
        parser.error("sortie à placer hors du stage")
    out.mkdir(parents=True, exist_ok=False)
    boot = out / "noyau.bin"
    shutil.copyfile(args.boot, boot)
    print("noyau", hashlib.sha256(boot.read_bytes()).hexdigest(), flush=True)
    scen = out / "scen"
    # Seuls le chargeur, le linker, les bibliothèques et Rust sont nécessaires.
    for chemin in ("lib", "usr/bin", "usr/lib"):
        shutil.copytree(stage / chemin, scen / chemin, ignore=shutil.ignore_patterns("node", "jvm", "claude-code", "claude"))
    for chemin in ("usr/bin/git", "usr/lib/libpcre2-8.so.0"):
        shutil.copy2(args.git / chemin, scen / chemin)
    image = out / "dev.img"
    # Extrait exact du dépôt. Les deux images suivantes ne contiennent ni
    # source ni binaire du projet : tout doit provenir de /persist.
    fichiers = [Path("system/update-core/Cargo.toml"), Path("tools/update/test_ab.rs")]
    fichiers += sorted(p.relative_to(ROOT) for p in (ROOT / "system/update-core/src").glob("*.rs"))
    init = INITIALISE
    for dossier in ("system", "system/update-core", "system/update-core/src", "tools", "tools/update"):
        init += f"mkdir /persist/projet/{dossier}\n"
    for chemin in fichiers:
        (scen / chemin.parent).mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / chemin, scen / chemin)
        init += f"cp /{chemin} /persist/projet/{chemin}\n"
    (scen / "modele.toml").write_text(MANIFESTE)
    (scen / "modele.rs").write_text(SOURCE)
    (scen / "correction.rs").write_text(SOURCE.replace("borne = 100", "borne = 200"))

    def phase(nom, commandes, attendu):
        (scen / "autorun").write_text(ENV + commandes + "\nsync\n")
        cible = image if nom == "creation" else out / f"{nom}.img"
        subprocess.run([ROOT / "tools/userland/mkdisk.sh", scen], check=True, stdout=subprocess.DEVNULL,
                       env={**os.environ, "IMAGE": str(cible), "TMPDIR": str(out)})
        if cible != image:
            _, _, etat = actualise(image, cible)
            print("sha256_persist", etat, flush=True)
            cible.unlink()
        return demarre(boot, image, args.accel, nom, attendu)

    avant = phase("creation", init + """cd /persist/projet
/usr/lib/rust/bin/cargo run --offline
/usr/bin/git init --template= -b local
/usr/bin/git add Cargo.toml Cargo.lock src/main.rs system tools
/usr/bin/git commit -m initial
cp /correction.rs /persist/projet/src/main.rs
/usr/bin/git --no-pager log --format=%H%x20%s""", "PROJET_OK borne=100 somme=5050")
    for chemin in [*fichiers, "modele.toml", "modele.rs", "correction.rs"]:
        (scen / chemin).unlink()
    apres = phase("reprise", """cd /persist/projet
/usr/lib/rust/bin/cargo run --offline --locked
/usr/bin/git add src/main.rs
/usr/bin/git commit -m modifie
/usr/bin/git --no-pager log --format=%H%x20%s""", "PROJET_OK borne=200 somme=20100")
    if apres[1:] != avant:
        raise RuntimeError("le premier commit a changé")
    relus = phase("verification", """cd /persist/projet
/usr/bin/git --no-pager log --format=%H%x20%s
/usr/bin/git diff --exit-code HEAD
/usr/bin/git fsck --full
/usr/lib/rust/bin/cargo test --offline --locked --test ab --color never -- --test-threads=1
/usr/lib/rust/bin/cargo run --offline --locked""", "PROJET_OK borne=200 somme=20100")
    if relus != apres:
        raise RuntimeError("historique Git modifié au redémarrage")
    print(f"PROJET_CARGO_REPRISE_OK accel={args.accel}")


if __name__ == "__main__":
    main()
