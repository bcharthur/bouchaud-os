"""Verdict de run_runtimes.sh, rejouable sur une trace série brute."""
import re
import sys
from pathlib import Path

ANSI = re.compile(r"\x1b\[[0-9;]*m")
PREFIXE = re.compile(r"^(?:\[[^]]*\]){3} ")
SORTIE = re.compile(r"\[kernel\] PROCESS_EXIT .* image=(\S+) code=(-?\d+)\b")
JAVA = "/usr/lib/jvm/java21/bin/java"
RUSTC = "/usr/lib/rust/bin/rustc"
NODE = "/usr/lib/node/bin/node"
# Chaque résultat doit précéder la sortie réussie de son processus. La
# compilation Rust est silencieuse et doit elle aussi rendre zéro.
ETAPES = (
    ("java_version", JAVA, r'openjdk version "21(?:\.[^"]+)?"(?: .*)?'),
    ("java_programme", JAVA, r"JAVA_OK somme=500500 proc=[1-9]\d*"),
    ("java_niveau_2", JAVA, r"JIT_OK somme=2100000"),
    ("java_defaut", JAVA, r"JIT_OK somme=2100000"),
    ("rustc_version", RUSTC, r"rustc 1\.\d+\.\d+(?: .*)?"),
    ("rust_compilation", RUSTC, None),
    ("rust_programme", "/hello-rs", r"RUST_OK somme=55"),
    # BOUCHAUD_JIT_NODE_V1 : Node avec son JIT (JIT_RWX), puis le repli
    # `--jitless` du lanceur `claude`.
    ("node_jit", NODE, r"NODE_OK 42 wasm=1"),
    ("node_jitless", NODE, r"NODE_OK 42 wasm=0"),
    ("claude_version", NODE, r"\d+\.\d+\.\d+ \(Claude Code\)"),
)
IMAGES = {image for _, image, _ in ETAPES}


def verifie(lignes):
    debut = fin = resultat = False
    index = 0
    for brute in lignes:
        ligne = PREFIXE.sub("", ANSI.sub("", brute.rstrip("\r\n")))
        if "KERNEL PANIC" in ligne:
            return "panique"
        if ligne == "RT_DEBUT":
            if debut:
                return "debut_duplique"
            debut = True
        if not debut or fin:
            continue
        if ligne == "RT_FIN":
            fin = True
            continue
        sortie = SORTIE.match(ligne)
        if sortie and sortie[1] in IMAGES:
            if index == len(ETAPES):
                return "sortie_inattendue"
            nom, image, motif = ETAPES[index]
            if sortie[1] != image or sortie[2] != "0":
                return f"{nom} image={sortie[1]} code={sortie[2]}"
            if motif and not resultat:
                return nom
            index += 1
            resultat = False
        elif index < len(ETAPES):
            motif = ETAPES[index][2]
            if motif and re.fullmatch(motif, ligne):
                resultat = True
    if not debut:
        return "debut_absent"
    if index < len(ETAPES):
        return ETAPES[index][0]
    if not fin:
        return "fin_absente"
    return None


if __name__ == "__main__":
    with Path(sys.argv[1]).open(errors="replace") as trace:
        erreur = verifie(trace)
    if erreur:
        sys.exit(f"RUNTIMES_ECHEC {erreur}")
    print("RUNTIMES_OK")
